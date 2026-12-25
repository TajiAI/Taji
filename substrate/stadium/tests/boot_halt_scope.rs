//! A per-account boot finding halts THAT account's seat, and only it.
//!
//! # Why this file exists
//!
//! Boot reconcile halted `Global` on three outcomes, and the reason recorded in the code was not
//! that `Global` was right — it was that "the account->source mapping is not yet constructed here,
//! and stopping everything before the first intent is cheap". Cheap is a property of a deployment,
//! not of the finding: while each venue process held exactly one seat, `Global` and
//! `Source(seat:X)` were the same act. Under one venue carrying N seats they are different
//! acts, and the difference is the whole of the rule that a halt stops exactly what is unsafe, and
//! no more.
//!
//! So this drives the REAL `fold_and_reconcile` over TWO accounts, with the finding on one of them,
//! and asserts both halves: the halt lands on that account's seat, and the other seat is
//! still admissible. A test that only checked the first half would pass on a `Global` halt.
//!
//! # The finding is produced, not simulated
//!
//! A `PositionMissing` break is what boot reconcile opens when the journal fold holds a position the
//! venue does not, reached here by seeding a filled leg and passing an EMPTY
//! `venue_reseed`, exactly as a host's reseed does. One boot opens it and halts
//! nothing; a second boot over the same journal and an unchanged venue confirms it and halts. No
//! hand-latched halt: the halt under test is the one the production path raises.

use std::collections::BTreeMap;
use std::sync::Arc;

use rust_decimal::Decimal;
use stadium::boot::{AccountBindings, AccountSources, fold_and_reconcile};
use stadium::clock::{Clock, VirtualClock};
use stadium::event::{EventKind, NewEvent, TerminalSource, TerminalState};
use stadium::halt::{HaltController, HaltScope, HaltTaxonomy};
use stadium::journal::Journal;
use stadium::journal::mem::MemJournal;
use stadium::sim::SimBroker;
use taji_brokerage::EquitySession;
use taji_brokerage::FillSource;
use taji_brokerage::intent::{Exec, Instrument, OrderIntent, OrderKind, OrderSource, Side, Tif};
use taji_brokerage::traits::ExecutionOps;

const ACCOUNT_A: &str = "ACCT-ALPHA";
const ACCOUNT_B: &str = "ACCT-BETA";
const SOURCE_A: &str = "seat:alpha";
const SOURCE_B: &str = "seat:beta";

fn halt_dir() -> std::path::PathBuf {
    tempfile::tempdir().unwrap().keep()
}

/// One boot over `journal`; returns `account`'s label.
async fn boot(
    accounts: &AccountBindings,
    sources: &AccountSources,
    journal: &Arc<MemJournal>,
    brokers: &BTreeMap<String, Arc<dyn ExecutionOps>>,
    halt: &Arc<HaltController<MemJournal>>,
    boot_halt_reason: &mut Option<String>,
    account: &str,
) -> &'static str {
    let prepared = fold_and_reconcile(
        accounts,
        sources,
        journal,
        brokers,
        &BTreeMap::new(),
        &BTreeMap::new(),
        "tok",
        &Clock::Wall,
        halt,
        boot_halt_reason,
    )
    .await
    .expect("a halting boot is Ok — halt is a state, not a boot failure");
    prepared
        .outcomes
        .iter()
        .find(|(a, _)| a == account)
        .map(|(_, o)| *o)
        .expect("the account was reconciled")
}

fn bindings() -> AccountBindings {
    BTreeMap::from([
        (ACCOUNT_A.to_string(), "sim".to_string()),
        (ACCOUNT_B.to_string(), "sim".to_string()),
    ])
}

/// The attribution a venue derives from its registry's ENABLED entries: two accounts, two
/// seats, one apiece. The type is a RELATION now, so this is its one-source-per-account
/// case rather than its only shape; `co_tenant_sources` below is the other.
fn sources() -> AccountSources {
    AccountSources::from_pairs([
        (ACCOUNT_A.to_string(), SOURCE_A.to_string()),
        (ACCOUNT_B.to_string(), SOURCE_B.to_string()),
    ])
}

/// A fully terminal equity fill of `symbol` by `source` on `account`: the ledger now holds 1
/// share the venue does not, and the fold CLAIMS that symbol for `source`, which is what
/// makes the leg attributable to an owner.
async fn seed_held_share(
    journal: &Arc<MemJournal>,
    account: &str,
    source: &str,
    symbol: &str,
    at: jiff::Timestamp,
) {
    let iid = taji_brokerage::ids::mint("intent");
    let order_id = format!("sim-ord-1-{account}-{symbol}");
    journal
        .append_money(&[
            NewEvent::new(
                account,
                at,
                EventKind::IntentReceived {
                    intent: OrderIntent {
                        hedge_ref: None,
                        intent_id: iid,
                        account: account.to_string(),
                        source: OrderSource::Seat(source.to_string()),
                        ref_price: Decimal::new(50000, 2),
                        ref_price_asof: at,
                        kind: OrderKind::Order {
                            instrument: Instrument::Equity {
                                symbol: symbol.to_string(),
                            },
                            side: Side::Buy,
                            qty: Decimal::ONE,
                            entry: Some(Exec::Market),
                            exits: vec![],
                            tif: Tif::Day,
                            session: EquitySession::Regular,
                            notional: None,
                            effect: None,
                            constraints: None,
                            chase: None,
                        },
                    },
                },
            ),
            NewEvent::new(
                account,
                at,
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "sim".into(),
                    order_id: order_id.clone(),
                },
            ),
            NewEvent::new(
                account,
                at,
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "sim".into(),
                    order_id: order_id.clone(),
                    instrument_id: symbol.to_string(),
                    side: Side::Buy,
                    price: Decimal::new(500, 0),
                    quantity: Decimal::ONE,
                    fee: None,
                    fee_in_kind: None,
                    execution_id: format!("e-{symbol}-{account}"),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
            NewEvent::new(
                account,
                at,
                EventKind::OrderTerminated {
                    intent_id: iid,
                    order_id,
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "sim".into(),
                    why: None,
                },
            ),
        ])
        .await
        .expect("seed a held share");
}

/// The core property: a boot `HumanFlatten` found on account A latches `Source(seat:A)`,
/// and seat B — whose book this pass says nothing about — is still admissible.
///
/// The account is QUIET (one sim holding nothing, an unchanging journal), so the break the first
/// boot opens is identical at the second and confirms there. `a_boot_gap_that_moves_between_two_
/// boots_does_not_halt` is the other side of that.
#[tokio::test]
async fn a_boot_human_flatten_on_one_account_halts_that_seat_and_leaves_the_other_admissible() {
    let dir = halt_dir();
    let journal = Arc::new(MemJournal::new());
    seed_held_share(
        &journal,
        ACCOUNT_A,
        "alpha",
        "QQQ",
        "2026-08-17T13:30:00Z".parse().unwrap(),
    )
    .await;

    // ONE sim across both accounts, holding NOTHING. Account A's ledger says it holds a share;
    // the venue disagrees, which is the finding. No `venue_reseed`, deliberately — the reseed is
    // what makes a legitimate restart-while-holding quiet, and here we want the finding.
    let sim = Arc::new(SimBroker::new());
    let brokers: BTreeMap<String, Arc<dyn ExecutionOps>> =
        BTreeMap::from([("sim".to_string(), sim as Arc<dyn ExecutionOps>)]);
    let halt = Arc::new(HaltController::new(
        journal.clone(),
        dir.clone(),
        Clock::Wall,
    ));

    let mut boot_halt_reason = None;
    let (accounts, srcs) = (bindings(), sources());
    let first = boot(
        &accounts,
        &srcs,
        &journal,
        &brokers,
        &halt,
        &mut boot_halt_reason,
        ACCOUNT_A,
    )
    .await;
    assert_eq!(first, "Pending", "a fresh gap opens a break");
    assert!(
        boot_halt_reason.is_none()
            && halt
                .halt_of(&HaltScope::Source(SOURCE_A.to_string()))
                .is_none(),
        "and does not halt"
    );
    let second = boot(
        &accounts,
        &srcs,
        &journal,
        &brokers,
        &halt,
        &mut boot_halt_reason,
        ACCOUNT_A,
    )
    .await;
    assert_eq!(
        second, "Confirmed",
        "the fixture must actually produce the finding, or this test proves nothing"
    );
    assert!(
        !journal
            .events_since(ACCOUNT_A, None)
            .await
            .unwrap()
            .iter()
            .any(|e| matches!(e.kind, EventKind::PositionAdjusted { .. })),
        "a confirmed break writes nothing to the ledger"
    );

    // `halt_of`, never `is_halted`: `is_halted(Source(..))` is ALSO true under a Global latch, so
    // it cannot tell a source-scoped halt from a global one.
    let latched = halt
        .halt_of(&HaltScope::Source(SOURCE_A.to_string()))
        .expect("account A's finding must latch account A's seat");
    assert_eq!(latched.taxonomy, HaltTaxonomy::HumanFlatten);
    assert_eq!(latched.scope, HaltScope::Source(SOURCE_A.to_string()));

    assert!(
        halt.halt_of(&HaltScope::Global).is_none(),
        "the finding is one account's book; it must not stop the venue"
    );
    assert_eq!(
        halt.blocking(&HaltScope::Source(SOURCE_B.to_string())),
        None,
        "seat B must remain ADMISSIBLE — this is the half of I2 a Global halt fails"
    );
    assert!(
        halt.blocking(&HaltScope::Source(SOURCE_A.to_string()))
            .is_some(),
        "and seat A must be blocked at admission, which is what makes the halt an act"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Counts every `DiscrepancyConfirmed` handed to an append, dedupe hits included: a file-backed
/// journal writes its line before the in-memory dedupe runs, so an attempt is a row on disk.
struct CountingJournal {
    inner: MemJournal,
    confirmed: std::sync::atomic::AtomicUsize,
}

impl Journal for CountingJournal {
    fn durable(&self) -> bool {
        self.inner.durable()
    }
    fn append_money_reporting<'a>(
        &'a self,
        events: &'a [NewEvent],
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<
                        Vec<stadium::journal::AppendOutcome>,
                        stadium::error::JournalError,
                    >,
                > + Send
                + 'a,
        >,
    > {
        let n = events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::DiscrepancyConfirmed { .. }))
            .count();
        self.confirmed
            .fetch_add(n, std::sync::atomic::Ordering::SeqCst);
        self.inner.append_money_reporting(events)
    }
    fn events_since<'a>(
        &'a self,
        stream_id: &'a str,
        after: Option<stadium::event::EventId>,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<Vec<stadium::event::Event>, stadium::error::JournalError>,
                > + Send
                + 'a,
        >,
    > {
        self.inner.events_since(stream_id, after)
    }
    fn intent_stream<'a>(
        &'a self,
        intent_id: uuid::Uuid,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<Option<String>, stadium::error::JournalError>>
                + Send
                + 'a,
        >,
    > {
        self.inner.intent_stream(intent_id)
    }
    fn events_in_range<'a>(
        &'a self,
        stream_id: &'a str,
        start: jiff::Timestamp,
        end: jiff::Timestamp,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<Vec<stadium::event::Event>, stadium::error::JournalError>,
                > + Send
                + 'a,
        >,
    > {
        self.inner.events_in_range(stream_id, start, end)
    }
    fn stream_ids<'a>(
        &'a self,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<Vec<String>, stadium::error::JournalError>>
                + Send
                + 'a,
        >,
    > {
        self.inner.stream_ids()
    }
}

/// A relaunch over a journal already holding a confirmed Halt, and a venue that still shows the
/// gap: the boot latches the halt off the open break and writes no second confirmation.
#[tokio::test]
async fn a_relaunch_over_a_confirmed_halt_halts_without_confirming_again() {
    let dir = halt_dir();
    let inner = Arc::new(MemJournal::new());
    seed_held_share(
        &inner,
        ACCOUNT_A,
        "alpha",
        "QQQ",
        "2026-08-17T13:30:00Z".parse().unwrap(),
    )
    .await;
    let journal = Arc::new(CountingJournal {
        inner: Arc::try_unwrap(inner).unwrap_or_else(|_| unreachable!()),
        confirmed: 0.into(),
    });
    let sim = Arc::new(SimBroker::new());
    let brokers: BTreeMap<String, Arc<dyn ExecutionOps>> =
        BTreeMap::from([("sim".to_string(), sim as Arc<dyn ExecutionOps>)]);
    let (accounts, srcs) = (bindings(), sources());
    let mut labels = Vec::new();
    let mut last_halt = None;
    let clock = Arc::new(VirtualClock::new(Clock::Wall.now()));
    for n in 0..3 {
        clock.advance(1);
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            dir.join(n.to_string()),
            Clock::Wall,
        ));
        let prepared = fold_and_reconcile(
            &accounts,
            &srcs,
            &journal,
            &brokers,
            &BTreeMap::new(),
            &BTreeMap::new(),
            "tok",
            &Clock::Virtual(clock.clone()),
            &halt,
            &mut None,
        )
        .await
        .expect("a halting boot is Ok");
        labels.push(
            prepared
                .outcomes
                .iter()
                .find(|(a, _)| a == ACCOUNT_A)
                .map(|(_, o)| *o)
                .unwrap(),
        );
        last_halt = halt.halt_of(&HaltScope::Source(SOURCE_A.to_string()));
    }
    assert_eq!(labels, ["Pending", "Confirmed", "Confirmed"]);
    assert_eq!(
        last_halt.map(|h| h.taxonomy),
        Some(HaltTaxonomy::HumanFlatten),
        "the third boot's fresh latch halts off the open confirmed break"
    );
    assert_eq!(
        journal.confirmed.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "the break is confirmed once, not once per boot"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The same finding on a book whose owner declared `Adopt`: the confirming boot offsets the
/// ledger and halts nothing, and the account reads `Adopted`.
#[tokio::test]
async fn a_boot_confirmation_the_owner_adopts_halts_nothing() {
    use stadium::discrepancy::{Action, DiscrepancyPolicy, PageSeverity, Rule};
    let dir = halt_dir();
    let journal = Arc::new(MemJournal::new());
    let at: jiff::Timestamp = "2026-08-17T13:30:00Z".parse().unwrap();
    seed_held_share(&journal, ACCOUNT_A, "alpha", "QQQ", at).await;
    let adopt = Rule {
        action: Action::Adopt,
        page: PageSeverity::Info,
    };
    journal
        .append_money(&[NewEvent::new(
            ACCOUNT_A,
            at,
            EventKind::PolicyDeclared {
                source: SOURCE_A.into(),
                policy: DiscrepancyPolicy {
                    sign_flipped: adopt,
                    position_missing: adopt,
                    quantity_short: adopt,
                    quantity_excess: adopt,
                    order_missing: adopt,
                    unconfirmed_quantity: adopt,
                },
            },
        )])
        .await
        .unwrap();
    let sim = Arc::new(SimBroker::new());
    let brokers: BTreeMap<String, Arc<dyn ExecutionOps>> =
        BTreeMap::from([("sim".to_string(), sim as Arc<dyn ExecutionOps>)]);
    let halt = Arc::new(HaltController::new(
        journal.clone(),
        dir.clone(),
        Clock::Wall,
    ));
    let mut boot_halt_reason = None;
    let (accounts, srcs) = (bindings(), sources());
    let mut labels = Vec::new();
    for _ in 0..2 {
        labels.push(
            boot(
                &accounts,
                &srcs,
                &journal,
                &brokers,
                &halt,
                &mut boot_halt_reason,
                ACCOUNT_A,
            )
            .await,
        );
    }
    assert_eq!(labels, ["Pending", "Adopted"]);
    assert!(
        journal
            .events_since(ACCOUNT_A, None)
            .await
            .unwrap()
            .iter()
            .any(|e| matches!(e.kind, EventKind::PositionAdjusted { .. })),
        "the adopt offsets the ledger"
    );
    assert!(boot_halt_reason.is_none(), "{boot_halt_reason:?}");
    assert!(
        halt.halt_of(&HaltScope::Source(SOURCE_A.to_string()))
            .is_none()
            && halt.halt_of(&HaltScope::Global).is_none(),
        "an adopted confirmation halts nothing"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The refusal, driven through the real entry point rather than the type's own unit test: an
/// account nothing attributes stops the boot BEFORE any side effect, instead of quietly halting
/// `Global` the first time it has a finding.
#[tokio::test]
async fn an_account_with_no_declared_source_refuses_the_boot() {
    let dir = halt_dir();
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let brokers: BTreeMap<String, Arc<dyn ExecutionOps>> =
        BTreeMap::from([("sim".to_string(), sim as Arc<dyn ExecutionOps>)]);
    let halt = Arc::new(HaltController::new(
        journal.clone(),
        dir.clone(),
        Clock::Wall,
    ));

    // Attributes A only. B is brought up and named by nobody.
    let partial = AccountSources::from_pairs([(ACCOUNT_A.to_string(), SOURCE_A.to_string())]);
    let mut boot_halt_reason = None;
    let err = fold_and_reconcile(
        &bindings(),
        &partial,
        &journal,
        &brokers,
        &BTreeMap::new(),
        &BTreeMap::new(),
        "tok",
        &Clock::Wall,
        &halt,
        &mut boot_halt_reason,
    )
    .await
    .expect_err("an unattributed account must refuse the boot");
    let msg = err.to_string();
    assert!(
        msg.contains(ACCOUNT_B),
        "the refusal must name the account: {msg}"
    );

    assert!(
        halt.halt_of(&HaltScope::Global).is_none()
            && halt
                .halt_of(&HaltScope::Source(SOURCE_A.to_string()))
                .is_none(),
        "the refusal comes before any side effect: nothing is halted, nothing is reconciled"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

// =================================================================================================
// owner attribution on a CO-TENANTED account.
//
// `sources()` above is the one-source-per-account case, where every finding on an account belongs
// to the single seat that holds it and `scopes_for` cannot be wrong. These exercise the case
// that made attribution necessary: ONE account, TWO sources. The wrong answer is wrong in both
// directions — halting both on a finding that names one book stops a seat nothing is wrong
// with, and halting one guessed source on a finding nobody owns leaves the other trading through
// an anomaly — so both directions are asserted.
// =================================================================================================

/// Both seats on ACCOUNT_A.
fn co_tenant_sources() -> AccountSources {
    AccountSources::from_pairs([
        (ACCOUNT_A.to_string(), SOURCE_A.to_string()),
        (ACCOUNT_A.to_string(), SOURCE_B.to_string()),
    ])
}

async fn fold_of(journal: &Arc<MemJournal>, account: &str) -> stadium::projection::Projections {
    let events = journal
        .events_since(account, None)
        .await
        .expect("read the stream");
    stadium::projection::Projections::from_events(&events)
}

/// Test 1: a finding naming a leg SOURCE_A owns attributes to `[Source(A)]` — not to both.
#[tokio::test]
async fn a_finding_on_a_leg_one_co_tenant_owns_halts_only_that_co_tenant() {
    let journal = Arc::new(MemJournal::new());
    let at: jiff::Timestamp = "2026-08-17T13:30:00Z".parse().unwrap();
    seed_held_share(&journal, ACCOUNT_A, "alpha", "QQQ", at).await;
    seed_held_share(&journal, ACCOUNT_A, "beta", "SPY", at).await;
    let proj = fold_of(&journal, ACCOUNT_A).await;

    assert_eq!(
        co_tenant_sources()
            .scopes_for(ACCOUNT_A, &["QQQ"], &proj)
            .expect("an attributed account answers"),
        vec![HaltScope::Source(SOURCE_A.to_string())],
        "the flatten names alpha's book; beta's must keep trading"
    );
}

/// Test 2: a finding naming NO leg cannot be attributed at all, so it latches EVERY source.
///
/// The fail-closed direction. A `Reserved` pass with an empty `per_leg` says the whole book is
/// distrusted without saying which leg did it, and narrowing that to one guessed source would
/// leave the other tenant trading through it.
#[tokio::test]
async fn a_finding_that_names_no_leg_halts_every_source_on_the_account() {
    let journal = Arc::new(MemJournal::new());
    let at: jiff::Timestamp = "2026-08-17T13:30:00Z".parse().unwrap();
    seed_held_share(&journal, ACCOUNT_A, "alpha", "QQQ", at).await;
    let proj = fold_of(&journal, ACCOUNT_A).await;

    assert_eq!(
        co_tenant_sources()
            .scopes_for(ACCOUNT_A, &[], &proj)
            .expect("an attributed account answers"),
        vec![
            HaltScope::Source(SOURCE_A.to_string()),
            HaltScope::Source(SOURCE_B.to_string()),
        ]
    );
}

/// Test 3: a leg with NO owner makes the whole finding unattributable — every source again.
///
/// This is the human-opened-position shape: the venue holds a leg nothing in stadium ever
/// claimed. Attributing it to whichever co-tenant happens to be first in the set would be a
/// guess, and the guess is on the money path.
#[tokio::test]
async fn a_finding_on_a_leg_nobody_owns_halts_every_source_on_the_account() {
    let journal = Arc::new(MemJournal::new());
    let at: jiff::Timestamp = "2026-08-17T13:30:00Z".parse().unwrap();
    seed_held_share(&journal, ACCOUNT_A, "alpha", "QQQ", at).await;
    let proj = fold_of(&journal, ACCOUNT_A).await;

    // "IWM" is in no fill on file, so it resolves to no folded key and therefore to no owner.
    assert_eq!(
        co_tenant_sources()
            .scopes_for(ACCOUNT_A, &["IWM"], &proj)
            .expect("an attributed account answers"),
        vec![
            HaltScope::Source(SOURCE_A.to_string()),
            HaltScope::Source(SOURCE_B.to_string()),
        ]
    );
}

/// The same property, driven through the REAL boot path rather than the type's own method: on one
/// co-tenanted account, a boot `HumanFlatten` of alpha's leg halts alpha and leaves beta
/// admissible.
///
/// This is the half a unit test cannot prove — that the boot halt sites actually consult
/// `scopes_for` with the PRE-pass fold.
#[tokio::test]
async fn a_boot_flatten_of_one_co_tenants_leg_leaves_the_other_co_tenant_admissible() {
    let dir = halt_dir();
    let journal = Arc::new(MemJournal::new());
    let at: jiff::Timestamp = "2026-08-17T13:30:00Z".parse().unwrap();
    seed_held_share(&journal, ACCOUNT_A, "alpha", "QQQ", at).await;

    let sim = Arc::new(SimBroker::new());
    let brokers: BTreeMap<String, Arc<dyn ExecutionOps>> =
        BTreeMap::from([("sim".to_string(), sim as Arc<dyn ExecutionOps>)]);
    let halt = Arc::new(HaltController::new(
        journal.clone(),
        dir.clone(),
        Clock::Wall,
    ));
    let one_account: AccountBindings = BTreeMap::from([(ACCOUNT_A.to_string(), "sim".to_string())]);

    let mut boot_halt_reason = None;
    let srcs = co_tenant_sources();
    let first = boot(
        &one_account,
        &srcs,
        &journal,
        &brokers,
        &halt,
        &mut boot_halt_reason,
        ACCOUNT_A,
    )
    .await;
    assert_eq!(first, "Pending");
    let second = boot(
        &one_account,
        &srcs,
        &journal,
        &brokers,
        &halt,
        &mut boot_halt_reason,
        ACCOUNT_A,
    )
    .await;
    assert_eq!(
        second, "Confirmed",
        "the fixture must actually produce the finding, or this test proves nothing"
    );
    let latched = halt
        .halt_of(&HaltScope::Source(SOURCE_A.to_string()))
        .expect("the owner of the flattened leg must be halted");
    assert_eq!(latched.taxonomy, HaltTaxonomy::HumanFlatten);
    assert!(
        halt.halt_of(&HaltScope::Source(SOURCE_B.to_string()))
            .is_none(),
        "the co-tenant on the SAME account owns nothing this finding names"
    );
    assert!(
        halt.halt_of(&HaltScope::Global).is_none(),
        "and it is still not a venue-wide event"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// An order filled past its size halts its owner at the boot that reads it, not its co-tenant,
/// and a later pass that still sets it aside keeps that halt.
#[tokio::test]
async fn a_boot_that_sets_an_order_aside_halts_its_owner_alone_and_a_later_pass_keeps_it() {
    let dir = halt_dir();
    let journal = Arc::new(MemJournal::new());
    let at: jiff::Timestamp = "2026-08-17T13:30:00Z".parse().unwrap();
    seed_held_share(&journal, ACCOUNT_A, "alpha", "QQQ", at).await;
    let mut past = (journal
        .events_since(ACCOUNT_A, None)
        .await
        .unwrap()
        .into_iter())
    .find_map(|e| matches!(e.kind, EventKind::LegFilled { .. }).then_some(e.kind))
    .expect("the fill");
    if let EventKind::LegFilled { execution_id, .. } = &mut past {
        *execution_id = "past its size".into();
    }
    journal
        .append_money(&[NewEvent::new(ACCOUNT_A, at, past)])
        .await
        .unwrap();
    seed_held_share(&journal, ACCOUNT_A, "beta", "SPY", at).await;

    let sim: Arc<dyn ExecutionOps> = Arc::new(SimBroker::new());
    let halt = Arc::new(HaltController::new(
        journal.clone(),
        dir.clone(),
        Clock::Wall,
    ));
    let srcs = co_tenant_sources();
    let label = boot(
        &BTreeMap::from([(ACCOUNT_A.to_string(), "sim".to_string())]),
        &srcs,
        &journal,
        &BTreeMap::from([("sim".to_string(), sim.clone())]),
        &halt,
        &mut None,
        ACCOUNT_A,
    )
    .await;
    assert_eq!(label, "Irreconcilable");

    let ops: Arc<dyn stadium::reconcile_ops::ReconcileOps> =
        Arc::new(stadium::reconcile_ops::ReconcileView::new(sim));
    let now = Clock::Wall.now();
    let report =
        stadium::reconcile::listed_pass(ACCOUNT_A, &journal, &ops, None, "tok", now, &halt)
            .await
            .unwrap();
    let proj = fold_of(&journal, ACCOUNT_A).await;
    let lifted = stadium::boot::lift_cleared(ACCOUNT_A, &report, &srcs, &proj, &halt)
        .await
        .unwrap();
    assert_eq!(lifted, []);
    let on =
        |source: &str| (halt.halt_of(&HaltScope::Source(source.to_string()))).map(|r| r.taxonomy);
    assert_eq!(
        (on(SOURCE_A), on(SOURCE_B)),
        (Some(HaltTaxonomy::ReconcileIrreconcilable), None)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// A venue whose POSITIONS move between two boots: 2 shares on the first read,
/// none after. Everything else is inert -- boot reconcile reads positions and
/// (with no open item of ours) nothing else.
struct MovingVenue {
    reads: std::sync::atomic::AtomicU32,
}

impl ExecutionOps for MovingVenue {
    fn broker_id(&self) -> &'static str {
        "sim"
    }
    fn capabilities(&self) -> taji_brokerage::capabilities::CapabilityMatrix {
        taji_brokerage::capabilities::CapabilityMatrix::default()
    }
    fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
        Some(intent.intent_id.to_string())
    }
    fn place_order(
        &self,
        _token: &str,
        _intent: &OrderIntent,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<
                        taji_brokerage::execution::OrderSnapshot,
                        taji_brokerage::error::BrokerageError,
                    >,
                > + Send
                + '_,
        >,
    > {
        Box::pin(async {
            Err(taji_brokerage::error::BrokerageError::Unsupported(
                "unused".into(),
            ))
        })
    }
    fn order_status(
        &self,
        _token: &str,
        _order_id: &str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<
                        taji_brokerage::execution::OrderSnapshot,
                        taji_brokerage::error::BrokerageError,
                    >,
                > + Send
                + '_,
        >,
    > {
        Box::pin(async {
            Err(taji_brokerage::error::BrokerageError::Unsupported(
                "unused".into(),
            ))
        })
    }
    fn orders_since(
        &self,
        _token: &str,
        _account: &str,
        _since: jiff::Timestamp,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<
                        Vec<taji_brokerage::execution::OrderSnapshot>,
                        taji_brokerage::error::BrokerageError,
                    >,
                > + Send
                + '_,
        >,
    > {
        Box::pin(async { Ok(vec![]) })
    }
    fn positions(
        &self,
        _token: &str,
        _account: &str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<
                        Vec<taji_brokerage::execution::InstrumentPosition>,
                        taji_brokerage::error::BrokerageError,
                    >,
                > + Send
                + '_,
        >,
    > {
        let n = self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Box::pin(async move {
            Ok(if n == 0 {
                vec![taji_brokerage::execution::InstrumentPosition {
                    instrument_id: "QQQ".into(),
                    side_quantity: Decimal::new(2, 0),
                    avg_entry_price: None,
                    current_price: None,
                }]
            } else {
                vec![]
            })
        })
    }
    fn cancel_order(
        &self,
        _token: &str,
        _order_id: &str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<(), taji_brokerage::error::BrokerageError>>
                + Send
                + '_,
        >,
    > {
        Box::pin(async { Ok(()) })
    }
}

/// A break confirms only when a later pass sees it identical. The quiet case is
/// `a_boot_human_flatten_on_one_account_halts_that_seat_and_leaves_the_other_admissible`
/// above. This is the other half: a venue that MOVED between two boots leaves
/// the second un-halted, because a gap that changed under us is not evidence of anything.
#[tokio::test]
async fn a_boot_gap_that_moves_between_two_boots_does_not_halt() {
    let dir = halt_dir();
    let journal = Arc::new(MemJournal::new());
    seed_held_share(
        &journal,
        ACCOUNT_A,
        "alpha",
        "QQQ",
        "2026-08-17T13:30:00Z".parse().unwrap(),
    )
    .await;
    let venue = Arc::new(MovingVenue {
        reads: std::sync::atomic::AtomicU32::new(0),
    });
    let brokers: BTreeMap<String, Arc<dyn ExecutionOps>> =
        BTreeMap::from([("sim".to_string(), venue as Arc<dyn ExecutionOps>)]);
    let halt = Arc::new(HaltController::new(
        journal.clone(),
        dir.clone(),
        Clock::Wall,
    ));

    let mut boot_halt_reason = None;
    let (accounts, srcs) = (bindings(), sources());
    for _ in 0..2 {
        assert_eq!(
            boot(
                &accounts,
                &srcs,
                &journal,
                &brokers,
                &halt,
                &mut boot_halt_reason,
                ACCOUNT_A
            )
            .await,
            "Pending",
            "the two boots disagree, so nothing is confirmed"
        );
    }
    assert!(boot_halt_reason.is_none());
    assert_eq!(
        halt.blocking(&HaltScope::Source(SOURCE_A.to_string())),
        None,
        "a gap that moved is not a finding: the seat stays admissible"
    );
    assert!(
        !journal
            .events_since(ACCOUNT_A, None)
            .await
            .unwrap()
            .iter()
            .any(|e| matches!(e.kind, EventKind::PositionAdjusted { .. })),
        "and nothing is written to the ledger"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
