use std::future::Future;
use std::pin::Pin;

use crate::InstrumentClass;
use crate::amend::{ReplaceAck, ReplaceRequest};
use crate::capabilities::{CapabilityMatrix, ProtectionMatrix, Tri};
use crate::error::BrokerageError;
use crate::execution::{InstrumentPosition, OrderSnapshot};
use crate::groups::Regroup;
use crate::intent::OrderIntent;
use crate::preview::{ExerciseRequest, OrderPreview};

/// How long one `place_order`, `cancel_order` or `replace_order` may take, from its turn on
/// its login's write slot, before it is booked sent-but-unconfirmed for reconcile to settle.
/// An adapter that bounds its own call answers under this, so its own outcome is recorded.
pub const VENUE_CALL_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// Neutral, asset-class-agnostic execution surface — the ONLY trait stadium's
/// execution core consumes (used as `Arc<dyn ExecutionOps>`, so this trait is
/// deliberately OBJECT-SAFE: every method takes `&self` and returns either a
/// plain value or a boxed future, no generics / associated types / `Self` in
/// return position). Futures are boxed per the taji-brokerage house convention:
/// plain elided lifetimes, copy any
/// borrowed input to owned data before `Box::pin` so the returned future only
/// captures `self` + owned values.
///
/// `place_order`/`order_status`/`orders_since`/`positions`/`cancel_order`
/// dispatch on the intent's `OrderKind` (or the order's tracked kind) and
/// return `Err(BrokerageError::Unsupported)` for any asset class the concrete
/// broker does not implement. Stadium's refresh pass, listing `orders_since`,
/// is the authoritative fill path; the neutral `OrderSnapshot`/`InstrumentPosition`
/// shapes let one adapter serve options and futures alike.
pub trait ExecutionOps: Send + Sync {
    /// Stable broker tag written into every `OrderAcked`/`LegFilled` event's
    /// `broker` field (e.g. `"sim"`).
    fn broker_id(&self) -> &'static str;

    /// How long stadium waits on one write: [`VENUE_CALL_WAIT`], and before it the wait for
    /// a turn where writes queue ([`crate::Queued`]).
    fn write_wait(&self) -> std::time::Duration {
        VENUE_CALL_WAIT
    }

    /// Per-asset-class capability introspection, enforced: stadium refuses a
    /// constraint word or an off-regular session the matrix does not declare,
    /// before every POST (`undeclared` in `substrate/stadium/src/actor.rs`),
    /// and the router refuses an undeclared kind, TIF, notional or fractional
    /// qty. An absent capability passes as not measured.
    fn capabilities(&self) -> CapabilityMatrix;

    /// The protection axis (declared, never probed). Overriding IS
    /// the venue's declaration; not overriding declares nothing, which reads
    /// `Unverified` on every fact. This stays DEFAULTED: adapters outside this
    /// workspace implement this trait, so a required method here would break a
    /// consumer invisibly.
    fn protection(&self) -> ProtectionMatrix {
        ProtectionMatrix::default()
    }

    /// The ref (venue client-order-id / dedupe key) this adapter stakes on this
    /// intent at place time, and therefore the ONLY ref stadium's forgery guards
    /// and reconcile Phase A may expect the venue to echo for it.
    /// CONTRACT: deterministic pure function of the intent alone (given the
    /// adapter type) — no instance state, no wall clock, no randomness; a fresh
    /// post-crash instance of the same binary MUST return byte-identical output.
    /// `None` = this adapter stakes no echoable ref for this intent (guards skip;
    /// Phase A cannot adopt).
    ///
    /// DELIBERATELY DEFAULT-LESS: a default returning
    /// `Some(intent.intent_id.to_string())` is the trait-level analog of
    /// `#[serde(default)]` — the next adapter (whose echoed ref is a
    /// derived client_order_id, NOT the intent_id) would silently inherit the
    /// wrong convention. Every implementor is forced to declare its own.
    fn expected_ref(&self, intent: &OrderIntent) -> Option<String>;

    /// `true` = `orders_since` lists every order placed since `since`, ended ones
    /// included, each carrying its [`Self::expected_ref`]: so an intent whose ref
    /// no row carries was never placed, and reconcile ends it not placed. `false`
    /// (the default) until both halves are evidenced: absence then says nothing.
    fn lists_every_placed_ref(&self) -> bool {
        false
    }

    /// The venue order id a listed order replaced, read off the ref the venue
    /// echoes on it (`OrderSnapshot.ref_id`): how reconcile ties a replacement
    /// to its intent when the PATCH answer never arrived. `None` = this
    /// adapter stakes no replacement ref.
    fn replaced_order_of(&self, _ref_id: &str) -> Option<String> {
        None
    }

    /// Place an order, dispatching on `intent.kind`. `Err(Unsupported)` for
    /// classes this broker lacks. A determinate refusal, the adapter's own
    /// validation or the venue's definite answer, is `OrderRejected` (or
    /// `Refused` with its status); a write whose outcome is unknown is
    /// `AckedUnconfirmed`.
    fn place_order(
        &self,
        token: &str,
        intent: &OrderIntent,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>;

    fn order_status(
        &self,
        token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>;

    /// List this account's orders since `since` (business time). Powers stadium
    /// reconcile Phase A (intent<->broker-order matching) and `ForeignActivity`.
    fn orders_since(
        &self,
        token: &str,
        account: &str,
        since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>>;

    /// Current per-instrument positions for the account (absolute snapshot),
    /// keyed by broker-opaque `instrument_id`.
    ///
    /// FAIL-CLOSED CONTRACT (money-path — do not weaken): a failed venue query
    /// (HTTP error, timeout, connection reset, malformed body) MUST return
    /// `Err(BrokerageError::..)`, NEVER `Ok(vec![])`. `Ok(vec![])` is reserved
    /// for the case where the venue AFFIRMATIVELY reports the account flat. A
    /// failed GET fabricated as an empty (flat) snapshot would make stadium's
    /// `reconcile_pass` feed it into `run()`: a
    /// phantom-flat venue turns every held leg into a "we hold, broker flat ->
    /// HumanFlatten" candidate and synthesizes `OrderTerminated { state:
    /// Filled, terminal_source: HumanReported }` -- a fabricated synthetic sell
    /// fill. An `Err` instead propagates as `StadiumError::Brokerage`, is
    /// bounded by the reconcile `RetryBudget`, and then halts
    /// (`ReconcileRetryBudgetExhausted`) -- fail-closed. Every adapter carries a
    /// regression test asserting a failed positions GET returns `Err`.
    fn positions(
        &self,
        token: &str,
        account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>;

    fn cancel_order(
        &self,
        token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>>;

    /// Does this venue re-price a WORKING order atomically, for `class`?
    /// Declared, never probed -- overriding IS the declaration.
    ///
    /// `Tri` and not `bool`: a venue nobody asked must read `Unverified`, never
    /// a silent `No`. DEFAULTED for `protection()`'s reason
    /// exactly, and it does NOT live on `ProtectionCapability`: adapters build
    /// that struct as a full literal with no `..Default::default()`, so a field
    /// there would break them.
    fn supports_replace(&self, class: InstrumentClass) -> Tri {
        let _ = class;
        Tri::Unverified
    }

    /// Atomically re-price a working order, or one protective child of its
    /// venue-minted group (`req.leg`); the CHILD id is resolved inside the
    /// adapter, because that resolution is vendor sequencing.
    ///
    /// Defaulted to `Unsupported`, which is the guard living in the operation:
    /// adapters outside this workspace implement this trait (as for
    /// `protection()`), and one that has not implemented a replace must refuse
    /// one rather than fail to compile.
    fn replace_order(
        &self,
        token: &str,
        order_id: &str,
        req: &ReplaceRequest,
    ) -> Pin<Box<dyn Future<Output = Result<ReplaceAck, BrokerageError>> + Send + '_>> {
        let _ = (token, order_id, req);
        Box::pin(async {
            Err(BrokerageError::Unsupported(
                "replace_order: not implemented by this adapter".into(),
            ))
        })
    }

    /// The venue's own estimate of `intent`, placing nothing. Defaulted to
    /// `Unsupported` for `replace_order`'s reason.
    fn preview_order(
        &self,
        token: &str,
        intent: &OrderIntent,
    ) -> Pin<Box<dyn Future<Output = Result<OrderPreview, BrokerageError>> + Send + '_>> {
        let _ = (token, intent);
        Box::pin(async {
            Err(BrokerageError::Unsupported(
                "preview_order: not implemented by this adapter".into(),
            ))
        })
    }

    /// Exercise a held option contract, or mark it do-not-exercise. Defaulted to
    /// `Unsupported` for `replace_order`'s reason.
    fn exercise(
        &self,
        token: &str,
        req: &ExerciseRequest,
    ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
        let _ = (token, req);
        Box::pin(async {
            Err(BrokerageError::Unsupported(
                "exercise: not implemented by this adapter".into(),
            ))
        })
    }

    /// Change the account's venue-held position groups, answering the ids the edit
    /// left. Defaulted to `Unsupported` for `replace_order`'s reason; an adapter
    /// implements this and `VenueReads::groups` both or neither.
    fn regroup(
        &self,
        token: &str,
        req: &Regroup,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<String>, BrokerageError>> + Send + '_>> {
        let _ = (token, req);
        Box::pin(async {
            Err(BrokerageError::Unsupported(
                "regroup: not implemented by this adapter".into(),
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::InstrumentClass;
    use crate::capabilities::{
        DirectionScope, NativeBracket, ProtectionCapability, ProtectiveScope, RestingProtective,
        SessionSet, StructureScope, Tri,
    };
    use crate::intent::Side;
    use crate::order::{ExitPlan, Leg, PlanAnchor, Tranche};
    use crate::residency::{
        PositionStructure, ResidencyCtx, SupervisionCause, Tier, compile, tier,
    };
    use rust_decimal::Decimal;

    /// A venue that declares nothing. It never mentions `protection`, which is
    /// the point: the first half of the check is that this compiles at all.
    struct DeclaresNothing;

    impl ExecutionOps for DeclaresNothing {
        fn broker_id(&self) -> &'static str {
            "declares-nothing"
        }

        fn capabilities(&self) -> CapabilityMatrix {
            CapabilityMatrix::default()
        }

        fn expected_ref(&self, _intent: &OrderIntent) -> Option<String> {
            None
        }

        fn place_order(
            &self,
            _token: &str,
            _intent: &OrderIntent,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            unimplemented!("declaration-only test double; it routes nothing")
        }

        fn order_status(
            &self,
            _token: &str,
            _order_id: &str,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            unimplemented!()
        }

        fn orders_since(
            &self,
            _token: &str,
            _account: &str,
            _since: jiff::Timestamp,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>>
        {
            unimplemented!()
        }

        fn positions(
            &self,
            _token: &str,
            _account: &str,
        ) -> Pin<
            Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>,
        > {
            unimplemented!()
        }

        fn cancel_order(
            &self,
            _token: &str,
            _order_id: &str,
        ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
            unimplemented!()
        }
    }

    #[test]
    fn e3b_venue_declaring_nothing_is_unverified_everywhere() {
        let declared = DeclaresNothing.protection();
        for class in [
            InstrumentClass::Equity,
            InstrumentClass::Option,
            InstrumentClass::Future,
            InstrumentClass::Crypto,
        ] {
            let p = declared.get(class);
            assert_eq!(p.native_bracket, NativeBracket::Unverified, "{class:?}");
            assert_eq!(p.bracket_depth, None, "{class:?}");
            assert!(!p.oco, "{class:?}");
            assert_eq!(
                p.resting_protective,
                RestingProtective::Unverified,
                "{class:?}"
            );
            assert_eq!(p.duplicate_protective_ok, Tri::Unverified, "{class:?}");
        }
    }

    /// The two defaults, measured on the SAME doubles above with not
    /// one line added to either: an adapter that never mentions replace reads
    /// `Unverified` on every class (never a silent `No`) and refuses the verb.
    /// `DeclaresNothing` stands for any adapter that overrides neither.
    #[tokio::test]
    async fn a_venue_declaring_nothing_is_unverified_on_replace_and_refuses_it() {
        for class in [
            InstrumentClass::Equity,
            InstrumentClass::Option,
            InstrumentClass::Future,
            InstrumentClass::Crypto,
        ] {
            assert_eq!(
                DeclaresNothing.supports_replace(class),
                Tri::Unverified,
                "{class:?}"
            );
            assert_eq!(
                DeclaresScoped.supports_replace(class),
                Tri::Unverified,
                "{class:?}"
            );
        }
        let req = crate::amend::ReplaceRequest::new(None, None, Some(Decimal::new(9, 0)))
            .expect("a stop move is a move");
        let err = DeclaresNothing
            .replace_order("tok", "ord-1", &req)
            .await
            .expect_err("the default refuses");
        assert!(matches!(err, BrokerageError::Unsupported(_)), "{err:?}");
    }

    #[tokio::test]
    async fn a_venue_declaring_nothing_refuses_a_regroup() {
        let req = Regroup {
            account: "A".into(),
            edit: crate::groups::GroupEdit::Merge { ids: vec![] },
        };
        let err = DeclaresNothing.regroup("tok", &req).await.unwrap_err();
        assert!(matches!(err, BrokerageError::Unsupported(_)), "{err:?}");
    }

    /// A venue whose support is CONDITIONAL declares its condition and
    /// the compile resolves it -- with zero production-code changes, because
    /// the scope carrier is DATA on the capability, not code. This venue exists
    /// only inside this test module.
    struct DeclaresScoped;

    impl ExecutionOps for DeclaresScoped {
        fn broker_id(&self) -> &'static str {
            "declares-scoped"
        }

        fn capabilities(&self) -> CapabilityMatrix {
            CapabilityMatrix::default()
        }

        fn protection(&self) -> ProtectionMatrix {
            ProtectionMatrix {
                option: ProtectionCapability {
                    native_bracket: NativeBracket::None,
                    resting_protective: RestingProtective::Scoped(ProtectiveScope {
                        direction: DirectionScope::SellToCloseOnly,
                        structure: StructureScope::SingleLegOnly,
                        sessions: SessionSet::regular_only(),
                        entry_window: None,
                    }),
                    duplicate_protective_ok: Tri::Unverified,
                    ..Default::default()
                },
                ..Default::default()
            }
        }

        fn expected_ref(&self, _intent: &OrderIntent) -> Option<String> {
            None
        }

        fn place_order(
            &self,
            _token: &str,
            _intent: &OrderIntent,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            unimplemented!("declaration-only test double; it routes nothing")
        }

        fn order_status(
            &self,
            _token: &str,
            _order_id: &str,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            unimplemented!()
        }

        fn orders_since(
            &self,
            _token: &str,
            _account: &str,
            _since: jiff::Timestamp,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>>
        {
            unimplemented!()
        }

        fn positions(
            &self,
            _token: &str,
            _account: &str,
        ) -> Pin<
            Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>,
        > {
            unimplemented!()
        }

        fn cancel_order(
            &self,
            _token: &str,
            _order_id: &str,
        ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
            unimplemented!()
        }
    }

    fn d(n: i64) -> Decimal {
        Decimal::new(n, 0)
    }

    /// A long, two tranches: one target at 12, the runner, both stopped at 9.
    fn long_plan() -> ExitPlan {
        ExitPlan::from_tranches(
            PlanAnchor::Position { qty: d(200) },
            Side::Buy,
            d(1),
            vec![
                Tranche::take("tp1", d(100), d(12), d(9)),
                Tranche::runner("run", d(100), d(9)),
            ],
        )
        .expect("a conserving two-tranche plan")
    }

    #[test]
    fn e3b_synthetic_scoped_venue_compiles_with_zero_production_changes() {
        let declared = DeclaresScoped.protection();
        let cap = declared.get(InstrumentClass::Option);
        assert_eq!(tier(cap), Tier::RestingOnly);

        // Inside the scope: a long single-leg position, so the venue rests the
        // one stop over every covered share.
        let admitted = compile(
            &long_plan(),
            cap,
            &ResidencyCtx {
                class: InstrumentClass::Option,
                structure: PositionStructure::SingleLeg,
                placement_et_min: Some(600),
            },
        );
        let stop = admitted
            .resident_stop
            .as_ref()
            .expect("an admitted scope rests the stop");
        assert_eq!(stop.qty, d(200));
        assert_eq!(stop.price, d(9));
        assert_eq!(stop.sessions, SessionSet::regular_only());
        assert!(admitted.native_pairs.is_empty());
        assert_eq!(
            admitted
                .supervised
                .iter()
                .map(|l| (l.leg, l.cause))
                .collect::<Vec<_>>(),
            vec![(Leg::Take, SupervisionCause::RestingOnlyTarget)],
        );

        // Outside it: the same venue, a MULTI-leg structure. Verified refusal,
        // named by the axis that failed -- not `Unverified`, and not a silently
        // widened `Yes`.
        let refused = compile(
            &long_plan(),
            cap,
            &ResidencyCtx {
                class: InstrumentClass::Option,
                structure: PositionStructure::MultiLeg,
                placement_et_min: Some(600),
            },
        );
        assert!(refused.resident_stop.is_none());
        assert!(
            refused
                .supervised
                .iter()
                .all(|l| l.cause == SupervisionCause::ScopeStructure),
            "{:?}",
            refused.supervised
        );
    }
}
