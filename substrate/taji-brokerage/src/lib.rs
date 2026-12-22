//! The vendor-neutral vocabulary between Taji and a venue adapter: order
//! intents and their state machine, execution and position records, data
//! requests and the read types an adapter answers with, the capability matrix
//! an adapter declares, and the exit-plan and supervision types. With the
//! default `kernel` feature it also holds the traits an adapter implements
//! (`ExecutionOps`, `MarketData`, ...), the write queue, the order stream, the
//! rule book and the pooled HTTP clients; `egress` adds the one path every
//! vendor send passes through to have its secret markers substituted.

#![forbid(unsafe_code)]

pub mod alerts;
pub mod amend;
pub mod bar_event;
pub mod calendar;
pub mod capabilities;
pub mod chain;
pub mod data_request;
pub mod derived;
pub mod details;
#[cfg(feature = "egress")]
pub mod egress;
pub mod error;
pub mod execution;
pub mod facts;
pub mod fill;
pub mod finder;
pub mod fsm;
pub mod groups;
#[cfg(feature = "kernel")]
pub mod http;
pub mod intent;
pub mod number;
#[cfg(feature = "schema")]
pub(crate) mod jiff_schema {
    //! Local schema adapters matching `schemars` `jiff02` output until `schemars` supports `jiff` 1.
    use std::borrow::Cow;

    use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};

    pub(crate) struct Date;
    impl JsonSchema for Date {
        fn inline_schema() -> bool {
            true
        }
        fn schema_name() -> Cow<'static, str> {
            "Date".into()
        }
        fn schema_id() -> Cow<'static, str> {
            "jiff::Date".into()
        }
        fn json_schema(_: &mut SchemaGenerator) -> Schema {
            json_schema!({
                "type": "string",
                "format": "date"
            })
        }
    }

    pub(crate) struct Timestamp;
    impl JsonSchema for Timestamp {
        fn inline_schema() -> bool {
            true
        }
        fn schema_name() -> Cow<'static, str> {
            "Timestamp".into()
        }
        fn schema_id() -> Cow<'static, str> {
            "jiff::Timestamp".into()
        }
        fn json_schema(_: &mut SchemaGenerator) -> Schema {
            json_schema!({
                "type": "string",
                "format": "date-time"
            })
        }
    }
}
pub mod option_model;
pub mod order;
#[cfg(feature = "kernel")]
pub mod order_stream;
pub mod presets;
pub mod preview;
#[cfg(feature = "kernel")]
pub mod queue;
pub mod read;
pub mod reference;
pub mod residency;
#[cfg(feature = "kernel")]
pub mod rules;
pub mod side;
pub mod spread;
pub mod state;
pub mod stream_status;
pub mod supervisor;
pub mod surface;
pub mod trade;
#[cfg(feature = "kernel")]
pub mod traits;
pub mod trips;

pub use amend::{AmendDecision, AmendError, AmendRoute, ReplaceAck, ReplaceRequest, Seat};
pub use bar_event::BarEvent;
pub use capabilities::{
    AssetCapability, CapabilityMatrix, DataProduct, DirectionScope, EntryWindowEt, EquitySession,
    Holder, NativeBracket, Need, OrderCoverage, ProtectionCapability, ProtectionMatrix,
    ProtectiveScope, RestingProtective, SessionSet, StructureScope, Tri,
};
pub use data_request::{
    ADJUSTMENTS, Access, CostClass, DataRequest, Depth, InstrumentClass, Interval, ProviderCap,
    ProviderId, TIMEFRAMES, adjustment_of_word, adjustment_word, canonical_symbol, dated_future_id,
    dated_future_parts, dated_future_parts_at, is_continuous, is_dated_future, is_occ,
    is_ts_option, parse_legs,
};
pub use error::BrokerageError;
pub use execution::{
    Asked, Execution, Fill, FillSource, GroupLink, InstrumentPosition, LegRef, LegRole, LegState,
    OrderSnapshot, Position,
};
pub use fsm::{BasisCause, PlanAction, PlanBinding, PlanState, ProtectionState, Standing};
pub use groups::{GroupEdit, Member, Membership, Regroup};
pub use intent::{
    Adjust, AdjustTo, Algo, ChangeRule, Chase, ChaseEnd, ConstraintWord, Constraints, Exec,
    FillRule, GoodTill, HedgeRef, Instrument, IntentError, Join, MarginRule, NetPrice, OcaMode,
    Offset, OptionRight, OrderIntent, OrderKind, OrderSource, OrderWord, Peg, PositionIntentEffect,
    Predicate, PriceRule, Scale, Side, StockRange, Stop, Tif, TifWord, Trail, Trigger, Unsupported,
    VolHedge, VolPer, VolReference, VolumeRule, Window, desk_of_key,
};
pub use order::{
    ExitPlan, Leg, PlanAnchor, PlanError, PlanInvariants, RuleRef, StopLine, Tranche, TrancheLabel,
};
#[cfg(feature = "kernel")]
pub use order_stream::{OrderStateStream, OrderStateUpdate};
pub use preview::{
    ExerciseAction, ExerciseRequest, FillPreview, Greeks, LegGreeks, NetGreeks, OrderPreview,
    Preview, VenuePreview,
};
#[cfg(feature = "kernel")]
pub use queue::{Queued, WriteSlot};
pub use read::{
    Aggressor, Answer, Bar, Filled, Gap, Get, Got, HeldSpan, Lane, Miss, Missing, Part, Policy,
    QuoteTick, ReadError, Rows, Segment, SessionSpan, Skipped, Source, StreamAsk, Subject,
    TradeTick, Tried, Update, VAULT_LOCKED, parse_item, parse_symbols,
};
pub use residency::{
    AccountResidencyRow, CrashShares, EntryOrder, NativePairSeat, PositionStructure, ResidencyCtx,
    ResidencySplit, ResidentStop, SeatLegs, SupervisedCause, SupervisedLeg, SupervisedRender,
    SupervisionCause, Tier, TierRendering, UnworkableCause, Workability, entry_order,
};
#[cfg(feature = "kernel")]
pub use rules::{DefinitionRef, Rule, RuleBook, RuleFire, StopSpec};
pub use state::OrderState;
pub use stream_status::StreamStatus;
pub use supervisor::{Judge, On, QuoteSide, SupervisedLevel, TriggerDirection};
pub use taji_types::{clock, ids};
pub use trade::Trade;
#[cfg(feature = "kernel")]
pub use traits::{
    AutoLiq, ExecutionOps, Fee, FuturesOps, HistoricalData, LiveStream, Margin, MarketData, Money,
    REACH_SHARE, VENUE_CALL_WAIT, VenueClock, VenueFill, VenueReads, VenueRoute, minute_share,
    private, unserved_session, unserved_tier,
};

#[cfg(all(test, feature = "kernel"))]
mod tests {
    //! Trait-composition tests: the `MarketData` blanket impl,
    //! dyn-compatibility, and the default method bodies.
    use super::*;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Arc;
    use taji_types::{OHLCV, Timeframe};
    use tokio::sync::broadcast;

    fn d(v: f64) -> rust_decimal::Decimal {
        taji_types::px::from_f64(v).unwrap()
    }

    /// Minimal mock that implements MarketData via the three sub-traits +
    /// `Sealed` opt-in. Tests the trait composition: any type that satisfies
    /// `HistoricalData + LiveStream + Sealed` is automatically `MarketData`
    /// via the blanket impl.
    struct MockMarketData;

    impl private::Sealed for MockMarketData {}

    impl HistoricalData for MockMarketData {
        fn get_bars(
            &self,
            _item: &Subject,
            _timeframe: Timeframe,
            _start: i64,
            _end: i64,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>> {
            Box::pin(async {
                Ok(vec![OHLCV {
                    time: 1000,
                    open: d(10.0),
                    high: d(11.0),
                    low: d(9.0),
                    close: d(10.5),
                    volume: d(100.0),
                    vwap: None,
                    ..OHLCV::default()
                }])
            })
        }
    }

    impl LiveStream for MockMarketData {
        fn subscribe_bars(
            &self,
            _item: &Subject,
            _timeframe: Timeframe,
            _from_time: Option<i64>,
        ) -> Pin<
            Box<
                dyn Future<Output = Result<broadcast::Receiver<BarEvent>, BrokerageError>>
                    + Send
                    + '_,
            >,
        > {
            Box::pin(async { Err(BrokerageError::Provider("mock has no streaming".into())) })
        }

        fn unsubscribe(
            &self,
            _item: &Subject,
            _timeframe: Timeframe,
        ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
            Box::pin(async { Ok(()) })
        }
    }

    #[tokio::test]
    async fn blanket_market_data_impl_reaches_both_halves() {
        // One value, reached through the composed `MarketData` supertrait --
        // the historical half and the live half both dispatch.
        let md: Arc<dyn MarketData> = Arc::new(MockMarketData);
        let rklb: Subject = "equity:RKLB".parse().unwrap();

        let bars = md.get_bars(&rklb, Timeframe::Daily, 0, 1000).await.unwrap();
        assert_eq!(bars.len(), 1);
        assert_eq!(bars[0].close, d(10.5));

        let err = md
            .subscribe_bars(&rklb, Timeframe::OneMinute, None)
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::Provider(_)));
    }

    #[tokio::test]
    async fn warm_up_default_impl_is_noop_ok() {
        // Providers that don't override warm_up (mocks, REST-only adapters)
        // get a no-op default that always returns Ok. Verifies the trait
        // surface stays additive -- adding warm_up did not force every impl
        // to provide one.
        let mock = MockMarketData;
        assert!(mock.warm_up().await.is_ok());
        // Idempotent: calling again is still Ok (default impl is stateless).
        assert!(mock.warm_up().await.is_ok());
    }

    #[tokio::test]
    async fn fetch_trades_default_impl_returns_not_supported() {
        // Providers that don't override fetch_trades get a default that
        // returns BrokerageError::Provider("not supported").
        let mock = MockMarketData;
        let now = chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now());
        let err = mock
            .fetch_trades(&"equity:RKLB".parse().unwrap(), now, now)
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::Provider(_)));
    }

    /// Compile-time assertion: a concrete type implementing `HistoricalData
    /// + LiveStream + Sealed` automatically satisfies `MarketData` via the
    /// blanket impl. Also verifies dyn-compatibility of the supertrait --
    /// `Arc<dyn MarketData>` is constructible from `Arc<MockMarketData>`,
    /// and `Arc<dyn HistoricalData>` is reachable via supertrait upcasting.
    #[test]
    fn trait_split_preserves_dyn_compat() {
        let mock: Arc<MockMarketData> = Arc::new(MockMarketData);
        let _md: Arc<dyn MarketData> = mock.clone();
        let _hist: Arc<dyn HistoricalData> = mock.clone();
        let _live: Arc<dyn LiveStream> = mock;
    }
}
