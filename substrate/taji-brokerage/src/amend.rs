//! The amend vocabulary: what a reprice ASKS for, what the venue ANSWERED, and
//! the pure adjudication that decides HOW the ask routes.
//!
//! Total and clockless, like every other decision in this crate: [`adjudicate`]
//! reads declared facts and returns a route. Nothing here touches a wire, a
//! journal or a clock — stadium's actor owns the guarded operation and the
//! adapter owns the vendor sequencing.

use rust_decimal::Decimal;

use crate::capabilities::Tri;
use crate::intent::{OrderSource, Side};
use crate::order::{Leg, tighter};

/// The one thing [`ReplaceRequest::new`] refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AmendError {
    #[error("a replace must move at least one price; both limit_price and stop_price were None")]
    NothingToMove,
}

/// What a reprice asks the venue to change. PRICES ONLY, plus which order and
/// who asks.
///
/// Immutable by unrepresentability: there is no side, no symbol, no order-type
/// and no qty field, so a replace can neither contain an opening leg nor resize
/// exposure, and a venue's own restrictions (side/symbol/type unchangeable) are
/// unrepresentable rather than checked. Qty is a deliberate exclusion — re-scale
/// is a plan operation, and a qty change would drag the held-store fold in.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ReplaceRequest {
    /// `None` = the addressed order itself. `Some(leg)` = that protective child
    /// of the addressed order's venue-minted group; the adapter resolves the
    /// venue's own child id (vendor sequencing below the trait boundary).
    pub leg: Option<Leg>,
    /// The member of a fanned-out composite (`LegState::tranche`) the ask
    /// addresses; `None` = the group as placed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tranche: Option<u32>,
    pub limit_price: Option<Decimal>,
    pub stop_price: Option<Decimal>,
    /// Who asks, for a venue that marks an automated order; `None` = unsaid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<OrderSource>,
}

impl ReplaceRequest {
    /// The one fallible entry: it refuses the all-`None` request, which is a
    /// no-op ask that would spend a wire call to change nothing. Fields stay
    /// `pub` for reads; the actor and the adapter construct only through here.
    pub fn new(
        leg: Option<Leg>,
        limit_price: Option<Decimal>,
        stop_price: Option<Decimal>,
    ) -> Result<Self, AmendError> {
        if limit_price.is_none() && stop_price.is_none() {
            return Err(AmendError::NothingToMove);
        }
        Ok(Self {
            leg,
            tranche: None,
            limit_price,
            stop_price,
            source: None,
        })
    }
}

/// What the venue said when it accepted a replacement.
#[derive(Debug, Clone, PartialEq)]
pub struct ReplaceAck {
    /// The venue order id actually PATCHed (the CHILD id when `leg` addressed
    /// one, which is not the id the caller passed).
    pub replaced_order_id: String,
    pub new_order_id: String,
    /// The ref the venue minted/echoed on the NEW order.
    /// Journal-anchored authority for later forgery checks
    /// on this id: `expected_ref(intent)` no longer applies to it.
    pub new_ref: Option<String>,
    /// Broker-opaque status string, same convention as `OrderSnapshot.state`.
    pub state: String,
}

/// Where the order being amended sits at the venue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seat {
    Standalone,
    /// One leg of a venue-minted OCO/bracket group.
    PairLeg,
}

/// How an amend reaches the venue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AmendRoute {
    /// The venue replaces atomically.
    Native,
    /// Seat the new protective first, then retract the old — no naked window,
    /// available only where the venue tolerates two protectives over the same
    /// shares.
    PlaceThenCancel,
    /// Retract first, then seat: a NAKED WINDOW opens, and it must be rendered
    /// and its duration receipted.
    CancelThenPlace,
    /// The only refusal, and it is honest rather than protective: cancelling one
    /// leg of a venue-minted group invokes the venue's OWN group semantics (the
    /// sibling may die with it), so "this leg cannot be moved here" is the only
    /// true per-order answer. The plan-level rebuild is the operator's.
    Unmovable,
}

/// One adjudication, carrying the basis it decided on so a surface can state it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AmendDecision {
    pub route: AmendRoute,
    /// `tighter(position_side, to, from)` — THE risk-direction definition,
    /// reused rather than restated.
    pub tightening: bool,
    /// The fact as READ. `Unverified` routes like `No` operationally (attempting
    /// the wire call would be probing, which the declared-never-probed rule forbids) but must never be
    /// RENDERED as `No`, which is why the decision carries the `Tri`.
    pub replace_support: Tri,
}

/// How this amend routes, given what the venue declares.
///
/// Takes exactly the facts it reads, never a whole capability struct: the
/// declaration's shape is the caller's problem, and a total function of seven
/// values is exhaustively testable.
///
/// `side` is the POSITION's side (the plan's), which is [`tighter`]'s
/// convention: a protective leg's own exit side is the opposite one.
#[allow(clippy::too_many_arguments)] // seven plain facts; a struct here would only rename them
pub fn adjudicate(
    replace_support: Tri,
    duplicate_protective_ok: Tri,
    seat: Seat,
    leg: Leg,
    side: Side,
    from: Decimal,
    to: Decimal,
) -> AmendDecision {
    let route = match (replace_support, seat, leg, duplicate_protective_ok) {
        (Tri::Yes, _, _, _) => AmendRoute::Native,
        (_, Seat::PairLeg, _, _) => AmendRoute::Unmovable,
        // An uncovered target risks nothing, so the degradation is always
        // cancel-then-place.
        (_, Seat::Standalone, Leg::Take, _) => AmendRoute::CancelThenPlace,
        (_, Seat::Standalone, Leg::Stop, Tri::Yes) => AmendRoute::PlaceThenCancel,
        (_, Seat::Standalone, Leg::Stop, Tri::No | Tri::Unverified) => AmendRoute::CancelThenPlace,
    };
    AmendDecision {
        route,
        tightening: tighter(side, to, from),
        replace_support,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(n: i64) -> Decimal {
        Decimal::new(n, 0)
    }

    #[test]
    fn a_request_that_moves_nothing_is_refused() {
        assert_eq!(
            ReplaceRequest::new(Some(Leg::Stop), None, None),
            Err(AmendError::NothingToMove)
        );
        assert!(ReplaceRequest::new(None, Some(d(10)), None).is_ok());
        assert!(ReplaceRequest::new(None, None, Some(d(9))).is_ok());
        assert!(ReplaceRequest::new(Some(Leg::Take), Some(d(10)), Some(d(9))).is_ok());
    }

    #[test]
    fn a_request_round_trips_through_serde() {
        let req = ReplaceRequest::new(Some(Leg::Stop), None, Some(d(9))).unwrap();
        let v = serde_json::to_value(&req).unwrap();
        assert_eq!(serde_json::from_value::<ReplaceRequest>(v).unwrap(), req);
    }

    /// The whole table, every `Tri x Tri x Seat x Leg` cell. The route is a
    /// function of four facts and nothing else, so the exhaustive product IS
    /// the specification.
    #[test]
    fn the_decision_table_is_exhaustive() {
        let tris = [Tri::Yes, Tri::No, Tri::Unverified];
        let mut cells = 0;
        for support in tris {
            for dup in tris {
                for seat in [Seat::Standalone, Seat::PairLeg] {
                    for leg in [Leg::Take, Leg::Stop] {
                        let want = match (support, seat, leg, dup) {
                            (Tri::Yes, _, _, _) => AmendRoute::Native,
                            (_, Seat::PairLeg, _, _) => AmendRoute::Unmovable,
                            (_, Seat::Standalone, Leg::Take, _) => AmendRoute::CancelThenPlace,
                            (_, Seat::Standalone, Leg::Stop, Tri::Yes) => {
                                AmendRoute::PlaceThenCancel
                            }
                            (_, Seat::Standalone, Leg::Stop, _) => AmendRoute::CancelThenPlace,
                        };
                        let got = adjudicate(support, dup, seat, leg, Side::Buy, d(9), d(10));
                        assert_eq!(
                            got.route, want,
                            "support {support:?}, dup {dup:?}, {seat:?}, {leg:?}"
                        );
                        assert_eq!(got.replace_support, support, "the basis is carried as read");
                        cells += 1;
                    }
                }
            }
        }
        assert_eq!(
            cells,
            3 * 3 * 2 * 2,
            "every cell of the product was visited"
        );
    }

    /// `Unverified` routes exactly as `No` does -- and is still carried as
    /// `Unverified`, because a surface may not render it as a refusal the venue
    /// made.
    #[test]
    fn unverified_routes_like_no_and_renders_as_neither() {
        for seat in [Seat::Standalone, Seat::PairLeg] {
            for leg in [Leg::Take, Leg::Stop] {
                for dup in [Tri::Yes, Tri::No, Tri::Unverified] {
                    let no = adjudicate(Tri::No, dup, seat, leg, Side::Buy, d(9), d(10));
                    let un = adjudicate(Tri::Unverified, dup, seat, leg, Side::Buy, d(9), d(10));
                    assert_eq!(no.route, un.route);
                    assert_eq!(un.replace_support, Tri::Unverified);
                }
            }
        }
    }

    /// The direction is `tighter`'s and only `tighter`'s: a long's stop
    /// tightens upward, a short's downward.
    #[test]
    fn tightening_is_the_one_risk_direction_definition() {
        let up = adjudicate(
            Tri::Yes,
            Tri::No,
            Seat::Standalone,
            Leg::Stop,
            Side::Buy,
            d(9),
            d(10),
        );
        assert!(up.tightening);
        let down = adjudicate(
            Tri::Yes,
            Tri::No,
            Seat::Standalone,
            Leg::Stop,
            Side::Buy,
            d(10),
            d(9),
        );
        assert!(!down.tightening);
        let short = adjudicate(
            Tri::Yes,
            Tri::No,
            Seat::Standalone,
            Leg::Stop,
            Side::Sell,
            d(10),
            d(9),
        );
        assert!(short.tightening);
        let flat = adjudicate(
            Tri::Yes,
            Tri::No,
            Seat::Standalone,
            Leg::Stop,
            Side::Buy,
            d(10),
            d(10),
        );
        assert!(!flat.tightening, "an unmoved price reduces nothing");
    }
}
