//! The randomized half: the plan invariants under generated op sequences.
//!
//! The seed half lives in `src/order.rs`'s test module -- the plan's
//! invariant probes. This is the other half: 10,000 sequences of the six
//! operations against random starting plans, reading the invariants
//! after EVERY step rather than at the end.
//!
//! The invariants are not restated here. [`ExitPlan::invariants`] is their one
//! definition and this suite reads its verdict -- `conserved`, `all_covered`,
//! `target_within_position`, `non_negative`, `targets_within_anchor` -- so a
//! change to the model's own arithmetic moves the gate with it.
//! `ExitPlan::checked` runs inside every operation and its `debug_assert`s
//! fire under `cargo test`, so every invariant but 2 is watched twice: where
//! the operation ends, and here.
//!
//! # Invariant 2 is licensed, not unconditional
//!
//! `cancel_stop` is documented as "the one edit on this surface that uncovers
//! shares". So the property is not "always covered" -- it is that uncovered
//! shares appear ONLY downstream of an ACCEPTED `cancel_stop`. The harness
//! carries one bit for that: set when a `cancel_stop` actually changes the
//! plan, cleared by `place_stop` (which re-covers every unfilled tranche).
//! While the bit is clear, `all_covered` must hold after every step.
//!
//! # Invariant 3 is asserted but cannot fail; 3b is the one that can
//!
//! `target_within_position` is unfalsifiable as [`ExitPlan::invariants`]
//! computes it: `target_qty` sums a SUBSET of the same `open` set `open_qty`
//! sums, so `target_qty <= open_qty` holds by construction whatever any
//! operation does. The assertion is kept because the invariant is named, but
//! it must not be read as protection -- no inversion of any operation can
//! turn it red.
//!
//! `targets_within_anchor` (3b) is the same sentence measured against
//! something no operation here can move: the anchor. It is asserted alongside
//! `non_negative` (4), and unlike 3 the pair is falsifiable. See below.
//!
//! # What the randomized half reaches
//!
//! Three conservation-class cases, each refused or clamped in `order.rs`
//! rather than excluded here, so this suite runs with every shape included:
//!
//! - `spawn_target` onto the id of a FILLED tranche would delete its executed
//!   shares from the total while the anchor stayed put. It refuses, as
//!   `cancel_target` and `reprice` do.
//! - `resplit` on a pair holding less than two lots would write a NEGATIVE quantity
//!   on one neighbour and more shares than the position holds on the other.
//!   It refuses, as it does off the end of the rail.
//! - `spawn_target` over a pool that cannot fund one lot per target would write a
//!   negative quantity on the near targets and a full lot on the far ones --
//!   an exit plan promising more shares than the position holds. Both
//!   `conserved` and `target_within_position` pass it: `conserved` sums the negative tranche against the
//!   over-promise it paid for, and `target_within_position` drops the
//!   negative tranche out of BOTH sides of its comparison. `non_negative` is
//!   what sees it at the tranche, `targets_within_anchor` is the user's rule
//!   written where the bug cannot move the reference, and `spawn_target`
//!   clamps at zero.
//!
//!   No generator parameter needs widening to reach it. The region is
//!   `pool < lot * n`, reached at `lot = 1` with four
//!   shares: two `fire`s shrink the unfilled pool while leaving the filled
//!   tranches in the total, and two further `SpawnTarget`s raise `n` past what
//!   the remainder can fund.

use proptest::prelude::*;
use proptest::test_runner::{RngAlgorithm, TestCaseError, TestRng, TestRunner};
use rust_decimal::Decimal;
use taji_brokerage::{ExitPlan, Leg, PlanAnchor, Side, Tranche};

const CASES: u32 = 10_000;
/// The runner's id, held out of the spawn namespace: `spawn_target` replaces
/// the slot it names, and replacing the runner would leave a plan with none.
const RUNNER: &str = "runner";
static LOTS: [i64; 5] = [1, 5, 10, 25, 100];
static SNAPS: [i64; 6] = [1, 5, 10, 25, 50, 100];

fn cents(c: i64) -> Decimal {
    Decimal::new(c, 2)
}

fn shares(n: i64) -> Decimal {
    Decimal::from(n)
}

// ---- the starting plan -----------------------------------------------------

#[derive(Debug, Clone)]
struct PlanSeed {
    side: Side,
    /// The two anchors: a plan over a position, or a bracket over an order.
    over_order: bool,
    lot: i64,
    entry: i64,
    /// One (lots, price offset) pair per target tranche; the runner is extra.
    targets: Vec<(i64, i64)>,
    runner_lots: i64,
    stop_offset: i64,
}

impl PlanSeed {
    fn build(&self) -> ExitPlan {
        let lot = shares(self.lot);
        let stop = cents(self.entry + self.stop_offset);
        let mut tranches: Vec<Tranche> = self
            .targets
            .iter()
            .enumerate()
            .map(|(i, &(lots, offset))| {
                Tranche::take(
                    format!("tp{i}"),
                    lot * shares(lots),
                    cents(self.entry + offset),
                    stop,
                )
            })
            .collect();
        tranches.push(Tranche::runner(
            RUNNER,
            lot * shares(self.runner_lots),
            stop,
        ));

        let qty: Decimal = tranches.iter().map(|t| t.qty).sum();
        let anchor = if self.over_order {
            PlanAnchor::Order { qty }
        } else {
            PlanAnchor::Position { qty }
        };
        ExitPlan::from_tranches(anchor, self.side, lot, tranches).expect(
            "a seed plan conserves, holds one runner, and has unique ids and a positive lot",
        )
    }
}

fn plan_seed() -> impl Strategy<Value = PlanSeed> {
    (
        prop_oneof![Just(Side::Buy), Just(Side::Sell)],
        any::<bool>(),
        prop::sample::select(&LOTS[..]),
        // Entry in cents.
        10_000i64..=100_000,
        prop::collection::vec((1i64..=10, -5_000i64..=5_000), 0..=3),
        1i64..=10,
        -5_000i64..=5_000,
    )
        .prop_map(
            |(side, over_order, lot, entry, targets, runner_lots, stop_offset)| PlanSeed {
                side,
                over_order,
                lot,
                entry,
                targets,
                runner_lots,
                stop_offset,
            },
        )
}

// ---- the six operations ----------------------------------------------------

/// The six operations, at the eight entry points `order.rs` gives them: spawn is
/// ⊕TP and ⊕SL, cancel is ✕TP and ✕SL.
#[derive(Debug, Clone)]
enum Op {
    SpawnTarget {
        slot: u8,
        price: i64,
    },
    PlaceStop {
        price: i64,
    },
    Resplit {
        boundary: u8,
        cumulative: i64,
        snap: i64,
    },
    Reprice {
        tranche: u8,
        leg: Leg,
        price: i64,
    },
    CancelTarget {
        tranche: u8,
    },
    CancelStop {
        tranche: u8,
    },
    Absorb {
        delta: i64,
    },
    Fire {
        move_stops_to: Option<i64>,
    },
}

fn op() -> impl Strategy<Value = Op> {
    let price = 0i64..=150_000i64;
    prop_oneof![
        (0u8..8, price.clone()).prop_map(|(slot, price)| Op::SpawnTarget { slot, price }),
        price.clone().prop_map(|price| Op::PlaceStop { price }),
        (0u8..8, 0i64..=4_000, prop::sample::select(&SNAPS[..])).prop_map(
            |(boundary, cumulative, snap)| Op::Resplit {
                boundary,
                cumulative,
                snap
            }
        ),
        (
            0u8..16,
            prop_oneof![Just(Leg::Take), Just(Leg::Stop)],
            price.clone()
        )
            .prop_map(|(tranche, leg, price)| Op::Reprice {
                tranche,
                leg,
                price
            }),
        (0u8..16).prop_map(|tranche| Op::CancelTarget { tranche }),
        (0u8..16).prop_map(|tranche| Op::CancelStop { tranche }),
        (-1_000i64..=1_000).prop_map(|delta| Op::Absorb { delta }),
        prop::option::of(price).prop_map(|move_stops_to| Op::Fire { move_stops_to }),
    ]
}

/// A tranche id read off the plan, so an op never names one that is not there.
fn id_at(plan: &ExitPlan, i: u8) -> String {
    plan.tranches[usize::from(i) % plan.tranches.len()]
        .id
        .clone()
}

fn apply(plan: ExitPlan, op: &Op) -> ExitPlan {
    match *op {
        Op::SpawnTarget { slot, price } => plan.spawn_target(format!("tp{slot}"), cents(price)),
        Op::PlaceStop { price } => plan.place_stop(cents(price)),
        Op::Resplit {
            boundary,
            cumulative,
            snap,
        } => plan.resplit(usize::from(boundary), shares(cumulative), shares(snap)),
        Op::Reprice {
            tranche,
            leg,
            price,
        } => {
            let id = id_at(&plan, tranche);
            plan.reprice(&id, leg, cents(price))
        }
        Op::CancelTarget { tranche } => {
            let id = id_at(&plan, tranche);
            plan.cancel_target(&id)
        }
        Op::CancelStop { tranche } => {
            let id = id_at(&plan, tranche);
            plan.cancel_stop(&id)
        }
        Op::Absorb { delta } => plan.absorb(shares(delta)),
        Op::Fire { move_stops_to } => plan.fire(move_stops_to.map(cents)),
    }
}

// ---- the property ----------------------------------------------------------

fn invariants_hold(seed: &PlanSeed, ops: &[Op]) -> Result<(), TestCaseError> {
    let mut plan = seed.build();
    let mut uncovering_licensed = false;

    for (step, op) in ops.iter().enumerate() {
        let before = plan.clone();
        plan = apply(plan, op);
        match op {
            Op::CancelStop { .. } => uncovering_licensed |= plan != before,
            Op::PlaceStop { .. } => uncovering_licensed = false,
            _ => {}
        }

        let inv = plan.invariants();
        prop_assert!(
            inv.conserved,
            "step {step} {op:?} broke conservation: {inv:?}\nplan: {plan:?}"
        );
        prop_assert!(
            inv.target_within_position,
            "step {step} {op:?} promised more than the position holds: {inv:?}\nplan: {plan:?}"
        );
        prop_assert!(
            inv.non_negative,
            "step {step} {op:?} wrote a negative quantity: {inv:?}\nplan: {plan:?}"
        );
        prop_assert!(
            inv.targets_within_anchor,
            "step {step} {op:?} promised more than the anchor holds: {inv:?}\nplan: {plan:?}"
        );
        if !uncovering_licensed {
            prop_assert!(
                inv.all_covered,
                "step {step} {op:?} uncovered shares with no cancel_stop to license it: \
                 {inv:?}\nplan: {plan:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn plan_invariants_hold_under_random_op_sequences() {
    let config = ProptestConfig {
        cases: CASES,
        // The RNG below is fixed, so every failure reproduces on a re-run
        // without a persistence file to carry it.
        failure_persistence: None,
        ..ProptestConfig::default()
    };
    let mut runner =
        TestRunner::new_with_rng(config, TestRng::deterministic_rng(RngAlgorithm::ChaCha));
    let cases = (plan_seed(), prop::collection::vec(op(), 1..=20));
    if let Err(err) = runner.run(&cases, |(seed, ops)| invariants_hold(&seed, &ops)) {
        panic!("{err}");
    }
}
