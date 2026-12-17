//! The journal contract suite, run against MemJournal.
//! Fixture timestamps below are whole-second (no fractional part), already
//! microsecond-safe. The contract deliberately does NOT assert `committed_at`:
//! MemJournal uses the business `ts` as a commit-time proxy. The gate is
//! id-ordering + fold results + canonicalized business `ts`.

use stadium::clock::Clock;
use stadium::error::JournalError;
use stadium::event::*;
use stadium::halt::{HaltController, HaltScope, HaltTaxonomy, escalate_terminal_contradictions};
use stadium::journal::{Journal, mem::MemJournal};
use stadium::projection::Projections;
use std::sync::Arc;
use taji_brokerage::FillSource;

async fn append_one(j: &dyn Journal, stream: &str, kind: EventKind) -> EventId {
    j.append_money(&[NewEvent::new(
        stream,
        "2026-07-06T14:30:00Z".parse().unwrap(),
        kind,
    )])
    .await
    .unwrap()[0]
}

pub async fn assert_journal_contract(j: &dyn Journal) {
    let iid = taji_brokerage::ids::mint("intent");
    // 1. append + read-back in id ASC.
    let id1 = append_one(
        j,
        "acctA",
        EventKind::OrderAcked {
            native_id: None,
            intent_id: iid,
            broker: "third".into(),
            order_id: "o1".into(),
        },
    )
    .await;
    let read = j.events_since("acctA", None).await.unwrap();
    assert_eq!(read.len(), 1);
    assert_eq!(read[0].id, id1);
    // 2. dedupe: same execution twice => ONE row, same id returned.
    let fill = EventKind::LegFilled {
        intent_id: iid,
        broker: "third".into(),
        order_id: "o1".into(),
        instrument_id: "XSP260706P09023000".into(),
        side: taji_brokerage::intent::Side::Sell,
        price: rust_decimal::Decimal::new(20, 2),
        quantity: rust_decimal::Decimal::ONE,
        fee: None,
        fee_in_kind: None,
        execution_id: "e1".into(),
        fill_source: FillSource::BrokerWire,
        role: None,
        tranche: None,
    };
    let a = append_one(j, "acctA", fill.clone()).await;
    let b = append_one(j, "acctA", fill.clone()).await;
    assert_eq!(
        a, b,
        "duplicate execution dedupes to the same EventId (no second row)"
    );
    let all = j.events_since("acctA", None).await.unwrap();
    assert_eq!(
        all.iter()
            .filter(|e| matches!(&e.kind, EventKind::LegFilled { .. }))
            .count(),
        1
    );
    // 3. stream isolation.
    append_one(
        j,
        "acctB",
        EventKind::OrderAcked {
            native_id: None,
            intent_id: taji_brokerage::ids::mint("intent"),
            broker: "third".into(),
            order_id: "o2".into(),
        },
    )
    .await;
    assert_eq!(j.events_since("acctA", None).await.unwrap().len(), 2);
    // 4. since-cursor.
    assert_eq!(j.events_since("acctA", Some(id1)).await.unwrap().len(), 1);
    // 5. IntentReceived dedupe: same intent (same intent_id) appended twice
    // => ONE row, same id returned (the intent_dedupe map). Fresh stream ("acctC") so this composes cleanly with the
    // acctA count assertions above rather than perturbing them.
    let intent = sample_intent(taji_brokerage::ids::mint("intent"));
    let ir_a = append_one(
        j,
        "acctC",
        EventKind::IntentReceived {
            intent: intent.clone(),
        },
    )
    .await;
    let ir_b = append_one(
        j,
        "acctC",
        EventKind::IntentReceived {
            intent: intent.clone(),
        },
    )
    .await;
    assert_eq!(
        ir_a, ir_b,
        "duplicate IntentReceived dedupes to the same EventId (no second row)"
    );
    let acct_c = j.events_since("acctC", None).await.unwrap();
    assert_eq!(
        acct_c
            .iter()
            .filter(|e| matches!(&e.kind, EventKind::IntentReceived { .. }))
            .count(),
        1
    );
    // 5b. The same intent on ANOTHER stream is no duplicate: refused, nothing appended, so
    // which stream holds an id never turns on the order of appends.
    let iid = intent.intent_id;
    let elsewhere = j
        .append_money(&[NewEvent::new(
            "acctC2",
            "2026-07-06T14:30:00Z".parse().unwrap(),
            EventKind::IntentReceived { intent },
        )])
        .await;
    assert!(
        matches!(&elsewhere, Err(JournalError::IntentIdOnAnotherStream { intent_id, stream_id })
            if *intent_id == iid && stream_id == "acctC"),
        "{elsewhere:?}"
    );
    assert!(j.events_since("acctC2", None).await.unwrap().is_empty());
    assert_eq!(
        j.intent_stream(iid).await.unwrap().as_deref(),
        Some("acctC")
    );
    assert_eq!(
        j.intent_stream(taji_brokerage::ids::mint("intent"))
            .await
            .unwrap(),
        None
    );
    // 6. `CancelRequested` is a valid kind — appending one reads back with its discriminant and
    // dedupes on the reserved `(broker, "cancel:{order_id}")` key: a re-issued
    // cancel (a different `reason`, same order) returns the FIRST row's id, no
    // second row (the reason is journal-invisible after dedupe).
    let cancel_iid = taji_brokerage::ids::mint("intent");
    let cancel_a = EventKind::CancelRequested {
        intent_id: cancel_iid,
        order_id: "o-cancel-1".into(),
        broker: "third".into(),
        reason: "walk rung 2 timeout".into(),
    };
    let cancel_b = EventKind::CancelRequested {
        intent_id: cancel_iid,
        order_id: "o-cancel-1".into(),
        broker: "third".into(),
        reason: "boot disposal".into(),
    };
    let c1 = append_one(j, "acctD", cancel_a).await;
    let c2 = append_one(j, "acctD", cancel_b).await;
    assert_eq!(
        c1, c2,
        "a re-issued CancelRequested dedupes to the FIRST row (reserved cancel: key)"
    );
    let acct_d = j.events_since("acctD", None).await.unwrap();
    assert_eq!(
        acct_d.len(),
        1,
        "one CancelRequested row (re-issue deduped)"
    );
    assert_eq!(
        acct_d[0].kind.discriminant(),
        "CancelRequested",
        "reads back with its discriminant"
    );
    // 7. A Settlement-provenance `PositionAdjusted` with the
    // restructured `ComboSettlement` body round-trips through the journal and structurally dedupes on the
    // reserved `("reconciler", "expiry:{underlying}:{date}:{n}")` key: a re-run
    // of the same synthesis output returns the FIRST row's id, no second row
    // (the mechanism, same as humanflatten).
    let settle = EventKind::PositionAdjusted {
        source: TerminalSource::Settlement,
        reason: "XSP 2026-07-06 settled".into(),
        adjustment_id: "expiry:XSP:2026-07-06:0".into(),
        body: AdjustmentBody::ComboSettlement {
            underlying: "XSP".into(),
            settlement_date: jiff::civil::date(2026, 7, 6),
            held_release: rust_decimal::Decimal::new(4, 0),
            legs: vec![SettledLeg {
                instrument_id: "XSP260706P09004000".into(),
                instrument: taji_brokerage::intent::Instrument::of_symbol("XSP260706P09004000")
                    .unwrap(),
                quantity_delta: rust_decimal::Decimal::new(4, 0),
            }],
        },
    };
    let s1 = append_one(j, "acctE", settle.clone()).await;
    let s2 = append_one(j, "acctE", settle).await;
    assert_eq!(
        s1, s2,
        "a re-run ComboSettlement dedupes to the FIRST row (reserved expiry: key)"
    );
    let acct_e = j.events_since("acctE", None).await.unwrap();
    assert_eq!(acct_e.len(), 1, "one ComboSettlement row (re-run deduped)");
    assert!(
        matches!(
            &acct_e[0].kind,
            EventKind::PositionAdjusted {
                body: AdjustmentBody::ComboSettlement { .. },
                ..
            }
        ),
        "reads back with the ComboSettlement body (kind string unchanged)"
    );
    // 8. `SeatDecision` — its dedupe key is exercised here.
    //
    // 8a. Idempotency, within one account: re-taking the SAME decision after a
    // crash returns the FIRST row's id, no second row.
    let decision = |decision_id: &str, token: &str| EventKind::SeatDecision {
        source: taji_brokerage::intent::OrderSource::Seat("demo".into()),
        decision_id: decision_id.into(),
        decision: token.into(),
        detail: serde_json::json!({ "reload_decision": "NoTrigger", "side": "call" }),
    };
    let d1 = append_one(
        j,
        "acctF",
        decision("reload:done:call:2026-07-17", "RELOAD_NO_TRIGGER"),
    )
    .await;
    let d2 = append_one(
        j,
        "acctF",
        decision("reload:done:call:2026-07-17", "RELOAD_NO_TRIGGER"),
    )
    .await;
    assert_eq!(
        d1, d2,
        "a re-taken decision dedupes to the FIRST row (reserved decision: key)"
    );
    let acct_f = j.events_since("acctF", None).await.unwrap();
    assert_eq!(acct_f.len(), 1, "one decision row (re-take deduped)");
    assert_eq!(
        acct_f[0].kind.discriminant(),
        "SeatDecision",
        "reads back with its discriminant"
    );
    // 8b. Cross-account SCOPE, now DOUBLY guaranteed — and that is worth stating,
    // because a guard whose two reasons both hold is a guard that stops
    // distinguishing them. A `decision_id` is deterministic from a seat's
    // account-free episode tuple, so two accounts running the same seat on the
    // same session mint the SAME id; they must NOT dedupe against each other,
    // because an erased decision leaves that wing replaying as never-decided and
    // every restart re-decides it against new inputs. That is prevented
    // twice over: `event::dedupe_keys` embeds `{stream_id}` in the key VALUE, AND
    // `ux_events_broker_exec` carries `stream_id` as an index COLUMN
    // (`20261125000000_journal.sql`).
    //
    // So this assertion does not isolate the key embedding — deleting the
    // embedding leaves it green. The embedding is pinned white-box instead, on
    // `dedupe_keys` output directly, by
    // `event.rs::a_decision_key_is_scoped_to_its_account_and_its_seat`; that is
    // the test to mutate if you want to know whether the embedding still earns its
    // place. What THIS assertion still uniquely covers is the end-to-end path
    // through the journal, which no unit test reaches.
    // The two rows carry DIFFERENT decisions to make the erasure unmistakable if it
    // ever returns.
    let g1 = append_one(
        j,
        "acctG",
        decision("reload:done:call:2026-07-17", "RELOAD_NO_TRIGGER"),
    )
    .await;
    let h1 = append_one(
        j,
        "acctH",
        decision("reload:done:call:2026-07-17", "RELOAD_CUTOFF_SKIP"),
    )
    .await;
    assert_ne!(
        g1, h1,
        "two accounts' identical decision ids are distinct rows"
    );
    for (stream, expect) in [
        ("acctG", "RELOAD_NO_TRIGGER"),
        ("acctH", "RELOAD_CUTOFF_SKIP"),
    ] {
        let rows = j.events_since(stream, None).await.unwrap();
        let decisions: Vec<&str> = rows
            .iter()
            .filter_map(|e| match &e.kind {
                EventKind::SeatDecision { decision, .. } => Some(decision.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            decisions,
            vec![expect],
            "{stream} holds its OWN decision — a second account cannot erase it"
        );
    }
    // 9. The VENUE and RECONCILER namespaces are stream-scoped too: one journal, N
    // account streams. `dedupe_keys` returns the same `(broker, execution_id)` pair on
    // every stream (pinned by `event.rs::a_venue_key_is_the_same_on_every_stream`), so
    // the scope is the journal's to enforce.
    //
    // 9a. Two accounts, ONE (broker, execution_id). Without stream scoping the second row was
    // dropped by `ON CONFLICT DO NOTHING` with no escalation of any kind
    // (`event::terminal_contradiction` returns `None` for every non-terminal), so
    // the failure mode this pins is SILENT loss of a money-truth row — and if the
    // mis-attributed write had landed first, the row lost would have been the
    // correct one.
    let same_exec = |instrument: &str| EventKind::LegFilled {
        intent_id: taji_brokerage::ids::mint("intent"),
        broker: "second".into(),
        order_id: "ord-77".into(),
        instrument_id: instrument.into(),
        side: taji_brokerage::intent::Side::Buy,
        price: rust_decimal::Decimal::new(20, 2),
        quantity: rust_decimal::Decimal::ONE,
        fee: None,
        fee_in_kind: None,
        // Byte-identical across both accounts: this IS the collision.
        execution_id: "exec-collide-1".into(),
        fill_source: FillSource::BrokerWire,
        role: None,
        tranche: None,
    };
    let fi = append_one(j, "acctI", same_exec("NQZ26")).await;
    let fj = append_one(j, "acctJ", same_exec("NQH27")).await;
    assert_ne!(
        fi, fj,
        "two accounts' identical (broker, execution_id) are DISTINCT rows"
    );
    for (stream, expect) in [("acctI", "NQZ26"), ("acctJ", "NQH27")] {
        let held: Vec<String> = j
            .events_since(stream, None)
            .await
            .unwrap()
            .iter()
            .filter_map(|e| match &e.kind {
                EventKind::LegFilled { instrument_id, .. } => Some(instrument_id.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            held,
            vec![expect.to_string()],
            "{stream} keeps its OWN fill — a second account cannot erase it"
        );
    }
    // ... and WITHIN one account the dedupe still bites, which is the property the
    // widening must not have spent (the structural `allow_overfills`
    // fix). Same account, same execution id, second append is a no-op.
    let fi2 = append_one(j, "acctI", same_exec("NQZ26")).await;
    assert_eq!(
        fi, fi2,
        "same account + same execution id STILL dedupes to the first row"
    );
    // 9b. The `PositionAdjusted` collision stream scoping exists for. Its namespace is the
    // CONSTANT literal "reconciler" (`event::dedupe_keys`) —
    // not a per-account broker tag — and `adjustment_id` is
    // "expiry:{underlying}:{date}:{n}" where `n` counts prior adjustments in the
    // account's OWN history (`src/settlement.rs`), so it restarts at 0 per
    // account. Two accounts holding XSP into the same expiry mint the byte-identical
    // key. Without stream scoping the second account's ledger would silently never
    // converge, while the host's halt said "ledger converged (PositionAdjusted)".
    let settle_at = |leg: &str| EventKind::PositionAdjusted {
        source: TerminalSource::Settlement,
        reason: "XSP 2026-07-06 settled".into(),
        adjustment_id: "expiry:XSP:2026-07-06:0".into(),
        body: AdjustmentBody::ComboSettlement {
            underlying: "XSP".into(),
            settlement_date: jiff::civil::date(2026, 7, 6),
            held_release: rust_decimal::Decimal::new(1, 0),
            legs: vec![SettledLeg {
                instrument_id: leg.into(),
                instrument: taji_brokerage::intent::Instrument::of_symbol(leg).unwrap(),
                quantity_delta: rust_decimal::Decimal::new(1, 0),
            }],
        },
    };
    let sk = append_one(j, "acctK", settle_at("XSP260706P09004000")).await;
    let sl = append_one(j, "acctL", settle_at("XSP260706C09006000")).await;
    assert_ne!(
        sk, sl,
        "two accounts' identical reconciler adjustment_id are DISTINCT rows"
    );
    for (stream, expect) in [
        ("acctK", "XSP260706P09004000"),
        ("acctL", "XSP260706C09006000"),
    ] {
        let legs: Vec<String> = j
            .events_since(stream, None)
            .await
            .unwrap()
            .iter()
            .filter_map(|e| match &e.kind {
                EventKind::PositionAdjusted {
                    body: AdjustmentBody::ComboSettlement { legs, .. },
                    ..
                } => Some(legs[0].instrument_id.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            legs,
            vec![expect.to_string()],
            "{stream} converged its OWN ledger — a second account cannot erase the adjustment"
        );
    }
    // Same account, same adjustment_id: still one row (pass re-run idempotency).
    assert_eq!(
        sk,
        append_one(j, "acctK", settle_at("XSP260706P09004000")).await,
        "a re-run pass on ONE account still dedupes structurally"
    );
    // 10. `AccountMarked` — it is the ONE kind here whose
    // contract is that it must NOT dedupe. Two marks at two instants are two genuine
    // facts about two moments; a key of any shape would collapse the equity curve to
    // one point per account, which is the failure a per-instant fact cannot
    // afford. So this asserts the OPPOSITE of every dedupe assertion above: same
    // account, same broker, same instant, DIFFERENT rows.
    let mark = |equity: i64| EventKind::AccountMarked {
        account: "acctM".into(),
        broker: "first".into(),
        equity: rust_decimal::Decimal::new(equity, 2),
    };
    let m1 = append_one(j, "acctM", mark(10_234_567)).await;
    let m2 = append_one(j, "acctM", mark(10_240_112)).await;
    assert_ne!(m1, m2, "two marks are two facts and must both be journaled");
    // And even a BYTE-IDENTICAL repeat is a second row: two passes that happened to
    // read the same number still observed the account twice, and the curve is a
    // record of observations.
    let m3 = append_one(j, "acctM", mark(10_240_112)).await;
    assert_ne!(
        m2, m3,
        "an identical re-observation is still a second observation"
    );
    let acct_m = j.events_since("acctM", None).await.unwrap();
    assert_eq!(acct_m.len(), 3, "three marks, three rows: {acct_m:?}");
    assert_eq!(
        acct_m[0].kind.discriminant(),
        "AccountMarked",
        "reads back with its discriminant"
    );
    let equities: Vec<rust_decimal::Decimal> = acct_m
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::AccountMarked { equity, .. } => Some(*equity),
            _ => None,
        })
        .collect();
    assert_eq!(
        equities,
        vec![
            rust_decimal::Decimal::new(10_234_567, 2),
            rust_decimal::Decimal::new(10_240_112, 2),
            rust_decimal::Decimal::new(10_240_112, 2),
        ],
        "the broker's numbers survive the DB round trip exactly, in commit order"
    );
    // 11. `stream_ids` reports every stream this suite wrote and nothing else — the
    // read a host's surplus-stream guard asks the database, and the ONE read on this trait
    // that is not stream-scoped.
    let streams = j.stream_ids().await.unwrap();
    for expected in [
        "acctA", "acctB", "acctC", "acctI", "acctJ", "acctK", "acctL",
    ] {
        assert!(
            streams.iter().any(|s| s == expected),
            "stream_ids reports {expected}: {streams:?}"
        );
    }
    assert!(
        !streams.iter().any(|s| s == "acctZZ_never_written"),
        "stream_ids invents nothing: {streams:?}"
    );
    let mut sorted = streams.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(streams, sorted, "stream_ids is sorted and deduped");
}

fn terminal(
    iid: uuid::Uuid,
    order_id: &str,
    state: TerminalState,
    source: TerminalSource,
) -> EventKind {
    EventKind::OrderTerminated {
        intent_id: iid,
        order_id: order_id.into(),
        state,
        terminal_source: source,
        broker: "third".into(),
        why: None,
    }
}

/// Terminal dedupe (journal side) and cross-provenance fill dedupe:
/// structural dedupe in the contract suite — run against BOTH
/// backends.
pub async fn assert_terminal_dedupe_contract(j: &dyn Journal) {
    let ts: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
    // Stream MUST match `sample_intent`'s account: the `held` fold keys on the
    // INTENT's account field (projection.rs), not the stream id.
    let stream = "5RH00000";
    let iid = taji_brokerage::ids::mint("intent");
    let intent = sample_intent(iid); // XSP condor, qty 1, all-Open
    let batch = vec![
        NewEvent::new(
            stream,
            ts,
            EventKind::IntentReceived {
                intent: intent.clone(),
            },
        ),
        NewEvent::new(
            stream,
            ts,
            EventKind::OrderAcked {
                native_id: None,
                intent_id: iid,
                broker: "third".into(),
                order_id: "o-t1".into(),
            },
        ),
        NewEvent::new(
            stream,
            ts,
            terminal(
                iid,
                "o-t1",
                TerminalState::Filled,
                TerminalSource::BrokerWire,
            ),
        ),
    ];
    let ids = j.append_money(&batch).await.unwrap();
    let held_once = Projections::from_events(&j.events_since(stream, None).await.unwrap())
        .position_contracts(stream, "XSP");
    assert_eq!(
        held_once,
        rust_decimal::Decimal::ONE,
        "one Filled terminal of the qty-1 condor folds held = 1"
    );

    // 1. Same-state, DIFFERENT provenance (the wire-vs-Phase-C benign race):
    //    dedupes to the SAME row, silently; `held` still folds ONCE
    //    (the double-Filled -> double-held corridor is
    //    structurally closed at the journal).
    let corr = [NewEvent::new(
        stream,
        ts,
        terminal(
            iid,
            "o-t1",
            TerminalState::Filled,
            TerminalSource::ReconcilerCorrection,
        ),
    )];
    let outcomes = j.append_money_reporting(&corr).await.unwrap();
    assert_eq!(
        outcomes[0].id, ids[2],
        "dedupes to the EXISTING terminal row"
    );
    let existing = outcomes[0]
        .existing
        .as_ref()
        .expect("a dedupe hit must report the existing row's kind");
    assert_eq!(
        terminal_contradiction(&corr[0].kind, existing),
        None,
        "same TerminalState, different provenance = the benign absorbed race"
    );
    let after_same = j.events_since(stream, None).await.unwrap();
    assert_eq!(after_same.len(), 3, "no second terminal row");
    assert_eq!(
        Projections::from_events(&after_same).position_contracts(stream, "XSP"),
        rust_decimal::Decimal::ONE,
        "held folds ONCE after the deduped double-Filled"
    );

    // 2. DIFFERENT-state attempt (journaled Filled, attempted Canceled): no
    //    second row; the report carries the existing row; the detector flags
    //    it; projections are byte-identical before vs after the attempt.
    let before_events = j.events_since(stream, None).await.unwrap();
    let before_positions = Projections::from_events(&before_events).positions(stream);
    let attempt = [NewEvent::new(
        stream,
        ts,
        terminal(
            iid,
            "o-t1",
            TerminalState::Canceled,
            TerminalSource::ReconcilerCorrection,
        ),
    )];
    let outcomes = j.append_money_reporting(&attempt).await.unwrap();
    assert_eq!(outcomes[0].id, ids[2]);
    let c = terminal_contradiction(&attempt[0].kind, outcomes[0].existing.as_ref().unwrap())
        .expect("Filled-vs-Canceled must be detected as a protocol contradiction");
    assert_eq!(c.broker, "third");
    let after_events = j.events_since(stream, None).await.unwrap();
    assert_eq!(
        after_events, before_events,
        "the journal is BYTE-identical after the attempt"
    );
    assert_eq!(
        Projections::from_events(&after_events).positions(stream),
        before_positions,
        "projections after the attempt are identical to before it"
    );

    // 3. LOST-intent terminals key per INTENT: two different intents never
    //    collide; the same intent dedupes.
    let lost_a = taji_brokerage::ids::mint("intent");
    let lost_b = taji_brokerage::ids::mint("intent");
    let id_a = append_one(
        j,
        stream,
        terminal(
            lost_a,
            &lost_a.to_string(),
            TerminalState::Unknown,
            TerminalSource::ReconcilerLostIntent,
        ),
    )
    .await;
    let id_b = append_one(
        j,
        stream,
        terminal(
            lost_b,
            &lost_b.to_string(),
            TerminalState::Unknown,
            TerminalSource::ReconcilerLostIntent,
        ),
    )
    .await;
    assert_ne!(id_a, id_b, "two different LOST intents journal two rows");
    let id_a2 = append_one(
        j,
        stream,
        terminal(
            lost_a,
            &lost_a.to_string(),
            TerminalState::Unknown,
            TerminalSource::ReconcilerLostIntent,
        ),
    )
    .await;
    assert_eq!(id_a2, id_a, "the same intent's LOST terminal dedupes");

    // 4. A batch re-append of the dedupe-KEYED rows (IntentReceived +
    //    the terminal): returns the ORIGINAL ids, row count unchanged.
    //    `OrderAcked` deliberately excluded -- it carries no
    //    dedupe key, and the
    //    production shape (a re-run reconcile pass) never re-emits, unseen, an
    //    ack for an already-acked intent (Phase A reads local first).
    let replay = vec![batch[0].clone(), batch[2].clone()];
    let replay_ids = j.append_money(&replay).await.unwrap();
    assert_eq!(replay_ids[0], ids[0], "IntentReceived replays to its row");
    assert_eq!(replay_ids[1], ids[2], "the terminal replays to its row");
    assert_eq!(
        j.events_since(stream, None).await.unwrap().len(),
        5, // intent + ack + terminal + the 2 distinct LOST rows
        "keyed-batch re-append adds ZERO rows (T4)"
    );

    // 5. Cross-provenance FILL dedupe. A wire fill
    //    (BrokerWire) and a fill-patch discovery (ReconcilerDiscovery) of the SAME
    //    execution share the `(venue_broker, execution_id)` key -- ONE
    //    row, silent (fills carry NO mismatch escalation), and
    //    the filled net store folds the execution ONCE.
    let fill = |fs: FillSource| EventKind::LegFilled {
        intent_id: iid,
        broker: "third".into(),
        order_id: "o-t1".into(),
        instrument_id: "XSP260706P09030000".into(),
        side: taji_brokerage::intent::Side::Sell,
        price: rust_decimal::Decimal::new(20, 2),
        quantity: rust_decimal::Decimal::ONE,
        fee: None,
        fee_in_kind: None,
        execution_id: "e-t1".into(),
        fill_source: fs,
        role: None,
        tranche: None,
    };
    let wire_fill_id = append_one(j, stream, fill(FillSource::BrokerWire)).await;
    let discovery = [NewEvent::new(
        stream,
        ts,
        fill(FillSource::ReconcilerDiscovery),
    )];
    let outcomes = j.append_money_reporting(&discovery).await.unwrap();
    assert_eq!(
        outcomes[0].id, wire_fill_id,
        "the D4 discovery dedupes to the wire-fill row"
    );
    assert!(
        matches!(
            outcomes[0].existing,
            Some(EventKind::LegFilled {
                fill_source: FillSource::BrokerWire,
                ..
            })
        ),
        "the report carries the existing wire row"
    );
    assert_eq!(
        terminal_contradiction(&discovery[0].kind, outcomes[0].existing.as_ref().unwrap()),
        None,
        "fills carry no mismatch escalation"
    );
    let evs = j.events_since(stream, None).await.unwrap();
    assert_eq!(evs.len(), 6, "exactly ONE fill row was added");
    assert_eq!(
        Projections::from_events(&evs).expected_qty(
            stream,
            &taji_brokerage::intent::Instrument::of_symbol("XSP260706P09030000").unwrap()
        ),
        rust_decimal::Decimal::new(-1, 0),
        "the filled net store folds the deduped execution ONCE (Sell 1 = -1)"
    );
}

/// Writer side, both journals: a different-state terminal
/// attempt escalates through the writers' shared helper — GLOBAL
/// `ProtocolContradiction` halt latched (fail-closed;
/// the venue stays named in the reason); the journaled terminal stays the
/// FIRST one.
pub async fn assert_contradiction_escalates<J: Journal + 'static>(journal: Arc<J>) {
    let ts: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
    let stream = "acctH";
    let iid = taji_brokerage::ids::mint("intent");
    journal
        .append_money(&[NewEvent::new(
            stream,
            ts,
            terminal(
                iid,
                "o-h1",
                TerminalState::Canceled,
                TerminalSource::BrokerWire,
            ),
        )])
        .await
        .unwrap();

    let dir = std::env::temp_dir().join(format!(
        "stadium_contract_halt_{}",
        taji_brokerage::ids::mint("test")
    ));
    let halt = HaltController::new(journal.clone(), dir.clone(), Clock::Wall);

    // The writer sequence every terminal writer runs (actor/reconcile_pass).
    let attempt = [NewEvent::new(
        stream,
        ts,
        terminal(
            iid,
            "o-h1",
            TerminalState::Filled,
            TerminalSource::ReconcilerCorrection,
        ),
    )];
    let outcomes = journal.append_money_reporting(&attempt).await.unwrap();
    escalate_terminal_contradictions(&halt, &attempt, &outcomes).await;

    assert_eq!(
        halt.blocking(&HaltScope::Global),
        Some((HaltScope::Global, HaltTaxonomy::ProtocolContradiction)),
        "GLOBAL ProtocolContradiction halt latched (fail-closed)"
    );
    let reason = halt.halt_of(&HaltScope::Global).unwrap().reason;
    assert!(
        reason.contains("third order o-h1"),
        "the contradicted venue + order stay named in the reason text: {reason}"
    );
    // The second terminal was never journaled; the FIRST state stands.
    let evs = journal.events_since(stream, None).await.unwrap();
    assert_eq!(evs.len(), 1);
    assert!(matches!(
        &evs[0].kind,
        EventKind::OrderTerminated {
            state: TerminalState::Canceled,
            ..
        }
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Minimal valid `OrderIntent` fixture (mirrors `mem.rs`/`event.rs`'s
/// same-named test helpers). `ref_price_asof` is REQUIRED (no serde
/// default; the staleness gate reads it) — set explicitly.
fn sample_intent(iid: uuid::Uuid) -> taji_brokerage::intent::OrderIntent {
    use taji_brokerage::EquitySession;
    use taji_brokerage::intent::*;
    OrderIntent {
        hedge_ref: None,
        intent_id: iid,
        account: "5RH00000".into(),
        source: OrderSource::Seat("demo".into()),
        ref_price: rust_decimal::Decimal::new(500, 0),
        ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
        kind: OrderKind::Spread {
            legs: vec![Leg {
                instrument: Instrument::Option {
                    root: "XSP".into(),
                    expiry: jiff::civil::date(2026, 7, 6),
                    strike: rust_decimal::Decimal::new(480, 0),
                    right: OptionRight::Put,
                },
                side: Side::Sell,
                ratio: 1,
                effect: Some(PositionIntentEffect::Open),
            }],
            qty: rust_decimal::Decimal::ONE,
            net: NetPrice::Credit(rust_decimal::Decimal::new(95, 2)),
            tif: Tif::Day,
            session: EquitySession::Regular,
            constraints: None,
            chase: None,
            exits: vec![],
        },
    }
}

#[tokio::test]
async fn mem_journal_satisfies_contract() {
    let j = MemJournal::new();
    // Contract row: MemJournal is NON-durable (a guard refuses it under a
    // live broker).
    assert!(!j.durable(), "MemJournal::durable() == false");
    assert_journal_contract(&j).await;
}

#[tokio::test]
async fn mem_journal_satisfies_terminal_dedupe_contract() {
    let j = MemJournal::new();
    assert_terminal_dedupe_contract(&j).await;
}

#[tokio::test]
async fn mem_journal_contradiction_escalates_to_protocol_contradiction_halt() {
    assert_contradiction_escalates(Arc::new(MemJournal::new())).await;
}

// =================================================================================================
// the ownership DECLARATION round-trips through the journal.
// =================================================================================================

async fn assert_declaration_round_trips(j: &dyn Journal) {
    let declared = EventKind::OwnershipDeclared {
        account: "acctDecl".into(),
        positions: vec![
            DeclaredPosition {
                instrument_id: "MNQU26".into(),
                net: rust_decimal::Decimal::new(-3, 0),
                owner: Owner::Seat {
                    source_key: "seat:beta".into(),
                },
            },
            DeclaredPosition {
                instrument_id: "SPY".into(),
                net: rust_decimal::Decimal::new(100, 0),
                owner: Owner::Unknown,
            },
        ],
    };
    append_one(j, "acctDecl", declared.clone()).await;

    let back = j.events_since("acctDecl", None).await.unwrap();
    assert_eq!(back.len(), 1, "one declaration appended, one read back");
    assert_eq!(
        back[0].kind, declared,
        "the row reads back EQUAL -- both Owner arms, the negative net, and the order"
    );
    // The fold records it and nothing else moves: a declaration is a statement about ownership,
    // not a position.
    let p = Projections::from_events(&back);
    assert_eq!(
        p.declared("acctDecl"),
        Some(match &declared {
            EventKind::OwnershipDeclared { positions, .. } => positions.as_slice(),
            _ => unreachable!(),
        })
    );
    assert!(
        p.positions("acctDecl").is_empty(),
        "declaring a position must not create one"
    );
}

#[tokio::test]
async fn mem_journal_round_trips_an_ownership_declaration() {
    let j = MemJournal::new();
    assert_declaration_round_trips(&j).await;
}

// =================================================================================================
// one row of each discrepancy lifecycle kind round-trips, and a re-append dedupes.
// =================================================================================================

async fn assert_discrepancy_lifecycle_round_trips(j: &dyn Journal) {
    use stadium::discrepancy::{
        Action, Discrepancy, DiscrepancyKind, PageSeverity, QuietMark, Resolution, break_id,
    };
    let at: jiff::Timestamp = "2026-07-06T14:40:00Z".parse().unwrap();
    let id = break_id("acctBreak", "VLO", at);
    let d = Discrepancy {
        break_id: id,
        account: "acctBreak".into(),
        instrument: "VLO".into(),
        owner: Some("seat:alpha".into()),
        kind: DiscrepancyKind::QuantityShort,
        expected: rust_decimal::Decimal::new(26, 0),
        actual: rust_decimal::Decimal::ONE,
        structure: vec![uuid::Uuid::from_u128(7)],
    };
    let quiet = QuietMark {
        last_order_event: 6,
        venue_cum: rust_decimal::Decimal::new(25, 0),
        in_flight: rust_decimal::Decimal::ZERO,
    };
    let rows = [
        EventKind::DiscrepancyOpened {
            discrepancy: d.clone(),
            quiet: quiet.clone(),
        },
        EventKind::DiscrepancySighted {
            discrepancy: d.clone(),
            quiet,
            n: 1,
        },
        EventKind::DiscrepancyConfirmed {
            break_id: id,
            account: d.account.clone(),
            instrument: d.instrument.clone(),
            kind: d.kind,
            expected: d.expected,
            actual: d.actual,
            applied: Action::Halt,
            page: PageSeverity::Critical,
        },
        EventKind::DiscrepancyOverdue {
            break_id: id,
            account: d.account.clone(),
            instrument: d.instrument.clone(),
            kind: d.kind,
            expected: d.expected,
            actual: d.actual,
            age_secs: 300,
        },
        EventKind::DiscrepancyResolved {
            break_id: id,
            account: d.account.clone(),
            instrument: d.instrument.clone(),
            resolution: Resolution::Converged,
        },
    ];
    for k in &rows {
        append_one(j, "acctBreak", k.clone()).await;
    }
    for k in &rows {
        append_one(j, "acctBreak", k.clone()).await;
    }
    let back: Vec<EventKind> = j
        .events_since("acctBreak", None)
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.kind)
        .collect();
    assert_eq!(
        back, rows,
        "each kind reads back equal, and a re-append dedupes to it"
    );
}

#[tokio::test]
async fn mem_journal_round_trips_the_discrepancy_lifecycle() {
    assert_discrepancy_lifecycle_round_trips(&MemJournal::new()).await;
}

// =================================================================================================
// a policy declaration round-trips and is keyless: each admission is its own row.
// =================================================================================================

async fn assert_policy_declaration_round_trips(j: &dyn Journal) {
    use stadium::discrepancy::{Action, DiscrepancyPolicy, PageSeverity, Rule};
    let halt = Rule {
        action: Action::Halt,
        page: PageSeverity::Critical,
    };
    let row = EventKind::PolicyDeclared {
        source: "seat:alpha".into(),
        policy: DiscrepancyPolicy {
            sign_flipped: halt,
            position_missing: Rule {
                action: Action::Adopt,
                page: PageSeverity::Info,
            },
            quantity_short: halt,
            quantity_excess: halt,
            order_missing: Rule {
                action: Action::Adopt,
                page: PageSeverity::None,
            },
            unconfirmed_quantity: halt,
        },
    };
    append_one(j, "acctPolicy", row.clone()).await;
    append_one(j, "acctPolicy", row.clone()).await;
    let back: Vec<EventKind> = j
        .events_since("acctPolicy", None)
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.kind)
        .collect();
    assert_eq!(
        back,
        [row.clone(), row],
        "reads back equal, one row per admission"
    );
}

#[tokio::test]
async fn mem_journal_round_trips_a_policy_declaration() {
    assert_policy_declaration_round_trips(&MemJournal::new()).await;
}

// =================================================================================================
// A late native id and a fill correction each journal once.
// =================================================================================================

async fn assert_native_id_and_correction_dedupe(j: &dyn Journal) {
    let iid = taji_brokerage::ids::mint("intent");
    let learned = EventKind::NativeIdLearned {
        intent_id: iid,
        broker: "first".into(),
        order_id: "o-1".into(),
        native_id: "1234".into(),
    };
    let corrected = EventKind::FillCorrected {
        intent_id: iid,
        broker: "first".into(),
        order_id: "o-1".into(),
        execution_id: "0001.01.02".into(),
        replaces: "0001.01.01".into(),
        price: rust_decimal::Decimal::new(995, 1),
        quantity: rust_decimal::Decimal::ONE,
        fee: None,
    };
    for kind in [&learned, &corrected, &learned, &corrected] {
        append_one(j, "acctNative", kind.clone()).await;
    }
    let back: Vec<EventKind> = j
        .events_since("acctNative", None)
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.kind)
        .collect();
    assert_eq!(back, [learned, corrected], "each journals once");
}

#[tokio::test]
async fn mem_journal_dedupes_a_native_id_and_a_correction() {
    assert_native_id_and_correction_dedupe(&MemJournal::new()).await;
}

// =================================================================================================
// global ownership: one seat owns a claim key across every account of a venue.
// =================================================================================================

const ALPHA: &str = "alpha";
const BETA: &str = "beta";

fn equity(
    source: taji_brokerage::intent::OrderSource,
    account: &str,
    symbol: &str,
    side: taji_brokerage::intent::Side,
) -> taji_brokerage::intent::OrderIntent {
    use taji_brokerage::EquitySession;
    use taji_brokerage::intent::*;
    OrderIntent {
        hedge_ref: None,
        intent_id: taji_brokerage::ids::mint("intent"),
        account: account.into(),
        source,
        ref_price: rust_decimal::Decimal::new(500, 0),
        ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
        kind: OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: symbol.into(),
            },
            side,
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

fn seat(id: &str) -> taji_brokerage::intent::OrderSource {
    taji_brokerage::intent::OrderSource::Seat(id.into())
}

fn received(account: &str, intent: taji_brokerage::intent::OrderIntent) -> NewEvent {
    NewEvent::new(
        account,
        "2026-07-06T14:30:00Z".parse().unwrap(),
        EventKind::IntentReceived { intent },
    )
}

fn equity_fill(
    iid: uuid::Uuid,
    symbol: &str,
    side: taji_brokerage::intent::Side,
    exec: &str,
) -> EventKind {
    EventKind::LegFilled {
        intent_id: iid,
        broker: "sim".into(),
        order_id: format!("o-{iid}"),
        instrument_id: symbol.into(),
        side,
        price: rust_decimal::Decimal::new(500, 0),
        quantity: rust_decimal::Decimal::ONE,
        fee: None,
        fee_in_kind: None,
        execution_id: exec.into(),
        fill_source: FillSource::BrokerWire,
        role: None,
        tranche: None,
    }
}

fn filled_terminal(iid: uuid::Uuid) -> EventKind {
    EventKind::OrderTerminated {
        intent_id: iid,
        order_id: format!("o-{iid}"),
        state: TerminalState::Filled,
        terminal_source: TerminalSource::BrokerWire,
        broker: "sim".into(),
        why: None,
    }
}

/// (a): alpha buys 1 MNQ in account A and fills. Returns the committed intent row.
async fn alpha_holds_mnq_in_a(j: &dyn Journal) -> NewEvent {
    use taji_brokerage::intent::Side;
    let buy = equity(seat(ALPHA), "A", "MNQ", Side::Buy);
    let row = received("A", buy.clone());
    let out = j.append_money_reporting(std::slice::from_ref(&row)).await;
    assert!(
        matches!(out.as_deref(), Ok([o]) if o.existing.is_none()),
        "(a) {out:?}"
    );
    append_one(
        j,
        "A",
        equity_fill(buy.intent_id, "MNQ", Side::Buy, "a-buy"),
    )
    .await;
    row
}

pub async fn assert_global_claim_contract(j: &dyn Journal) {
    use stadium::error::JournalError;
    use taji_brokerage::intent::{OrderSource, Side};

    let a_row = alpha_holds_mnq_in_a(j).await;
    let EventKind::IntentReceived { intent: a_buy } = &a_row.kind else {
        unreachable!()
    };

    // (b) beta in B: alpha holds MNQ in A.
    let out = j
        .append_money_reporting(&[received("B", equity(seat(BETA), "B", "MNQ", Side::Buy))])
        .await;
    assert!(
        matches!(&out, Err(JournalError::OwnershipConflict { claim_key, owner })
            if claim_key == "MNQ" && owner.as_deref() == Some("seat:alpha")),
        "(b) {out:?}"
    );
    assert!(
        j.events_since("B", None).await.unwrap().is_empty(),
        "(b) nothing appended"
    );

    // (c) replay of (a)'s row dedupes and claims nothing.
    let out = j
        .append_money_reporting(std::slice::from_ref(&a_row))
        .await
        .unwrap();
    assert!(out[0].existing.is_some(), "(c) {out:?}");

    // (d) alpha sells out and both intents terminate: A's fold releases MNQ.
    let sell = equity(seat(ALPHA), "A", "MNQ", Side::Sell);
    j.append_money_reporting(&[received("A", sell.clone())])
        .await
        .unwrap();
    append_one(
        j,
        "A",
        equity_fill(sell.intent_id, "MNQ", Side::Sell, "a-sell"),
    )
    .await;
    append_one(j, "A", filled_terminal(a_buy.intent_id)).await;
    append_one(j, "A", filled_terminal(sell.intent_id)).await;
    let fold = Projections::from_events(&j.events_since("A", None).await.unwrap());
    assert_eq!(fold.owner_of("A", "MNQ"), None, "(d)");

    // (e) beta takes the flat, intent-free key over.
    let out = j
        .append_money_reporting(&[received("B", equity(seat(BETA), "B", "MNQ", Side::Buy))])
        .await;
    assert!(
        matches!(&out, Ok(o) if o[0].existing.is_none()),
        "(e) {out:?}"
    );

    // (f) alpha in A: beta's intent in B is live.
    let out = j
        .append_money_reporting(&[received("A", equity(seat(ALPHA), "A", "MNQ", Side::Buy))])
        .await;
    assert!(
        matches!(&out, Err(JournalError::OwnershipConflict { claim_key, owner })
            if claim_key == "MNQ" && owner.as_deref() == Some("seat:beta")),
        "(f) {out:?}"
    );

    // (g) a race on a fresh key: exactly one claimer wins.
    let da = [received("A", equity(seat(ALPHA), "A", "NQ", Side::Buy))];
    let vb = [received("B", equity(seat(BETA), "B", "NQ", Side::Buy))];
    let (x, y) = tokio::join!(j.append_money_reporting(&da), j.append_money_reporting(&vb));
    let conflict = |r: &Result<Vec<_>, JournalError>| matches!(r, Err(JournalError::OwnershipConflict { claim_key, .. }) if claim_key == "NQ");
    assert!(
        (x.is_ok() && conflict(&y)) || (conflict(&x) && y.is_ok()),
        "(g) {x:?} / {y:?}"
    );

    // (h) a human intent claims nothing.
    let out = j
        .append_money_reporting(&[received(
            "A",
            equity(OrderSource::Human, "A", "MNQ", Side::Buy),
        )])
        .await;
    assert!(out.is_ok(), "(h) {out:?}");
}

/// Test 4: after `claims` is rewritten outside the claiming transaction to name beta, alpha's
/// next intent in A (whose fold names alpha) is a contradiction.
async fn assert_claim_contradiction(j: &dyn Journal) {
    use stadium::error::JournalError;
    let out = j
        .append_money_reporting(&[received(
            "A",
            equity(seat(ALPHA), "A", "MNQ", taji_brokerage::intent::Side::Buy),
        )])
        .await;
    assert!(
        matches!(&out, Err(JournalError::OwnershipContradiction { claim_key, row_owner, fold_owner })
            if claim_key == "MNQ" && row_owner == "seat:beta" && fold_owner == "seat:alpha"),
        "{out:?}"
    );
}

#[tokio::test]
async fn mem_journal_satisfies_global_claim_contract() {
    assert_global_claim_contract(&MemJournal::new()).await;
}

/// Manual trading is never claim-checked: a seat holding a key refuses no
/// hand order, on its own account or another.
#[tokio::test]
async fn a_human_intent_is_never_refused_by_a_claim() {
    use taji_brokerage::intent::{OrderSource, Side};
    let j = MemJournal::new();
    let buy = equity(seat(BETA), "B", "SPY", Side::Buy);
    j.append_money_reporting(&[received("B", buy.clone())])
        .await
        .unwrap();
    append_one(
        &j,
        "B",
        equity_fill(buy.intent_id, "SPY", Side::Buy, "b-buy"),
    )
    .await;

    for account in ["A", "B"] {
        let intent = equity(OrderSource::Human, account, "SPY", Side::Buy);
        let out = j.append_money_reporting(&[received(account, intent)]).await;
        assert!(
            matches!(&out, Ok(o) if o[0].existing.is_none()),
            "{account}: {out:?}"
        );
    }
}

#[tokio::test]
async fn mem_journal_halts_a_claim_row_the_fold_contradicts() {
    let j = MemJournal::new();
    alpha_holds_mnq_in_a(&j).await;
    j.set_claim_owner("MNQ", "seat:beta");
    assert_claim_contradiction(&j).await;
}
