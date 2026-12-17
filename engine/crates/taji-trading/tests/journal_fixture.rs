//! The journal's shape as 0.1.0 wrote it: `fixtures/journal-0.1.0.jsonl` holds a
//! row of every `EventKind`, and a later build must replay it unchanged. This
//! file is never regenerated: a journal an operator retains is never rewritten,
//! so a change that breaks it is a change to the journal's shape, to be made as
//! a new variant (see `stadium::event::EventKind`).

use std::collections::BTreeSet;
use std::time::Duration;

use stadium::event::EventKind;
use taji_trading::{AccountConfig, Arm, TradingConfig, TradingRoot};

const ACCOUNT: &str = "alpaca_paper_0000";
const FIXTURE: &str = include_str!("fixtures/journal-0.1.0.jsonl");

/// Every `EventKind` 0.1.0 has, by `EventKind::discriminant`. A variant added later
/// is not in this list: it belongs to a later fixture.
const KINDS: [&str; 22] = [
    "IntentReceived",
    "OrderAcked",
    "NativeIdLearned",
    "OrderAdopted",
    "FillCorrected",
    "LegFilled",
    "OrderTerminated",
    "IntentRejected",
    "DiscrepancyOpened",
    "DiscrepancySighted",
    "DiscrepancyConfirmed",
    "DiscrepancyOverdue",
    "DiscrepancyResolved",
    "PolicyDeclared",
    "Halted",
    "PositionAdjusted",
    "OwnershipDeclared",
    "CancelRequested",
    "ReplaceRequested",
    "OrderReplaced",
    "SeatDecision",
    "AccountMarked",
];

#[test]
fn the_fixture_holds_every_kind_and_each_row_reserializes_as_written() {
    let mut seen = BTreeSet::new();
    for (n, line) in FIXTURE.lines().enumerate() {
        let row: serde_json::Value = serde_json::from_str(line).expect("a row");
        let kind: EventKind = serde_json::from_value(row["kind"].clone())
            .unwrap_or_else(|e| panic!("line {}: {e}", n + 1));
        assert_eq!(
            serde_json::to_value(&kind).expect("serializes"),
            row["kind"],
            "line {}",
            n + 1
        );
        seen.insert(kind.discriminant());
    }
    assert_eq!(seen, BTreeSet::from(KINDS));
}

/// The path a retained journal replays through: the root's boot opens
/// `<state_dir>/journal/<account>.jsonl` with `NotifyingJournal::on_disk`, which
/// refuses an account whose file has one line it cannot decode.
#[tokio::test]
async fn a_root_boots_over_the_0_1_0_journal_and_replays_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal").join(format!("{ACCOUNT}.jsonl"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, FIXTURE).unwrap();

    let root = TradingRoot::boot(&TradingConfig {
        carry: None,
        state_dir: dir.path().to_path_buf(),
        vault: None,
        egress: taji_brokerage::egress::Egress::new(),
        accounts: vec![AccountConfig {
            account: ACCOUNT.to_string(),
            arm: Arm::Sim,
            hash: String::new(),
            tail: String::new(),
        }],
        reconcile_cadence: Duration::from_secs(3600),
        seat_gates: Vec::new(),
        signed_holds: Vec::new(),
    })
    .await
    .expect("the root boots");

    assert!(root.unbound().is_empty(), "{:?}", root.unbound());
    assert!(root.handle(ACCOUNT).is_some());
    let fills = root
        .read_model()
        .fill_path(ACCOUNT)
        .expect("a folded fill path");
    assert_eq!(
        (
            fills.intents,
            fills.rejected_pre_wire,
            fills.acked,
            fills.legs_filled
        ),
        (2, 1, 2, 1)
    );
    assert_eq!(fills.terminals_by_state["PartiallyFilled"], 1);
}
