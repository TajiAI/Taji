//! Block 4: the harvested `MemJournal` behind the pinned `Journal` trait, the
//! append notification the read model wakes on, and the file that makes the
//! ledger outlive the process.
//!
//! Durability is one JSON-lines file per account, written before the in-memory
//! append commits and replayed into `MemJournal` at boot. The fold is therefore
//! the same fold either way — nothing above reads the file — and what the extra
//! layer buys is that boot reconcile meets its OWN open orders instead of an
//! empty history it must attribute entirely to strangers.
//!
//! A torn tail (a crash mid-append: an unterminated line that will not parse)
//! is dropped at boot. A bad line inside the file refuses that account, never
//! a skip: half a ledger is a wrong book, and a wrong book is worse than no
//! account.

use std::collections::BTreeMap;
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

/// One appended event as a file line. `NewEvent` is not `Serialize`, so this
/// mirrors its three fields rather than wrapping it; `EventKind` is
/// serde-tagged, so the whole row is one flat JSON object.
#[derive(serde::Serialize, serde::Deserialize)]
struct Line {
    stream_id: String,
    ts: jiff::Timestamp,
    kind: EventKind,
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
        }
    }

    /// Wait out the append in flight, then refuse every later one: what a root
    /// being replaced does before the next one replays these files.
    pub(crate) async fn drain(&self) {
        let _appending = self.appending.lock().await;
        self.drained
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// The journal over `paths` — one file per account, every line already in
    /// them replayed into the fold — and the accounts whose file would not
    /// open or replay, with why. Those get no file, so their appends fold in
    /// memory alone; the events replayed before their bad line stay in the
    /// fold, read by nothing, since such an account gets no actor. Creates
    /// each file and its directory when neither exists. An empty map is
    /// [`Self::in_memory`].
    pub(crate) async fn on_disk(
        paths: &BTreeMap<String, PathBuf>,
    ) -> (Self, BTreeMap<String, String>) {
        let mut journal = Self::in_memory();
        let mut unreadable = BTreeMap::new();
        for (account, path) in paths {
            match journal.open(path) {
                Ok(file) => {
                    journal
                        .files
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(account.clone(), file);
                }
                Err(why) => {
                    log::warn!("account {account}: journal: {why}");
                    unreadable.insert(account.clone(), why);
                }
            }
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
    /// folded that the file does not hold.
    ///
    /// Sync, so no lock is held across an await.
    fn write_lines(&self, events: &[NewEvent]) -> Result<BTreeMap<String, u64>, JournalError> {
        let mut files = self.files.lock().unwrap_or_else(|e| e.into_inner());
        let mut before = BTreeMap::new();
        if files.is_empty() {
            return Ok(before);
        }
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
        for (account, batch) in batches {
            let file = files
                .get_mut(account)
                .expect("only accounts with a file are batched");
            let written = file.seek(SeekFrom::End(0)).and_then(|len| {
                before.insert(account.to_string(), len);
                file.write_all(batch.as_bytes())?;
                file.flush()?;
                file.sync_data()
            });
            if let Err(e) = written {
                roll_back(&mut files, &before);
                return Err(JournalError::Backend(format!("journal append: {e}")));
            }
        }
        Ok(before)
    }
}

/// Truncate each file back to its length before a refused batch.
fn roll_back(files: &mut BTreeMap<String, File>, before: &BTreeMap<String, u64>) {
    for (account, len) in before {
        if let Some(file) = files.get_mut(account)
            && let Err(e) = file.set_len(*len).and_then(|()| file.sync_data())
        {
            log::error!("journal {account}: a refused append was not rolled back: {e}");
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

    /// Written before the fold commits, and rolled back when the fold
    /// refuses, so the file never holds a line the fold refused.
    fn append_money_reporting<'a>(
        &'a self,
        events: &'a [NewEvent],
    ) -> Pin<Box<dyn Future<Output = Result<Vec<AppendOutcome>, JournalError>> + Send + 'a>> {
        Box::pin(async move {
            let _appending = self.appending.lock().await;
            if self.drained.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(JournalError::Unavailable(
                    "the journal was drained: its root is being replaced".into(),
                ));
            }
            let before = self.write_lines(events)?;
            let outcomes = match self.inner.append_money_reporting(events).await {
                Ok(outcomes) => outcomes,
                Err(e) => {
                    roll_back(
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
            jiff::Timestamp::now(),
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

        let (journal, unreadable) =
            NotifyingJournal::on_disk(&BTreeMap::from([("A".to_string(), path.clone())])).await;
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

        let (journal, unreadable) =
            NotifyingJournal::on_disk(&BTreeMap::from([("A".to_string(), path.clone())])).await;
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

        let (journal, unreadable) = NotifyingJournal::on_disk(&BTreeMap::from([
            ("a".to_string(), path("a")),
            ("b".to_string(), path("b")),
        ]))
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

    /// The file is written before the fold commits: a batch the fold refuses
    /// is rolled back, so the next boot never replays a refused line.
    #[tokio::test]
    async fn a_refused_fold_rolls_the_file_back() {
        use taji_brokerage::EquitySession;
        use taji_brokerage::intent::*;
        let intent = |seat: &str| OrderIntent {
            hedge_ref: None,
            intent_id: uuid::Uuid::now_v7(),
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
        let event = |kind: EventKind| NewEvent::new("a", jiff::Timestamp::now(), kind);
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = dir.path().join("a.jsonl");
        let paths = BTreeMap::from([("a".to_string(), path.clone())]);
        let (journal, _) = NotifyingJournal::on_disk(&paths).await;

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

        let (reopened, unreadable) = NotifyingJournal::on_disk(&paths).await;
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
            intent_id: uuid::Uuid::now_v7(),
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
            NewEvent::new(account.to_string(), jiff::Timestamp::now(), kind)
        };
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = |account: &str| dir.path().join(format!("{account}.jsonl"));
        let paths = BTreeMap::from([("a".to_string(), path("a")), ("b".to_string(), path("b"))]);
        let (journal, _) = NotifyingJournal::on_disk(&paths).await;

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

        let (reopened, unreadable) = NotifyingJournal::on_disk(&paths).await;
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
        let (journal, _) = NotifyingJournal::on_disk(&BTreeMap::from([
            ("a".to_string(), path("a")),
            ("b".to_string(), path("b")),
        ]))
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
            let (_, unreadable) = NotifyingJournal::on_disk(&paths).await;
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
        let (journal, _) = NotifyingJournal::on_disk(&paths).await;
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

    /// A reconcile pass's adoption is an append, so it announces its account:
    /// the seat runner delivers the correction without waiting for a bar.
    #[tokio::test]
    async fn an_adoption_announces_its_account() {
        let journal = NotifyingJournal::in_memory();
        let mut heard = journal.subscribe();
        journal
            .append_money(&[NewEvent::new(
                "a",
                jiff::Timestamp::now(),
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
