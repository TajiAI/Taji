//! In-memory Journal: the hermetic test journal, and the in-memory store a host may wrap
//! with its own persistence and replay at boot.
//! Dedupe, the ownership claim and id-ASC ordering are contract-suite-enforced, and `ts` is
//! canonicalized to microsecond resolution.

use super::claim::{self, Decision};
use super::{AppendOutcome, Journal, canonicalize_ts};
use crate::error::JournalError;
use crate::event::{Event, EventId, EventKind, NewEvent, dedupe_keys, index_keys};
use crate::projection::source_key;
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;

#[derive(Default, Clone)]
struct Inner {
    rows: Vec<Event>,
    /// Each stream's rows as indices into `rows`, id ASC: a stream read never scans the others.
    by_stream: HashMap<String, Vec<usize>>,
    next_id: i64,
    intent_dedupe: HashMap<uuid::Uuid, EventId>,
    /// `(stream_id, broker, execution_id) -> EventId`.
    ///
    /// The STREAM is in the key because `ux_events_broker_exec` carries it, and this
    /// map mirrors that index. `intent_dedupe` deliberately does NOT
    /// take a stream: `ux_events_intent_id` is `(intent_id)` alone, still global,
    /// and correctly so -- an `intent_id` is a v7 UUID minted per intent, so two
    /// streams cannot mint one by construction rather than by convention.
    exec_dedupe: HashMap<(String, String, String), EventId>,
    /// The Mem mirror of the `claims` table.
    claims: BTreeMap<String, ClaimRow>,
    down: bool,
}

impl Inner {
    /// `stream_id`'s rows, id ASC.
    fn stream(&self, stream_id: &str) -> impl Iterator<Item = &Event> {
        (self.by_stream.get(stream_id).into_iter().flatten()).map(|&i| &self.rows[i])
    }
}

/// Mirrors the `claims` row; only `owner` is read.
#[derive(Clone)]
struct ClaimRow {
    owner: String,
}

#[derive(Default)]
pub struct MemJournal {
    inner: Mutex<Inner>,
}

impl MemJournal {
    pub fn new() -> Self {
        Self::default()
    }

    /// Test hook: simulate journal-down (money lane must refuse).
    pub fn set_down(&self, down: bool) {
        self.inner.lock().unwrap().down = down;
    }

    /// Append rows a durable store already committed, as a host replays its file at boot:
    /// dedupe applies, but no claim is adjudicated or recorded. A claim was decided when its row
    /// was first written, against every stream as it stood then; a replay taking the streams one
    /// after another would see a different history, so the next admitted claim re-establishes
    /// the row from the fold.
    pub fn replay(&self, events: &[NewEvent]) -> Result<(), JournalError> {
        self.append(events, false).map(drop)
    }

    /// The money-lane append, all or nothing; a seat's intent is claim-checked only when `claims`.
    fn append(
        &self,
        events: &[NewEvent],
        claims: bool,
    ) -> Result<Vec<AppendOutcome>, JournalError> {
        let mut live = self.inner.lock().unwrap();
        if live.down {
            return Err(JournalError::Unavailable("mem journal down".into()));
        }
        // A refused batch rolls back; commit the staged copy only on `Ok`.
        let mut staged = live.clone();
        let g = &mut staged;
        let mut outcomes = Vec::with_capacity(events.len());
        for ne in events {
            let keys = dedupe_keys(ne);
            // Dedupe hit: report the EXISTING row's id + kind (a terminal
            // writer compares TerminalState against what it
            // submitted).
            let hit = if let Some(iid) = keys.intent_id {
                g.intent_dedupe.get(&iid).copied()
            } else if let Some((broker, exec)) = &keys.broker_execution {
                g.exec_dedupe
                    .get(&(ne.stream_id.clone(), broker.clone(), exec.clone()))
                    .copied()
            } else {
                None
            };
            if let Some(existing_id) = hit {
                let existing_kind = g
                    .rows
                    .iter()
                    .find(|e| e.id == existing_id)
                    .map(|e| e.kind.clone())
                    .expect("dedupe map entries always point at a stored row");
                outcomes.push(AppendOutcome {
                    id: existing_id,
                    existing: Some(existing_kind),
                });
                continue;
            }
            if claims {
                claim(g, ne)?;
            }
            g.next_id += 1;
            let id = EventId(g.next_id);
            // Canonicalize to microsecond resolution (journal/mod.rs::canonicalize_ts).
            // Uses business ts as commit
            // proxy (contract only checks ordering).
            let ts = canonicalize_ts(ne.ts);
            g.by_stream
                .entry(ne.stream_id.clone())
                .or_default()
                .push(g.rows.len());
            g.rows.push(Event {
                id,
                stream_id: ne.stream_id.clone(),
                ts,
                committed_at: ts,
                kind: ne.kind.clone(),
            });
            if let Some(iid) = keys.intent_id {
                g.intent_dedupe.insert(iid, id);
            }
            if let Some((broker, exec)) = keys.broker_execution {
                g.exec_dedupe
                    .insert((ne.stream_id.clone(), broker, exec), id);
            }
            outcomes.push(AppendOutcome { id, existing: None });
        }
        *live = staged;
        Ok(outcomes)
    }

    /// Test hook: write a `claims` row outside the claiming transaction.
    pub fn set_claim_owner(&self, claim_key: &str, owner: &str) {
        self.inner.lock().unwrap().claims.insert(
            claim_key.to_string(),
            ClaimRow {
                owner: owner.to_string(),
            },
        );
    }
}

/// The claim step over the staged copy.
fn claim(g: &mut Inner, ne: &NewEvent) -> Result<(), JournalError> {
    let EventKind::IntentReceived { intent } = &ne.kind else {
        return Ok(());
    };
    // A deduped intent never reaches here: the caller's dedupe hit precedes the claim.
    // Manual trading is never claim-checked, and a seat owns its key across
    // every account.
    if !matches!(intent.source, taji_brokerage::intent::OrderSource::Seat(_)) {
        return Ok(());
    }
    let me = source_key(&intent.source);
    let row = ClaimRow { owner: me.clone() };
    for key in index_keys(&ne.kind).claim_keys {
        let row_owner = match g.claims.get(&key) {
            Some(r) => Some(r.owner.clone()),
            None => {
                g.claims.insert(key.clone(), row.clone());
                None
            }
        };
        if row_owner.as_deref() == Some(me.as_str()) {
            continue;
        }
        let slice = claim::select(&g.rows, &key);
        match claim::decide(&me, &ne.stream_id, &key, row_owner.as_deref(), &slice) {
            Decision::Proceed => {}
            Decision::Takeover => {
                g.claims.insert(key, row.clone());
            }
            Decision::Conflict { owner } => {
                return Err(JournalError::OwnershipConflict {
                    claim_key: key,
                    owner,
                });
            }
            Decision::Contradiction {
                row_owner,
                fold_owner,
            } => {
                return Err(JournalError::OwnershipContradiction {
                    claim_key: key,
                    row_owner,
                    fold_owner,
                });
            }
        }
    }
    Ok(())
}

impl Journal for MemJournal {
    fn durable(&self) -> bool {
        false // in-memory: evaporates on process death (a guard refuses
        // it under a live broker).
    }

    fn append_money_reporting<'a>(
        &'a self,
        events: &'a [NewEvent],
    ) -> Pin<Box<dyn Future<Output = Result<Vec<AppendOutcome>, JournalError>> + Send + 'a>> {
        Box::pin(async move { self.append(events, true) })
    }

    fn events_since<'a>(
        &'a self,
        stream_id: &'a str,
        after: Option<EventId>,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<Event>, JournalError>> + Send + 'a>> {
        Box::pin(async move {
            let g = self.inner.lock().unwrap();
            let cut = after.map(|e| e.0).unwrap_or(0);
            Ok(g.stream(stream_id)
                .filter(|e| e.id.0 > cut)
                .cloned()
                .collect())
        })
    }

    fn events_in_range<'a>(
        &'a self,
        stream_id: &'a str,
        start: jiff::Timestamp,
        end: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<Event>, JournalError>> + Send + 'a>> {
        Box::pin(async move {
            let g = self.inner.lock().unwrap();
            Ok(g.stream(stream_id)
                .filter(|e| e.ts >= start && e.ts < end)
                .cloned()
                .collect())
        })
    }

    fn stream_ids<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<String>, JournalError>> + Send + 'a>> {
        Box::pin(async move {
            let g = self.inner.lock().unwrap();
            let mut out: Vec<String> = g.by_stream.keys().cloned().collect();
            out.sort();
            Ok(out)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::EventKind;
    use rust_decimal::Decimal;

    #[tokio::test]
    async fn append_money_canonicalizes_ts_to_microseconds() {
        let j = MemJournal::new();
        let with_nanos: jiff::Timestamp = "2026-07-06T14:30:00.123456789Z".parse().unwrap();
        let ids = j
            .append_money(&[NewEvent::new(
                "acctA",
                with_nanos,
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: uuid::Uuid::now_v7(),
                    broker: "third".into(),
                    order_id: "o1".into(),
                },
            )])
            .await
            .unwrap();
        let read = j.events_since("acctA", None).await.unwrap();
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].id, ids[0]);
        assert_eq!(read[0].ts, canonicalize_ts(with_nanos));
        assert_ne!(read[0].ts, with_nanos, "nanosecond part must be truncated");
    }

    #[tokio::test]
    async fn append_money_refuses_when_down() {
        let j = MemJournal::new();
        j.set_down(true);
        let err = j
            .append_money(&[NewEvent::new(
                "acctA",
                "2026-07-06T14:30:00Z".parse().unwrap(),
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: uuid::Uuid::now_v7(),
                    broker: "third".into(),
                    order_id: "o1".into(),
                },
            )])
            .await
            .unwrap_err();
        assert!(matches!(err, JournalError::Unavailable(_)));
    }

    #[tokio::test]
    async fn events_in_range_is_half_open_and_stream_scoped() {
        let j = MemJournal::new();
        let t0: jiff::Timestamp = "2026-07-06T14:00:00Z".parse().unwrap();
        let t1: jiff::Timestamp = "2026-07-06T15:00:00Z".parse().unwrap();
        let t2: jiff::Timestamp = "2026-07-06T16:00:00Z".parse().unwrap();
        for (stream, ts) in [("acctA", t0), ("acctA", t1), ("acctB", t1)] {
            j.append_money(&[NewEvent::new(
                stream,
                ts,
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: uuid::Uuid::now_v7(),
                    broker: "third".into(),
                    order_id: "o".into(),
                },
            )])
            .await
            .unwrap();
        }
        let in_range = j.events_in_range("acctA", t0, t1).await.unwrap();
        assert_eq!(in_range.len(), 1, "end is exclusive; only t0 qualifies");
        assert_eq!(in_range[0].ts, t0);
        let in_range_incl_t1 = j.events_in_range("acctA", t0, t2).await.unwrap();
        assert_eq!(in_range_incl_t1.len(), 2);
    }

    #[tokio::test]
    async fn dedupe_by_intent_id_returns_existing_id_not_a_second_row() {
        let j = MemJournal::new();
        let iid = uuid::Uuid::now_v7();
        let intent = sample_intent(iid);
        let ts: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
        let a = j
            .append_money(&[NewEvent::new(
                "acctA",
                ts,
                EventKind::IntentReceived {
                    intent: intent.clone(),
                },
            )])
            .await
            .unwrap();
        let b = j
            .append_money(&[NewEvent::new(
                "acctA",
                ts,
                EventKind::IntentReceived { intent },
            )])
            .await
            .unwrap();
        assert_eq!(a, b);
        assert_eq!(j.events_since("acctA", None).await.unwrap().len(), 1);
    }

    fn sample_intent(iid: uuid::Uuid) -> taji_brokerage::intent::OrderIntent {
        use taji_brokerage::EquitySession;
        use taji_brokerage::intent::*;
        OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: "5RH00000".into(),
            source: OrderSource::Seat("demo".into()),
            ref_price: Decimal::new(500, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: vec![Leg {
                    instrument: Instrument::Option {
                        root: "XSP".into(),
                        expiry: jiff::civil::date(2026, 7, 6),
                        strike: Decimal::new(480, 0),
                        right: OptionRight::Put,
                    },
                    side: Side::Sell,
                    ratio: 1,
                    effect: Some(PositionIntentEffect::Open),
                }],
                qty: Decimal::ONE,
                net: NetPrice::Credit(Decimal::new(95, 2)),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        }
    }
}
