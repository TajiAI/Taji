//! The two v1 exit-plan rules, interpreted: breakeven at TP1, trail
//! after TP2. Pure, like [`crate::order`], [`crate::fsm`], [`crate::residency`]
//! and [`crate::supervisor`]: no I/O, no async, no wall clock, no venue
//! identity.
//!
//! # Why this is not the forbidden second rule engine
//!
//! The vocabulary is CLOSED BY CONSTRUCTION. There are exactly two
//! constructors -- [`Rule::breakeven_at`] and [`Rule::trail_after`] -- one
//! action kind (a stop price), no condition language, no watch registry, no
//! scheduling and no user authoring. [`crate::order::RuleRef`] stays opaque and
//! `order.rs` still never interprets it: the binding `RuleRef -> Rule` lives in
//! the [`RuleBook`] the caller constructs and owns. When a watch/rule
//! substrate lands it replaces the ARMING SOURCE of a book, not
//! this vocabulary.
//!
//! # The exposure asymmetry, discharged two ways
//!
//! The exposure-ADDING half is UNREPRESENTABLE: [`RuleFire`]'s entire effect
//! vocabulary is one stop price, so no variant, field or constructor can
//! express an opening leg, a quantity, a side or a symbol. The LOOSENING half
//! is value-dependent and cannot be typed away, so it is guarded twice -- in
//! the operation ([`crate::order::ExitPlan::tighten_stops`], which writes only
//! where it tightens) and in the interpreter ([`RuleBook`]'s `tightest_emitted`
//! ratchet, global across both rules).
//!
//! # Deliberately absent
//!
//! A third rule, any rule grammar, expiry at the close (it needs a clock, which
//! this module may not have -- it lands with the session axis), venue-delegated
//! trailing (forbidden by decision: a trail means Taji moves the stop), a
//! definition CATALOG (GAP-U15-14 -- see [`DefinitionRef`]), and persistence.

use rust_decimal::Decimal;
use sha2::{Digest, Sha256};

use crate::intent::Side;
use crate::order::{RuleRef, tighter};

/// What a rule writes when it fires. Closed: a parameterization, not a
/// language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopSpec {
    /// A stop AT this price. Breakeven's entry.
    Fixed(Decimal),
    /// A stop this far behind the observed price, on the plan's own side.
    TrailBy(Decimal),
}

/// What a rule fire cites for "which exact rule, with which exact parameters".
///
/// One variant, because the definition catalog (GAP-U15-14) does not exist and
/// this binding claims exactly what it can prove: a digest over the rule's own
/// canonical text, minted by the constructors so a caller can neither forget
/// nor forge it. The `inline:` namespace says so on the face of every citation.
/// When the catalog lands, a `Catalog { .. }` variant joins and every match
/// breaks -- the crate's exhaustive-enum discipline carries the upgrade.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DefinitionRef {
    Inline {
        name: String,
        /// Lowercase hex sha256 over [`Rule::canonical_text`].
        digest: String,
    },
}

impl DefinitionRef {
    /// `inline:{name}@sha256:{digest}` -- the string a journaled fire carries.
    pub fn cite(&self) -> String {
        match self {
            DefinitionRef::Inline { name, digest } => format!("inline:{name}@sha256:{digest}"),
        }
    }
}

/// One armed rule. Constructed only through the two constructors below.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub id: RuleRef,
    /// The tranche whose TARGET fill triggers this rule.
    pub after_fill_of: String,
    pub stop: StopSpec,
    /// Minted by the constructors, never caller-supplied.
    pub definition: DefinitionRef,
}

impl Rule {
    /// Breakeven: when `tranche_id`'s target fills, move the stops to `entry`.
    pub fn breakeven_at(id: RuleRef, tranche_id: impl Into<String>, entry: Decimal) -> Rule {
        Rule::mint(id, tranche_id.into(), StopSpec::Fixed(entry))
    }

    /// Trail: after `tranche_id`'s target fills, keep the stops `offset` behind
    /// the observed price. `None` iff `offset <= 0` -- a non-positive offset is
    /// a stop AT or THROUGH the price, which is not a trail.
    pub fn trail_after(
        id: RuleRef,
        tranche_id: impl Into<String>,
        offset: Decimal,
    ) -> Option<Rule> {
        (offset > Decimal::ZERO)
            .then(|| Rule::mint(id, tranche_id.into(), StopSpec::TrailBy(offset)))
    }

    /// The bytes the digest is taken over. Hand-written and serde-free so the
    /// citation survives any derive change, with decimals normalized so `1.50`
    /// and `1.5` are one rule rather than two.
    pub fn canonical_text(&self) -> String {
        canonical(&self.after_fill_of, self.stop)
    }

    fn mint(id: RuleRef, after_fill_of: String, stop: StopSpec) -> Rule {
        let text = canonical(&after_fill_of, stop);
        Rule {
            id,
            after_fill_of,
            stop,
            definition: DefinitionRef::Inline {
                name: name_of(stop).to_string(),
                digest: sha256_hex(&text),
            },
        }
    }
}

/// The whole effect a fire can express.
///
/// One field, and it is a price. There is no variant, no quantity, no side and
/// no symbol here, so "an opening leg is never promotable to fire-alone"
/// holds at the TYPE level rather than by a check something could skip.
#[derive(Debug, Clone, PartialEq)]
pub struct RuleFire {
    pub rule: RuleRef,
    pub definition: DefinitionRef,
    /// The ONLY effect a fire can express.
    pub move_stops_to: Decimal,
}

/// Where one rule is in its life. Not a condition language: three points on one
/// line, and the only rule that ever reaches `Active` is a trail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Waiting for its tranche's target fill.
    Armed,
    /// A trail whose tranche has filled: it fires on ticks from now on.
    Active,
    /// Fired, and it fires no more. Breakeven's terminal state.
    Done,
}

/// The armed rules of ONE plan, and the ratchet they all share.
///
/// A consuming fold, `(Self, Vec<RuleFire>)`, exactly as [`crate::fsm`] is:
/// there is no other mutation path. At most two rules in v1; the book handles
/// any subset being present.
#[derive(Debug, Clone, PartialEq)]
pub struct RuleBook {
    /// The side of the POSITION, which is what "tighter" is measured from.
    side: Side,
    rules: Vec<(Rule, Phase)>,
    /// The ratchet: the tightest stop this book has ever emitted, across BOTH
    /// rules. Nothing looser than this is ever emitted again.
    tightest_emitted: Option<Decimal>,
}

impl RuleBook {
    pub fn arm(side: Side, rules: Vec<Rule>) -> Self {
        Self {
            side,
            rules: rules.into_iter().map(|r| (r, Phase::Armed)).collect(),
            tightest_emitted: None,
        }
    }

    pub fn tightest_emitted(&self) -> Option<Decimal> {
        self.tightest_emitted
    }

    /// A tranche's TARGET filled.
    ///
    /// A breakeven on that tranche fires once and is `Done`; a trail on it goes
    /// `Active` and fires on subsequent ticks only, because the price a trail
    /// wants is the price it has not been told yet.
    pub fn on_target_fill(mut self, tranche_id: &str) -> (Self, Vec<RuleFire>) {
        let mut fires = Vec::new();
        for i in 0..self.rules.len() {
            let (rule, phase) = &self.rules[i];
            if *phase != Phase::Armed || rule.after_fill_of != tranche_id {
                continue;
            }
            match rule.stop {
                StopSpec::Fixed(entry) => {
                    // Done whether or not it emits: a breakeven that the
                    // ratchet suppresses has still had its one chance.
                    self.rules[i].1 = Phase::Done;
                    self.emit(i, entry, &mut fires);
                }
                StopSpec::TrailBy(_) => self.rules[i].1 = Phase::Active,
            }
        }
        (self, fires)
    }

    /// One observed price. Active trails emit `price ∓ offset` when that
    /// tightens past the ratchet; otherwise silence.
    ///
    /// No clock and no feed: whoever holds prices calls this, exactly as the
    /// supervisor takes its price rather than fetching one.
    pub fn on_tick(mut self, price: Decimal) -> (Self, Vec<RuleFire>) {
        let mut fires = Vec::new();
        for i in 0..self.rules.len() {
            let (rule, phase) = &self.rules[i];
            let StopSpec::TrailBy(offset) = rule.stop else {
                continue;
            };
            if *phase != Phase::Active {
                continue;
            }
            let level = match self.side {
                Side::Buy => price - offset,
                Side::Sell => price + offset,
            };
            self.emit(i, level, &mut fires);
        }
        (self, fires)
    }

    /// The one place a fire is produced, so the ratchet cannot be bypassed by
    /// adding a caller.
    fn emit(&mut self, i: usize, level: Decimal, out: &mut Vec<RuleFire>) {
        if !self
            .tightest_emitted
            .is_none_or(|prior| tighter(self.side, level, prior))
        {
            return;
        }
        self.tightest_emitted = Some(level);
        let rule = &self.rules[i].0;
        out.push(RuleFire {
            rule: rule.id.clone(),
            definition: rule.definition.clone(),
            move_stops_to: level,
        });
    }
}

fn name_of(stop: StopSpec) -> &'static str {
    match stop {
        StopSpec::Fixed(_) => "breakeven",
        StopSpec::TrailBy(_) => "trail",
    }
}

fn canonical(after_fill_of: &str, stop: StopSpec) -> String {
    let spec = match stop {
        StopSpec::Fixed(px) => format!("fixed:{}", px.normalize()),
        StopSpec::TrailBy(offset) => format!("trail_by:{}", offset.normalize()),
    };
    format!(
        "rule/v1 {} after_fill_of={after_fill_of} stop={spec}",
        name_of(stop)
    )
}

fn sha256_hex(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .fold(String::with_capacity(64), |mut acc, b| {
            use std::fmt::Write;
            let _ = write!(acc, "{b:02x}");
            acc
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::order::{ExitPlan, PlanAnchor, Tranche};

    fn d(n: i64) -> Decimal {
        Decimal::new(n, 0)
    }

    fn cents(n: i64) -> Decimal {
        Decimal::new(n, 2)
    }

    fn rule_ref(s: &str) -> RuleRef {
        RuleRef(s.to_string())
    }

    fn breakeven(tranche: &str, entry: Decimal) -> Rule {
        Rule::breakeven_at(rule_ref("be"), tranche, entry)
    }

    fn trail(tranche: &str, offset: Decimal) -> Rule {
        Rule::trail_after(rule_ref("tr"), tranche, offset).expect("a positive offset trails")
    }

    #[test]
    fn breakeven_fires_once_on_its_tranches_fill_and_never_again() {
        let book = RuleBook::arm(Side::Buy, vec![breakeven("tp1", d(100))]);
        let (book, fires) = book.on_target_fill("tp1");
        assert_eq!(fires.len(), 1, "the trigger fill fires it: {fires:?}");
        assert_eq!(fires[0].move_stops_to, d(100));
        assert_eq!(fires[0].rule, rule_ref("be"));

        let (_, again) = book.on_target_fill("tp1");
        assert!(again.is_empty(), "a fired breakeven is Done: {again:?}");
    }

    #[test]
    fn a_non_trigger_fill_and_a_tick_before_any_trail_is_active_fire_nothing() {
        let book = RuleBook::arm(
            Side::Buy,
            vec![breakeven("tp1", d(100)), trail("tp2", cents(50))],
        );
        let (book, fires) = book.on_target_fill("tp9");
        assert!(fires.is_empty(), "no rule names tp9: {fires:?}");
        let (_, fires) = book.on_tick(d(120));
        assert!(
            fires.is_empty(),
            "a trail that has not been triggered watches nothing: {fires:?}"
        );
    }

    #[test]
    fn a_trail_arms_on_its_fill_and_fires_nothing_until_a_tick() {
        let book = RuleBook::arm(Side::Buy, vec![trail("tp2", d(2))]);
        let (book, fires) = book.on_target_fill("tp2");
        assert!(
            fires.is_empty(),
            "the fill activates the trail; it does not price it: {fires:?}"
        );
        let (_, fires) = book.on_tick(d(110));
        assert_eq!(fires.len(), 1);
        assert_eq!(fires[0].move_stops_to, d(108));
    }

    #[test]
    fn a_long_trail_ratchets_up_and_a_retreating_tick_emits_nothing() {
        let (book, _) = RuleBook::arm(Side::Buy, vec![trail("tp2", d(2))]).on_target_fill("tp2");
        let (book, first) = book.on_tick(d(110));
        assert_eq!(first[0].move_stops_to, d(108));
        let (book, up) = book.on_tick(d(115));
        assert_eq!(up[0].move_stops_to, d(113), "a rising tick tightens");
        let (book, back) = book.on_tick(d(111));
        assert!(back.is_empty(), "a retreat emits nothing: {back:?}");
        assert_eq!(book.tightest_emitted(), Some(d(113)));
    }

    #[test]
    fn a_short_trail_ratchets_down_on_the_mirrored_direction() {
        let (book, _) = RuleBook::arm(Side::Sell, vec![trail("tp2", d(2))]).on_target_fill("tp2");
        let (book, first) = book.on_tick(d(90));
        assert_eq!(first[0].move_stops_to, d(92));
        let (book, down) = book.on_tick(d(85));
        assert_eq!(
            down[0].move_stops_to,
            d(87),
            "a falling tick tightens a short"
        );
        let (book, back) = book.on_tick(d(89));
        assert!(
            back.is_empty(),
            "a rally emits nothing on a short: {back:?}"
        );
        assert_eq!(book.tightest_emitted(), Some(d(87)));
    }

    #[test]
    fn the_ratchet_is_global_across_both_rules() {
        let book = RuleBook::arm(
            Side::Buy,
            vec![breakeven("tp1", d(100)), trail("tp2", d(20))],
        );
        let (book, _) = book.on_target_fill("tp1");
        let (book, _) = book.on_target_fill("tp2");
        // 105 - 20 = 85, looser than the breakeven's 100.
        let (book, loose) = book.on_tick(d(105));
        assert!(
            loose.is_empty(),
            "the trail may not undo the breakeven: {loose:?}"
        );
        assert_eq!(book.tightest_emitted(), Some(d(100)));
        let (_, tight) = book.on_tick(d(130));
        assert_eq!(
            tight[0].move_stops_to,
            d(110),
            "past the breakeven it fires"
        );
    }

    #[test]
    fn the_citation_is_a_digest_of_the_rules_own_canonical_text() {
        let rule = breakeven("tp1", Decimal::new(10025, 2));
        assert_eq!(
            rule.canonical_text(),
            "rule/v1 breakeven after_fill_of=tp1 stop=fixed:100.25"
        );
        assert_eq!(
            rule.definition.cite(),
            format!(
                "inline:breakeven@sha256:{}",
                sha256_hex(&rule.canonical_text())
            )
        );

        let same = breakeven("tp1", Decimal::new(1002500, 4));
        assert_eq!(
            same.definition, rule.definition,
            "the same parameters digest the same, whatever scale they were typed at"
        );

        let tr = trail("tp2", cents(50));
        assert_eq!(
            tr.canonical_text(),
            "rule/v1 trail after_fill_of=tp2 stop=trail_by:0.5"
        );
        assert_ne!(
            tr.definition,
            trail("tp2", cents(60)).definition,
            "a different offset is a different rule"
        );
        assert!(tr.definition.cite().starts_with("inline:trail@sha256:"));
    }

    #[test]
    fn a_non_positive_trail_offset_is_not_a_rule() {
        assert!(Rule::trail_after(rule_ref("tr"), "tp2", Decimal::ZERO).is_none());
        assert!(Rule::trail_after(rule_ref("tr"), "tp2", d(-1)).is_none());
    }

    /// The ceremony direction, as a table over both constructors and a price
    /// grid: EVERY producible fire, applied through the operation, is a
    /// reduction or a no-op. The enumeration is what makes a third action
    /// variant break this test rather than slip past it.
    #[test]
    fn every_producible_fire_tightens_or_does_nothing_never_loosens() {
        fn plan(side: Side, stop: Decimal) -> ExitPlan {
            let (target, other) = match side {
                Side::Buy => (d(110), d(114)),
                Side::Sell => (d(90), d(86)),
            };
            ExitPlan::from_tranches(
                PlanAnchor::Position { qty: d(200) },
                side,
                d(1),
                vec![
                    Tranche::take("tp1", d(100), target, stop),
                    Tranche::runner("run", d(100), stop),
                ],
            )
            .expect("the fixture conserves")
            .spawn_target("tp2", other)
        }

        // The closed vocabulary, enumerated: a third `StopSpec` or a second
        // effect field fails to construct here.
        let specs = [StopSpec::Fixed(d(100)), StopSpec::TrailBy(d(3))];
        for side in [Side::Buy, Side::Sell] {
            for spec in specs {
                for start in [d(80), d(100), d(120)] {
                    for tick in [d(70), d(95), d(105), d(140)] {
                        let rule = match spec {
                            StopSpec::Fixed(entry) => breakeven("tp1", entry),
                            StopSpec::TrailBy(offset) => trail("tp2", offset),
                        };
                        let book = RuleBook::arm(side, vec![rule]);
                        let (book, on_fill) = book.on_target_fill("tp1");
                        let (book, on_fill2) = book.on_target_fill("tp2");
                        let (_, on_tick) = book.on_tick(tick);

                        let before = plan(side, start);
                        for fire in on_fill.iter().chain(&on_fill2).chain(&on_tick) {
                            let after = before.clone().tighten_stops(fire.move_stops_to);
                            for (b, a) in before.tranches.iter().zip(&after.tranches) {
                                assert!(
                                    a.stop == b.stop || tighter(side, a.stop, b.stop),
                                    "{side:?} {spec:?} start {start} tick {tick}: \
                                     {} moved {} -> {}, which is a LOOSENING",
                                    b.id,
                                    b.stop,
                                    a.stop
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}
