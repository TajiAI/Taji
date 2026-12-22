//! Block 4: the harvested `MemJournal` behind the pinned `Journal` trait, the
//! append notification the read model wakes on, and the file that makes the
//! ledger outlive the process.
//!
//! Durability is one JSON-lines file per account, written before the in-memory
//! append commits and replayed into `MemJournal` at boot. The fold is therefore
//! the same fold either way — nothing above reads the file — and what the extra
//! layer buys is that boot reconcile meets its OWN open orders instead of an
//! empty history it must attribute entirely to strangers. A batch is written
//! only once the fold has decided it, so a batch the fold refuses is never on
//! disk.
//!
//! A torn tail (a crash mid-append: an unterminated line that will not parse)
//! is dropped at boot. A bad line inside the file refuses that account, never
//! a skip: half a ledger is a wrong book, and a wrong book is worse than no
//! account. So does an intent another configured account's file also holds,
//! bound this boot or not, and every account sharing one is refused: an older
//! build wrote a refused second copy, and no line says which copy is the
//! order. An intent a file the root did not bind holds is refused to every
//! other account, so no second copy is written.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::future::Future;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use stadium::error::JournalError;
use stadium::event::{Event, EventId, EventKind, NewEvent};
use stadium::journal::mem::MemJournal;
use stadium::journal::{AppendOutcome, Journal};
use tokio::sync::broadcast;

/// One committed append batch, named by the streams it touched.
///
/// Carries no event payload: a subscriber's job is to refold from the journal,
/// and shipping the rows here would create a second path to derived state that
/// could disagree with the fold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalAppend {
    pub accounts: Vec<String>,
}

/// Ring depth for the append broadcast. A lagged subscriber refolds from the
/// journal anyway, so a dropped notification costs a refresh, never truth.
const NOTIFY_CAPACITY: usize = 256;

/// The bytes [`NotifyingJournal::answers`] writes to a file: more than a
/// filesystem block, since on a full disk a short write into the file's last
/// block still succeeds.
const PROBE: usize = 64 * 1024;

/// One appended event as a file line. `NewEvent` is not `Serialize`, so this
/// mirrors its three fields rather than wrapping it; `EventKind` is
/// serde-tagged, so the whole row is one flat JSON object.
#[derive(serde::Serialize, serde::Deserialize)]
struct Line {
    stream_id: String,
    ts: jiff::Timestamp,
    kind: EventKind,
}

/// Every intent `path` holds an `IntentReceived` for, each line read whole
/// that parses, whatever a later line holds; none for a file that is absent,
/// and none, warned, for one that will not read.
fn intents_in(path: &Path) -> Vec<uuid::Uuid> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => {
            log::warn!("journal {}: its intents unread: {e}", path.display());
            return Vec::new();
        }
    };
    bytes
        .split(|b| *b == b'\n')
        .filter_map(|line| match serde_json::from_slice::<Line>(line) {
            Ok(Line {
                kind: EventKind::IntentReceived { intent },
                ..
            }) => Some(intent.intent_id),
            _ => None,
        })
        .collect()
}

/// The journal the root constructs: `MemJournal`, plus a broadcast on commit and
/// one file per durable account the appends are written through.
///
/// One journal, many streams: stadium spawns every account's actor against ONE
/// journal, and a stream IS an account, so the file is picked per event by
/// `stream_id`. An account with no file (a test's) folds in memory alone.
///
/// Only `append_money_reporting` is overridden — the trait's `append_money` is a
/// pure projection of it, so the two can never diverge.
///
/// The owner feed's mark is a row position: never rewrite or rotate a journal
/// file without carrying its count.
pub(crate) struct NotifyingJournal {
    inner: MemJournal,
    tx: broadcast::Sender<JournalAppend>,
    /// The durable accounts' files, by account. Empty = nothing is on disk,
    /// which is the whole of what `durable()` reports.
    files: Mutex<BTreeMap<String, File>>,
    /// Held from the write through the fold, so a rollback never truncates
    /// another append's lines.
    appending: tokio::sync::Mutex<()>,
    /// Set by [`Self::drain`]: every later append is refused, so a root being
    /// replaced writes nothing the next root's replay does not hold.
    drained: std::sync::atomic::AtomicBool,
    /// The accounts whose file kept a refused batch's lines, a truncate having
    /// failed, with why. Each takes no later row, so none is written after
    /// lines the fold never held: a reopen folds those last.
    unrolled: Mutex<BTreeMap<String, String>>,
    /// The intents held by the files of accounts that did not bind, by id,
    /// with the account holding each: never in the fold, still refused to
    /// every other account.
    unbound: BTreeMap<uuid::Uuid, String>,
}

impl NotifyingJournal {
    /// The journal that dies with the process. Correct only over a venue that
    /// dies with it too — a `SimBroker` with no book holds nothing.
    pub(crate) fn in_memory() -> Self {
        Self {
            inner: MemJournal::new(),
            tx: broadcast::channel(NOTIFY_CAPACITY).0,
            files: Mutex::new(BTreeMap::new()),
            appending: tokio::sync::Mutex::new(()),
            drained: std::sync::atomic::AtomicBool::new(false),
            unrolled: Mutex::new(BTreeMap::new()),
            unbound: BTreeMap::new(),
        }
    }

    /// Wait out the append in flight, then refuse every later one: what a root
    /// being replaced does before the next one replays these files.
    pub(crate) async fn drain(&self) {
        let _appending = self.appending.lock().await;
        self.drained
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// The journal over `paths`, one file per account, every line already in
    /// them replayed into the fold, and the accounts whose file would not
    /// open or replay, with why. Those get no file, so their appends fold in
    /// memory alone; the events replayed before their bad line stay in the
    /// fold, read by nothing, since such an account gets no actor. `beside`
    /// is every other configured account's file, read for the intents it
    /// holds alone. An account whose file holds an intent another file of
    /// either map holds is refused before anything is replayed, and the
    /// intents of every file left unbound are refused to every other account.
    /// Creates each file of `paths` and its directory when neither exists. Two
    /// empty maps are [`Self::in_memory`].
    pub(crate) async fn on_disk(
        paths: &BTreeMap<String, PathBuf>,
        beside: &BTreeMap<String, PathBuf>,
    ) -> (Self, BTreeMap<String, String>) {
        let mut journal = Self::in_memory();
        let held: BTreeMap<&String, Vec<uuid::Uuid>> = paths
            .iter()
            .chain(beside)
            .map(|(account, path)| (account, intents_in(path)))
            .collect();
        let mut holders: BTreeMap<uuid::Uuid, BTreeSet<&String>> = BTreeMap::new();
        for (account, ids) in &held {
            for id in ids {
                holders.entry(*id).or_default().insert(*account);
            }
        }
        let mut unreadable = BTreeMap::new();
        for (account, path) in paths {
            let shared = held[account].iter().find_map(|id| {
                let others: Vec<&str> = holders[id]
                    .iter()
                    .filter(|other| **other != account)
                    .map(|other| other.as_str())
                    .collect();
                (!others.is_empty()).then(|| (id, others.join(", ")))
            });
            let opened = match shared {
                Some((id, others)) => Err(format!(
                    "{}: intent {id} is also in {others}'s journal, and no line says which account it was placed on",
                    path.display()
                )),
                None => journal.open(path),
            };
            match opened {
                Ok(file) => {
                    journal
                        .files
                        .get_mut()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(account.clone(), file);
                }
                Err(why) => {
                    log::warn!("account {account}: journal: {why}");
                    unreadable.insert(account.clone(), why);
                }
            }
        }
        let bound = journal.files.get_mut().unwrap_or_else(|e| e.into_inner());
        let unbound = held
            .iter()
            .filter(|(account, _)| !bound.contains_key(**account))
            .flat_map(|(account, ids)| ids.iter().map(|id| (*id, (*account).clone())))
            .collect::<Vec<_>>();
        for (id, account) in unbound {
            journal.unbound.entry(id).or_insert(account);
        }
        (journal, unreadable)
    }

    /// Replay `path` into the fold and return its appender, after the tail
    /// rule: an unterminated last line is kept (and terminated) when it
    /// parses, else truncated away.
    fn open(&mut self, path: &Path) -> Result<File, String> {
        let at = |e: std::io::Error| format!("{}: {e}", path.display());
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("dir {}: {e}", dir.display()))?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            // Not `append`: on Windows an append handle cannot `set_len`, so it could neither drop a torn tail nor roll back.
            .write(true)
            .truncate(false)
            .open(path)
            .map_err(at)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(at)?;
        if bytes.last().is_some_and(|b| *b != b'\n') {
            let split = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
            match serde_json::from_slice::<Line>(&bytes[split..]) {
                Ok(_) => {
                    file.write_all(b"\n")
                        .and_then(|()| file.sync_data())
                        .map_err(at)?;
                    bytes.push(b'\n');
                }
                Err(e) => {
                    file.set_len(split as u64)
                        .and_then(|()| file.sync_data())
                        .map_err(at)?;
                    log::warn!(
                        "journal {}: dropped a torn tail of {} bytes: {e}",
                        path.display(),
                        bytes.len() - split
                    );
                    bytes.truncate(split);
                }
            }
        }
        for (n, line) in bytes.split(|b| *b == b'\n').enumerate() {
            if line.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            let at_line =
                |e: &dyn std::fmt::Display| format!("{} line {}: {e}", path.display(), n + 1);
            let Line {
                stream_id,
                ts,
                kind,
            } = serde_json::from_slice(line).map_err(|e| at_line(&e))?;
            self.inner
                .replay(&[NewEvent::new(stream_id, ts, kind)])
                .map_err(|e| at_line(&e))?;
        }
        Ok(file)
    }

    /// `account`'s file swapped for `file`: a test's disk that refuses a
    /// write or a truncate.
    #[cfg(test)]
    pub(crate) fn swap_file(&self, account: &str, file: File) {
        (self.files.lock().unwrap()).insert(account.to_string(), file);
    }

    pub(crate) fn subscribe(&self) -> broadcast::Receiver<JournalAppend> {
        self.tx.subscribe()
    }

    /// Wake `account`'s subscribers with NO append behind it.
    ///
    /// The reconcile driver's seam: what the venue holds and this root did not
    /// place is not a journal fact, so nothing appends when it moves — and
    /// without a wake the rows would sit unseen until the next order of ours.
    /// A refold on a journal that did not change is idempotent.
    pub(crate) fn wake(&self, account: &str) {
        let _ = self.tx.send(JournalAppend {
            accounts: vec![account.to_string()],
        });
    }

    /// Write and sync every line, BEFORE the in-memory append commits, and
    /// answer each written file's length before the write. An I/O failure here
    /// rolls back what it wrote and refuses the append, so nothing is ever
    /// folded that the file does not hold. A batch on an account whose roll-back
    /// failed is refused before anything is written.
    ///
    /// Sync, so no lock is held across an await.
    fn write_lines(&self, events: &[NewEvent]) -> Result<BTreeMap<String, u64>, JournalError> {
        let mut files = self.files.lock().unwrap_or_else(|e| e.into_inner());
        let mut batches: BTreeMap<&str, String> = BTreeMap::new();
        for event in events {
            if !files.contains_key(&event.stream_id) {
                continue;
            }
            let line = serde_json::to_string(&Line {
                stream_id: event.stream_id.clone(),
                ts: event.ts,
                kind: event.kind.clone(),
            })
            .map_err(|e| JournalError::PayloadCodec(e.to_string()))?;
            let batch = batches.entry(event.stream_id.as_str()).or_default();
            batch.push_str(&line);
            batch.push('\n');
        }
        self.write_batches(&mut files, &batches)
    }

    /// [`Self::write_lines`] of batches already made, each on an account with a file.
    fn write_batches(
        &self,
        files: &mut BTreeMap<String, File>,
        batches: &BTreeMap<&str, String>,
    ) -> Result<BTreeMap<String, u64>, JournalError> {
        self.all_rolled_back(batches.keys().copied())?;
        let mut before = BTreeMap::new();
        for (account, batch) in batches {
            let file = files
                .get_mut(*account)
                .expect("only accounts with a file are batched");
            let written = file.seek(SeekFrom::End(0)).and_then(|len| {
                before.insert(account.to_string(), len);
                file.write_all(batch.as_bytes())?;
                file.flush()?;
                file.sync_data()
            });
            if let Err(e) = written {
                self.roll_back(files, &before);
                return Err(JournalError::Backend(format!("journal append: {e}")));
            }
        }
        Ok(before)
    }

    /// Refused where the file of one of `accounts` kept a refused batch's lines.
    fn all_rolled_back<'a>(
        &self,
        mut accounts: impl Iterator<Item = &'a str>,
    ) -> Result<(), JournalError> {
        let unrolled = self.unrolled.lock().unwrap_or_else(|e| e.into_inner());
        accounts
            .find_map(|account| unrolled.get_key_value(account))
            .map_or(Ok(()), |(account, why)| {
                Err(JournalError::Unavailable(format!(
                    "journal {account}: {why}"
                )))
            })
    }

    /// Prove that every account's file takes a write and every stream answers
    /// a read, leaving each file as it was. [`PROBE`] blanks are written: a
    /// crash before they are truncated away leaves a torn tail, which a reopen
    /// drops.
    pub(crate) async fn answers(&self) -> Result<(), JournalError> {
        let _appending = self.appending.lock().await;
        if self.drained.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(JournalError::Drained);
        }
        let accounts: Vec<String> = {
            let mut files = self.files.lock().unwrap_or_else(|e| e.into_inner());
            let accounts: Vec<String> = files.keys().cloned().collect();
            let blanks = " ".repeat(PROBE);
            let batches = (accounts.iter())
                .map(|account| (account.as_str(), blanks.clone()))
                .collect();
            let before = self.write_batches(&mut files, &batches)?;
            self.roll_back(&mut files, &before);
            self.all_rolled_back(accounts.iter().map(String::as_str))?;
            accounts
        };
        for account in &accounts {
            self.inner.events_since(account, None).await?;
        }
        Ok(())
    }

    /// Truncate each file back to its length before a refused batch; a file
    /// that will not truncate takes no later row.
    fn roll_back(&self, files: &mut BTreeMap<String, File>, before: &BTreeMap<String, u64>) {
        for (account, len) in before {
            if let Some(file) = files.get_mut(account)
                && let Err(e) = file.set_len(*len).and_then(|()| file.sync_data())
            {
                log::error!("journal {account}: a refused append was not rolled back: {e}");
                self.unrolled
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(
                        account.clone(),
                        format!(
                            "a refused append was not rolled back ({e}); no row is written after it until a restart"
                        ),
                    );
            }
        }
    }
}

impl Journal for NotifyingJournal {
    fn durable(&self) -> bool {
        !self
            .files
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
    }

    /// Decided by the fold first, so a batch it refuses (an ownership
    /// conflict, an intent another account holds, an unbound one's included)
    /// writes nothing; then written, then committed.
    fn append_money_reporting<'a>(
        &'a self,
        events: &'a [NewEvent],
    ) -> Pin<Box<dyn Future<Output = Result<Vec<AppendOutcome>, JournalError>> + Send + 'a>> {
        Box::pin(async move {
            let _appending = self.appending.lock().await;
            if self.drained.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(JournalError::Drained);
            }
            if let Some(refused) = events.iter().find_map(|e| match &e.kind {
                EventKind::IntentReceived { intent } => self
                    .unbound
                    .get(&intent.intent_id)
                    .filter(|holder| **holder != e.stream_id)
                    .map(|holder| JournalError::IntentIdOnAnotherStream {
                        intent_id: intent.intent_id,
                        stream_id: holder.clone(),
                    }),
                _ => None,
            }) {
                return Err(refused);
            }
            let staged = self.inner.stage(events)?;
            let before = self.write_lines(events)?;
            let outcomes = match self.inner.commit(staged) {
                Ok(outcomes) => outcomes,
                Err(e) => {
                    self.roll_back(
                        &mut self.files.lock().unwrap_or_else(|e| e.into_inner()),
                        &before,
                    );
                    return Err(e);
                }
            };
            let mut accounts: Vec<String> = events.iter().map(|e| e.stream_id.clone()).collect();
            accounts.sort();
            accounts.dedup();
            if !accounts.is_empty() {
                // No receivers is the ordinary state before the read model
                // starts; the append already committed either way.
                let _ = self.tx.send(JournalAppend { accounts });
            }
            Ok(outcomes)
        })
    }

    fn events_since<'a>(
        &'a self,
        stream_id: &'a str,
        after: Option<EventId>,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<Event>, JournalError>> + Send + 'a>> {
        self.inner.events_since(stream_id, after)
    }

    fn intent_stream<'a>(
        &'a self,
        intent_id: uuid::Uuid,
    ) -> Pin<Box<dyn Future<Output = Result<Option<String>, JournalError>> + Send + 'a>> {
        Box::pin(async move {
            Ok(match self.inner.intent_stream(intent_id).await? {
                Some(stream) => Some(stream),
                None => self.unbound.get(&intent_id).cloned(),
            })
        })
    }

    fn events_in_range<'a>(
        &'a self,
        stream_id: &'a str,
        start: jiff::Timestamp,
        end: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<Event>, JournalError>> + Send + 'a>> {
        self.inner.events_in_range(stream_id, start, end)
    }

    fn stream_ids<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<String>, JournalError>> + Send + 'a>> {
        self.inner.stream_ids()
    }
}

/// The read model's ONLY view of the journal: reads, and nothing else.
///
/// Narrowing here rather than at the read model is what makes "no journal
/// writer" structural — the same move `ReconcileView` makes over
/// `Arc<dyn ExecutionOps>`. The read model holds one of these and can name no
/// append method through it.
impl crate::read_model::JournalReads for NotifyingJournal {
    fn events<'a>(
        &'a self,
        account: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<Event>, JournalError>> + Send + 'a>> {
        self.inner.events_since(account, None)
    }
}

/// The read-only handle handed to the read model.
pub(crate) fn reads(journal: &Arc<NotifyingJournal>) -> Arc<dyn crate::read_model::JournalReads> {
    journal.clone() as Arc<dyn crate::read_model::JournalReads>
}

#[cfg(test)]
mod tests {
    use super::*;

    fn halted(account: &str) -> NewEvent {
        NewEvent::new(
            account.to_string(),
            taji_types::clock::now(),
            EventKind::Halted {
                scope: stadium::halt::HaltScope::Global,
                taxonomy: stadium::halt::HaltTaxonomy::Other,
                reason: "test".into(),
            },
        )
    }

    fn line(account: &str) -> String {
        let NewEvent {
            stream_id,
            ts,
            kind,
        } = halted(account);
        serde_json::to_string(&Line {
            stream_id,
            ts,
            kind,
        })
        .expect("a line")
    }

    async fn replayed(journal: &NotifyingJournal, account: &str) -> usize {
        journal
            .inner
            .events_since(account, None)
            .await
            .expect("the fold reads")
            .len()
    }

    /// A crash mid-append leaves an unterminated half line: it is dropped, and
    /// the account binds on the lines before it.
    #[tokio::test]
    async fn a_torn_tail_is_dropped_and_the_account_binds() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = dir.path().join("a.jsonl");
        let good = format!("{}\n{}\n", line("A"), line("A"));
        std::fs::write(
            &path,
            format!("{good}{{\"stream_id\":\"A\",\"ts\":\"2026-10-09T05:5"),
        )
        .expect("the file");

        let (journal, unreadable) = NotifyingJournal::on_disk(
            &BTreeMap::from([("A".to_string(), path.clone())]),
            &BTreeMap::new(),
        )
        .await;
        assert!(unreadable.is_empty(), "{unreadable:?}");
        assert_eq!(replayed(&journal, "A").await, 2);
        assert_eq!(std::fs::read_to_string(&path).expect("the file"), good);

        journal.append_money(&[halted("A")]).await.expect("appends");
        let text = std::fs::read_to_string(&path).expect("the file");
        assert_eq!(text.lines().count(), 3);
        assert!(
            text.lines()
                .all(|l| serde_json::from_str::<Line>(l).is_ok())
        );
    }

    /// A complete event whose newline never landed is a real event: kept, and
    /// terminated so the next append is its own line.
    #[tokio::test]
    async fn an_unterminated_complete_line_is_kept() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = dir.path().join("a.jsonl");
        std::fs::write(&path, line("A")).expect("the file");

        let (journal, unreadable) = NotifyingJournal::on_disk(
            &BTreeMap::from([("A".to_string(), path.clone())]),
            &BTreeMap::new(),
        )
        .await;
        assert!(unreadable.is_empty(), "{unreadable:?}");
        assert_eq!(replayed(&journal, "A").await, 1);
        assert!(
            std::fs::read_to_string(&path)
                .expect("the file")
                .ends_with('\n')
        );

        journal.append_money(&[halted("A")]).await.expect("appends");
        let text = std::fs::read_to_string(&path).expect("the file");
        assert_eq!(text.lines().count(), 2);
        assert!(
            text.lines()
                .all(|l| serde_json::from_str::<Line>(l).is_ok())
        );
    }

    /// Half a ledger is a wrong book, so a bad line inside a file refuses that
    /// account; every other account still binds.
    #[tokio::test]
    async fn a_line_inside_the_file_unbinds_that_account_alone() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = |account: &str| dir.path().join(format!("{account}.jsonl"));
        std::fs::write(path("a"), format!("garbage\n{}\n", line("a"))).expect("a");
        std::fs::write(path("b"), format!("{}\n", line("b"))).expect("b");

        let (journal, unreadable) = NotifyingJournal::on_disk(
            &BTreeMap::from([("a".to_string(), path("a")), ("b".to_string(), path("b"))]),
            &BTreeMap::new(),
        )
        .await;
        assert_eq!(unreadable.keys().collect::<Vec<_>>(), ["a"]);
        let why = &unreadable["a"];
        assert!(
            why.starts_with(&format!("{} line 1: ", path("a").display())),
            "{why}"
        );
        assert_eq!(replayed(&journal, "b").await, 1);

        let a_before = std::fs::read_to_string(path("a")).expect("a");
        journal
            .append_money(&[halted("a"), halted("b")])
            .await
            .expect("appends");
        assert_eq!(std::fs::read_to_string(path("a")).expect("a"), a_before);
        assert_eq!(
            std::fs::read_to_string(path("b"))
                .expect("b")
                .lines()
                .count(),
            2
        );
    }

    /// The fold decides a batch before it is written: a batch the fold refuses
    /// writes nothing, so the next boot never replays a refused line.
    #[tokio::test]
    async fn a_refused_fold_writes_nothing() {
        use taji_brokerage::EquitySession;
        use taji_brokerage::intent::*;
        let intent = |seat: &str| OrderIntent {
            hedge_ref: None,
            intent_id: taji_types::ids::mint("intent"),
            account: "a".into(),
            source: OrderSource::Seat(seat.into()),
            ref_price: rust_decimal::Decimal::new(500, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().expect("a ts"),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "MNQ".into(),
                },
                side: Side::Buy,
                qty: rust_decimal::Decimal::ONE,
                entry: Some(Exec::Market),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        };
        let event = |kind: EventKind| NewEvent::new("a", taji_types::clock::now(), kind);
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = dir.path().join("a.jsonl");
        let paths = BTreeMap::from([("a".to_string(), path.clone())]);
        let (journal, _) = NotifyingJournal::on_disk(&paths, &BTreeMap::new()).await;

        // alpha holds MNQ in a, so beta's intent on it is refused.
        let alpha = intent("alpha");
        journal
            .append_money(&[
                event(EventKind::IntentReceived {
                    intent: alpha.clone(),
                }),
                event(EventKind::LegFilled {
                    intent_id: alpha.intent_id,
                    broker: "sim".into(),
                    order_id: "o-1".into(),
                    instrument_id: "MNQ".into(),
                    side: Side::Buy,
                    price: rust_decimal::Decimal::new(500, 0),
                    quantity: rust_decimal::Decimal::ONE,
                    fee: None,
                    fee_in_kind: None,
                    execution_id: "x-1".into(),
                    fill_source: taji_brokerage::FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                }),
            ])
            .await
            .expect("alpha's buy and fill");
        let before = std::fs::read_to_string(&path).expect("the file");

        let refused = journal
            .append_money(&[event(EventKind::IntentReceived {
                intent: intent("beta"),
            })])
            .await;
        assert!(
            matches!(refused, Err(JournalError::OwnershipConflict { .. })),
            "{refused:?}"
        );
        assert_eq!(std::fs::read_to_string(&path).expect("the file"), before);

        let (reopened, unreadable) = NotifyingJournal::on_disk(&paths, &BTreeMap::new()).await;
        assert!(unreadable.is_empty(), "{unreadable:?}");
        assert_eq!(replayed(&reopened, "a").await, 2);
    }

    /// Boot replays account by account, not in the order the rows were written, so a claim
    /// that was sound when written is never adjudicated again: beta's intent in b, released
    /// before alpha claimed the key in a, replays after alpha's position.
    #[tokio::test]
    async fn a_claim_admitted_when_written_replays_in_any_account_order() {
        use taji_brokerage::EquitySession;
        use taji_brokerage::intent::*;
        let intent = |seat: &str, account: &str| OrderIntent {
            hedge_ref: None,
            intent_id: taji_types::ids::mint("intent"),
            account: account.into(),
            source: OrderSource::Seat(seat.into()),
            ref_price: rust_decimal::Decimal::new(500, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().expect("a ts"),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "MNQ".into(),
                },
                side: Side::Buy,
                qty: rust_decimal::Decimal::ONE,
                entry: Some(Exec::Market),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        };
        let event = |account: &str, kind: EventKind| {
            NewEvent::new(account.to_string(), taji_types::clock::now(), kind)
        };
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = |account: &str| dir.path().join(format!("{account}.jsonl"));
        let paths = BTreeMap::from([("a".to_string(), path("a")), ("b".to_string(), path("b"))]);
        let (journal, _) = NotifyingJournal::on_disk(&paths, &BTreeMap::new()).await;

        let beta = intent("beta", "b");
        journal
            .append_money(&[
                event(
                    "b",
                    EventKind::IntentReceived {
                        intent: beta.clone(),
                    },
                ),
                event(
                    "b",
                    EventKind::IntentRejected {
                        intent_id: beta.intent_id,
                        reason: stadium::gate::RejectReason::SourceKill {
                            source: "seat:beta".into(),
                        },
                    },
                ),
            ])
            .await
            .expect("beta's intent, rejected");
        let alpha = intent("alpha", "a");
        journal
            .append_money(&[
                event(
                    "a",
                    EventKind::IntentReceived {
                        intent: alpha.clone(),
                    },
                ),
                event(
                    "a",
                    EventKind::LegFilled {
                        intent_id: alpha.intent_id,
                        broker: "sim".into(),
                        order_id: "o-1".into(),
                        instrument_id: "MNQ".into(),
                        side: Side::Buy,
                        price: rust_decimal::Decimal::new(500, 0),
                        quantity: rust_decimal::Decimal::ONE,
                        fee: None,
                        fee_in_kind: None,
                        execution_id: "x-1".into(),
                        fill_source: taji_brokerage::FillSource::BrokerWire,
                        role: None,
                        tranche: None,
                    },
                ),
            ])
            .await
            .expect("alpha claims the released key and holds it");

        let (reopened, unreadable) = NotifyingJournal::on_disk(&paths, &BTreeMap::new()).await;
        assert!(unreadable.is_empty(), "{unreadable:?}");
        assert_eq!(replayed(&reopened, "a").await, 2);
        assert_eq!(replayed(&reopened, "b").await, 2);
        reopened
            .append_money(&[event(
                "a",
                EventKind::IntentReceived {
                    intent: intent("alpha", "a"),
                },
            )])
            .await
            .expect("the holder's next order on its key");
    }

    /// One journal, one file per account: an append on one stream never
    /// reaches another's ledger, and a stream with no file folds in memory
    /// alone.
    #[tokio::test]
    async fn each_account_appends_to_its_own_file() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = |account: &str| dir.path().join("journal").join(format!("{account}.jsonl"));
        let (journal, _) = NotifyingJournal::on_disk(
            &BTreeMap::from([("a".to_string(), path("a")), ("b".to_string(), path("b"))]),
            &BTreeMap::new(),
        )
        .await;

        journal
            .append_money(&[halted("a"), halted("sim")])
            .await
            .expect("the append commits");

        let read = |account: &str| std::fs::read_to_string(path(account)).expect("the file");
        assert_eq!(read("a").lines().count(), 1);
        assert_eq!(read("b").lines().count(), 0, "b never appended");
        assert!(
            !path("sim").exists(),
            "a stream with no file writes nothing to disk"
        );
    }

    /// Whatever a crash or a stray edit left in the file, replay answers: the
    /// account binds or is refused with a reason, never a panic. A seeded
    /// mutation fuzz over a real ledger: bytes flipped, cut, spliced and
    /// inserted.
    #[tokio::test]
    async fn replay_answers_whatever_the_file_holds() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = dir.path().join("a.jsonl");
        let paths = BTreeMap::from([("a".to_string(), path.clone())]);
        let ledger = format!("{}\n{}\n{}\n", line("a"), line("a"), line("a")).into_bytes();
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = move |bound: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % bound as u64) as usize
        };
        let (mut bound, mut refused) = (0, 0);
        for _ in 0..500 {
            let mut bytes = ledger.clone();
            for _ in 0..=next(4) {
                let at = next(bytes.len() + 1);
                match next(4) {
                    0 if at < bytes.len() => bytes[at] = next(256) as u8,
                    1 => bytes.truncate(at),
                    2 => bytes.insert(at, next(256) as u8),
                    _ => {
                        let from = next(bytes.len() + 1);
                        let piece = bytes[from..].to_vec();
                        bytes.splice(at..at, piece);
                    }
                }
            }
            std::fs::write(&path, &bytes).expect("the file");
            let (_, unreadable) = NotifyingJournal::on_disk(&paths, &BTreeMap::new()).await;
            if unreadable.is_empty() {
                bound += 1;
            } else {
                refused += 1;
            }
        }
        assert!(
            bound > 0 && refused > 0,
            "the mutations reach both outcomes: {bound} bound, {refused} refused"
        );
    }

    /// A write that fails on a later account of a batch refuses the whole
    /// append: the earlier account's line is truncated away and nothing is
    /// folded, so the batch is all or nothing.
    #[tokio::test]
    async fn a_failed_write_rolls_the_whole_batch_back() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = |account: &str| dir.path().join(format!("{account}.jsonl"));
        let paths = BTreeMap::from([("a".to_string(), path("a")), ("b".to_string(), path("b"))]);
        let (journal, _) = NotifyingJournal::on_disk(&paths, &BTreeMap::new()).await;
        // A read-only handle in b's place: its write fails after a's landed.
        let unwritable = File::open(path("b")).expect("b's file");
        journal
            .files
            .lock()
            .unwrap()
            .insert("b".to_string(), unwritable);

        let refused = journal.append_money(&[halted("a"), halted("b")]).await;
        assert!(
            matches!(refused, Err(JournalError::Backend(_))),
            "{refused:?}"
        );
        for account in ["a", "b"] {
            let text = std::fs::read_to_string(path(account)).expect("the file");
            assert!(text.is_empty(), "{account} kept a refused line: {text:?}");
            assert_eq!(replayed(&journal, account).await, 0, "{account} folded");
        }
    }

    /// A probe leaves each file and the fold as they were, one file that takes no write refuses
    /// it, and the blanks a crash leaves behind cost a reopen nothing.
    #[tokio::test]
    async fn a_probe_leaves_the_ledger_as_it_was() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = |account: &str| dir.path().join(format!("{account}.jsonl"));
        let paths = BTreeMap::from([("a".to_string(), path("a")), ("b".to_string(), path("b"))]);
        let (journal, _) = NotifyingJournal::on_disk(&paths, &BTreeMap::new()).await;
        journal.append_money(&[halted("a")]).await.expect("a row");
        let held = std::fs::read(path("a")).expect("a's file");

        journal.answers().await.expect("both files take a write");
        assert_eq!(std::fs::read(path("a")).expect("a's file"), held);
        assert_eq!(std::fs::read(path("b")).expect("b's file"), b"");
        journal.append_money(&[halted("a")]).await.expect("a row");
        assert_eq!(replayed(&journal, "a").await, 2);

        journal.swap_file("b", File::open(path("b")).expect("b's file"));
        let refused = journal.answers().await;
        assert!(
            matches!(refused, Err(JournalError::Backend(_))),
            "{refused:?}"
        );
        drop(journal);

        let mut crashed = std::fs::read(path("a")).expect("a's file");
        crashed.extend([b' '; PROBE]);
        std::fs::write(path("a"), crashed).expect("a probe cut short");
        let (reopened, unreadable) = NotifyingJournal::on_disk(&paths, &BTreeMap::new()).await;
        assert!(unreadable.is_empty(), "{unreadable:?}");
        assert_eq!(replayed(&reopened, "a").await, 2);
    }

    /// A person's market buy of one MNQ on `account`.
    fn equity_intent(account: &str) -> taji_brokerage::intent::OrderIntent {
        use taji_brokerage::EquitySession;
        use taji_brokerage::intent::*;
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_types::ids::mint("intent"),
            account: account.into(),
            source: OrderSource::Human,
            ref_price: rust_decimal::Decimal::new(500, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().expect("a ts"),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "MNQ".into(),
                },
                side: Side::Buy,
                qty: rust_decimal::Decimal::ONE,
                entry: Some(Exec::Market),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        }
    }

    /// `intent`, received on `account`.
    fn received(account: &str, intent: &taji_brokerage::intent::OrderIntent) -> NewEvent {
        NewEvent::new(
            account,
            taji_types::clock::now(),
            EventKind::IntentReceived {
                intent: taji_brokerage::intent::OrderIntent {
                    account: account.into(),
                    ..intent.clone()
                },
            },
        )
    }

    /// `intent`'s ack on `account`.
    fn acked(account: &str, intent: &taji_brokerage::intent::OrderIntent) -> NewEvent {
        NewEvent::new(
            account,
            taji_types::clock::now(),
            EventKind::OrderAcked {
                native_id: None,
                intent_id: intent.intent_id,
                broker: "sim".into(),
                order_id: "o-1".into(),
            },
        )
    }

    /// `event` as its file line.
    fn line_of(event: &NewEvent) -> String {
        serde_json::to_string(&Line {
            stream_id: event.stream_id.clone(),
            ts: event.ts,
            kind: event.kind.clone(),
        })
        .expect("a line")
    }

    /// `account`'s fold, each row as its kind and, for a halt, its reason.
    async fn rows(journal: &NotifyingJournal, account: &str) -> Vec<String> {
        journal
            .inner
            .events_since(account, None)
            .await
            .expect("the fold reads")
            .into_iter()
            .map(|e| match e.kind {
                EventKind::Halted { reason, .. } => format!("Halted {reason}"),
                kind => kind.discriminant().to_string(),
            })
            .collect()
    }

    /// One intent id sent to a second account is refused before its line is
    /// written, so a reopen folds it where it was placed, whichever account
    /// sorts first.
    #[tokio::test]
    async fn one_intent_id_on_two_accounts_is_refused_unwritten_in_either_order() {
        for (first, second) in [("b", "a"), ("a", "b")] {
            let dir = tempfile::tempdir().expect("a temp dir");
            let path = |account: &str| dir.path().join(format!("{account}.jsonl"));
            let paths =
                BTreeMap::from([("a".to_string(), path("a")), ("b".to_string(), path("b"))]);
            let (journal, _) = NotifyingJournal::on_disk(&paths, &BTreeMap::new()).await;
            let intent = equity_intent(first);
            journal
                .append_money(&[received(first, &intent)])
                .await
                .expect("the intent");
            journal
                .append_money(&[acked(first, &intent)])
                .await
                .expect("its ack");

            let refused = journal.append_money(&[received(second, &intent)]).await;
            assert!(
                matches!(&refused, Err(JournalError::IntentIdOnAnotherStream { intent_id, stream_id })
                    if *intent_id == intent.intent_id && stream_id == first),
                "{refused:?}"
            );
            assert_eq!(
                std::fs::read_to_string(path(second)).expect("the file"),
                "",
                "{second} took a line"
            );
            let live = (rows(&journal, first).await, rows(&journal, second).await);
            assert_eq!(live.0, ["IntentReceived", "OrderAcked"]);
            drop(journal);

            let (reopened, unreadable) = NotifyingJournal::on_disk(&paths, &BTreeMap::new()).await;
            assert!(unreadable.is_empty(), "{unreadable:?}");
            assert_eq!(
                (rows(&reopened, first).await, rows(&reopened, second).await),
                live,
                "{first} first, then {second}"
            );
        }
    }

    /// A file an older build wrote may hold an intent another account's file
    /// holds too: neither account binds, whichever sorts first, and both files
    /// are left as they were.
    #[tokio::test]
    async fn an_intent_on_two_accounts_files_binds_neither_in_either_order() {
        for (placed, stray) in [("b", "a"), ("a", "b")] {
            let dir = tempfile::tempdir().expect("a temp dir");
            let path = |account: &str| dir.path().join(format!("{account}.jsonl"));
            let intent = equity_intent(placed);
            let held = format!(
                "{}\n{}\n",
                line_of(&received(placed, &intent)),
                line_of(&acked(placed, &intent))
            );
            let copy = format!("{}\n", line_of(&received(stray, &intent)));
            std::fs::write(path(placed), &held).expect("the placed file");
            std::fs::write(path(stray), &copy).expect("the stray file");
            std::fs::write(path("c"), format!("{}\n", line("c"))).expect("c");

            let (journal, unreadable) = NotifyingJournal::on_disk(
                &BTreeMap::from([
                    ("a".to_string(), path("a")),
                    ("b".to_string(), path("b")),
                    ("c".to_string(), path("c")),
                ]),
                &BTreeMap::new(),
            )
            .await;
            assert_eq!(unreadable.keys().collect::<Vec<_>>(), ["a", "b"]);
            for (account, other) in [(placed, stray), (stray, placed)] {
                let why = &unreadable[account];
                assert!(
                    why.contains(&intent.intent_id.to_string()) && why.contains(other),
                    "{account}: {why}"
                );
            }
            assert_eq!(replayed(&journal, "c").await, 1);
            journal
                .append_money(&[halted("a"), halted("b")])
                .await
                .expect("in memory alone");
            assert_eq!(std::fs::read_to_string(path(placed)).expect("a"), held);
            assert_eq!(std::fs::read_to_string(path(stray)).expect("b"), copy);
        }
    }

    /// A refused batch whose roll-back fails leaves a line the fold never
    /// held, so its account takes no later row: a reopen folds that line
    /// last, and no row served before it moves.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn an_account_whose_roll_back_failed_takes_no_later_row() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = |account: &str| dir.path().join(format!("{account}.jsonl"));
        let paths = BTreeMap::from([
            ("a".to_string(), path("a")),
            ("b".to_string(), path("b")),
            ("c".to_string(), path("c")),
        ]);
        let (journal, _) = NotifyingJournal::on_disk(&paths, &BTreeMap::new()).await;
        let halt = |account: &str, reason: &str| {
            NewEvent::new(
                account.to_string(),
                taji_types::clock::now(),
                EventKind::Halted {
                    scope: stadium::halt::HaltScope::Global,
                    taxonomy: stadium::halt::HaltTaxonomy::Other,
                    reason: reason.into(),
                },
            )
        };
        journal.append_money(&[halt("a", "a1")]).await.expect("a1");
        // a's file as a sealed memfd: it grows, and never shrinks back.
        let sealed: File =
            rustix::fs::memfd_create("a.jsonl", rustix::fs::MemfdFlags::ALLOW_SEALING)
                .expect("a memfd")
                .into();
        (&sealed)
            .write_all(&std::fs::read(path("a")).expect("a"))
            .expect("a's lines");
        rustix::fs::fcntl_add_seals(&sealed, rustix::fs::SealFlags::SHRINK).expect("sealed");
        {
            let mut files = journal.files.lock().unwrap();
            files.insert("a".to_string(), sealed.try_clone().expect("a handle"));
            files.insert("b".to_string(), File::open(path("b")).expect("b"));
        }

        let refused = journal
            .append_money(&[halt("a", "refused"), halt("b", "refused")])
            .await;
        assert!(
            matches!(refused, Err(JournalError::Backend(_))),
            "{refused:?}"
        );
        let later = journal.append_money(&[halt("a", "a2")]).await;
        assert!(
            matches!(later, Err(JournalError::Unavailable(_))),
            "{later:?}"
        );
        journal
            .append_money(&[halt("c", "c1")])
            .await
            .expect("another account still appends");
        let live = rows(&journal, "a").await;
        assert_eq!(live, ["Halted a1"]);

        let mut held = Vec::new();
        (&sealed).seek(SeekFrom::Start(0)).expect("rewound");
        (&sealed).read_to_end(&mut held).expect("a's lines");
        std::fs::write(path("a"), held).expect("a's file as the memfd holds it");
        let (reopened, unreadable) = NotifyingJournal::on_disk(&paths, &BTreeMap::new()).await;
        assert!(unreadable.is_empty(), "{unreadable:?}");
        assert_eq!(rows(&reopened, "a").await, ["Halted a1", "Halted refused"]);
    }

    /// Files an older build wrote, P = [I], Q = [a copy of I, J], R = [a copy
    /// of J]: none binds, whichever way the names sort, since each shares an
    /// intent with another, and R folds no order it never placed.
    #[tokio::test]
    async fn a_chain_of_shared_intents_binds_none_whatever_the_names() {
        for (p, q, r) in [("a", "b", "c"), ("b", "a", "c")] {
            let dir = tempfile::tempdir().expect("a temp dir");
            let path = |account: &str| dir.path().join(format!("{account}.jsonl"));
            let (i, j) = (equity_intent(p), equity_intent(q));
            let file =
                |lines: &[NewEvent]| lines.iter().map(|e| line_of(e) + "\n").collect::<String>();
            std::fs::write(path(p), file(&[received(p, &i)])).expect("P");
            std::fs::write(path(q), file(&[received(q, &i), received(q, &j)])).expect("Q");
            std::fs::write(path(r), file(&[received(r, &j)])).expect("R");

            let (journal, unreadable) = NotifyingJournal::on_disk(
                &["a", "b", "c"]
                    .map(|account| (account.to_string(), path(account)))
                    .into(),
                &BTreeMap::new(),
            )
            .await;

            assert_eq!(
                unreadable.keys().collect::<Vec<_>>(),
                ["a", "b", "c"],
                "P {p}, Q {q}, R {r}"
            );
            assert!(rows(&journal, r).await.is_empty(), "P {p}, Q {q}, R {r}");
        }
    }

    /// A file read beside the bound ones, an account whose venue did not bind
    /// this boot, holds an intent a bound account's file holds too: the bound
    /// account is refused, as it is on the boot where both bind.
    #[tokio::test]
    async fn an_intent_an_unbound_accounts_file_holds_too_refuses_the_bound_one() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = |account: &str| dir.path().join(format!("{account}.jsonl"));
        let intent = equity_intent("q");
        std::fs::write(
            path("q"),
            format!(
                "{}\n{}\n",
                line_of(&received("q", &intent)),
                line_of(&acked("q", &intent))
            ),
        )
        .expect("q");
        std::fs::write(path("p"), format!("{}\n", line_of(&received("p", &intent)))).expect("p");

        let (journal, unreadable) = NotifyingJournal::on_disk(
            &BTreeMap::from([("p".to_string(), path("p"))]),
            &BTreeMap::from([("q".to_string(), path("q"))]),
        )
        .await;

        assert_eq!(unreadable.keys().collect::<Vec<_>>(), ["p"]);
        assert!(
            unreadable["p"].contains(&intent.intent_id.to_string())
                && unreadable["p"].contains("q"),
            "{unreadable:?}"
        );
        assert!(rows(&journal, "p").await.is_empty());
    }

    /// An intent an unbound account's file holds is that account's: a bound
    /// account's place under its id is refused with nothing written, and the
    /// journal names its holder.
    #[tokio::test]
    async fn an_intent_an_unbound_accounts_file_holds_is_refused_unwritten() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = |account: &str| dir.path().join(format!("{account}.jsonl"));
        let intent = equity_intent("q");
        std::fs::write(path("q"), format!("{}\n", line_of(&received("q", &intent)))).expect("q");
        let (journal, unreadable) = NotifyingJournal::on_disk(
            &BTreeMap::from([("p".to_string(), path("p"))]),
            &BTreeMap::from([("q".to_string(), path("q"))]),
        )
        .await;
        assert!(unreadable.is_empty(), "{unreadable:?}");

        let refused = journal.append_money(&[received("p", &intent)]).await;

        assert!(
            matches!(&refused, Err(JournalError::IntentIdOnAnotherStream { intent_id, stream_id })
                if *intent_id == intent.intent_id && stream_id == "q"),
            "{refused:?}"
        );
        assert_eq!(std::fs::read_to_string(path("p")).expect("p"), "");
        assert_eq!(
            journal
                .intent_stream(intent.intent_id)
                .await
                .expect("answers"),
            Some("q".to_string())
        );
    }

    /// The fold decides a batch before it is written, so a batch it refuses
    /// leaves the file as it was even where a roll-back could not shrink it,
    /// and its account keeps taking rows.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_refused_batch_never_reaches_a_file_that_cannot_shrink() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = |account: &str| dir.path().join(format!("{account}.jsonl"));
        let (journal, _) = NotifyingJournal::on_disk(
            &BTreeMap::from([("a".to_string(), path("a")), ("b".to_string(), path("b"))]),
            &BTreeMap::new(),
        )
        .await;
        let intent = equity_intent("a");
        journal
            .append_money(&[received("a", &intent)])
            .await
            .expect("a's intent");
        // b's file as a sealed memfd: it grows, and never shrinks back.
        let sealed: File =
            rustix::fs::memfd_create("b.jsonl", rustix::fs::MemfdFlags::ALLOW_SEALING)
                .expect("a memfd")
                .into();
        rustix::fs::fcntl_add_seals(&sealed, rustix::fs::SealFlags::SHRINK).expect("sealed");
        journal
            .files
            .lock()
            .unwrap()
            .insert("b".to_string(), sealed.try_clone().expect("b's handle"));

        let refused = journal.append_money(&[received("b", &intent)]).await;

        assert!(
            matches!(&refused, Err(JournalError::IntentIdOnAnotherStream { .. })),
            "{refused:?}"
        );
        let mut held = String::new();
        (&sealed).seek(SeekFrom::Start(0)).expect("rewound");
        (&sealed).read_to_string(&mut held).expect("b's lines");
        assert_eq!(held, "");
        assert!(journal.unrolled.lock().unwrap().is_empty());
        journal
            .append_money(&[halted("b")])
            .await
            .expect("b still takes rows");
    }

    /// A reconcile pass's adoption is an append, so it announces its account:
    /// the seat runner delivers the correction without waiting for a bar.
    #[tokio::test]
    async fn an_adoption_announces_its_account() {
        let journal = NotifyingJournal::in_memory();
        let mut heard = journal.subscribe();
        journal
            .append_money(&[NewEvent::new(
                "a",
                taji_types::clock::now(),
                EventKind::PositionAdjusted {
                    source: stadium::event::TerminalSource::HumanReported,
                    reason: "adopted".into(),
                    adjustment_id: format!("adopt:{}", uuid::Uuid::nil()),
                    body: stadium::event::AdjustmentBody::LegOffset {
                        instrument_id: "BTC/USD".into(),
                        instrument: taji_brokerage::intent::Instrument::Crypto {
                            pair: "BTC/USD".into(),
                        },
                        quantity_delta: rust_decimal::Decimal::new(-2501, 9),
                    },
                },
            )])
            .await
            .expect("the append commits");
        assert_eq!(heard.recv().await.expect("announced").accounts, ["a"]);
    }
}
