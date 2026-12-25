//! The `taji_brokerage` items a source names, by name at their paths there.

pub use taji_brokerage::{
    Access, Aggressor, Asked, AssetCapability, BarEvent, BrokerageError, CapabilityMatrix,
    ConstraintWord, Constraints, DataProduct, DirectionScope, EquitySession, Exec, Execution,
    ExecutionOps, ExerciseAction, ExerciseRequest, ExitPlan, Fee, FuturesOps, Get, GoodTill,
    GroupEdit, GroupLink, HistoricalData, Instrument, InstrumentClass, InstrumentPosition,
    IntentError, Interval, Join, Lane, Leg, LegRole, LegState, LiveStream, MarketData, Member,
    Membership, Money, NativeBracket, NetPrice, OcaMode, OptionRight, OrderCoverage, OrderIntent,
    OrderKind, OrderPreview, OrderSnapshot, OrderSource, OrderState, OrderStateUpdate, OrderWord,
    Part, Peg, PlanAnchor, Policy, PositionIntentEffect, PositionStructure, Predicate, PriceRule,
    ProtectionCapability, ProtectionMatrix, ProtectiveScope, ProviderId, QuoteTick, REACH_SHARE,
    ReadError, Regroup, ReplaceAck, ReplaceRequest, ResidencyCtx, RestingProtective, Rows,
    SessionSet, Side, Source, StockRange, StreamAsk, StreamStatus, StructureScope, Subject,
    SupervisedCause, Tier, Tif, TifWord, Trade, TradeTick, Trail, Tranche, Tri, Update,
    VENUE_CALL_WAIT, VenueClock, VenueFill, VenueReads, VenueRoute, VolHedge, VolPer, VolReference,
    Window, adjustment_of_word, adjustment_word, canonical_symbol, dated_future_parts,
    dated_future_parts_at, is_continuous, is_dated_future, minute_share, parse_item, private,
    unserved_session, unserved_tier,
};

/// As `taji_brokerage::amend`.
pub mod amend {
    pub use taji_brokerage::amend::{ReplaceAck, ReplaceRequest};
}

/// As `taji_brokerage::bar_event`.
pub mod bar_event {
    pub use taji_brokerage::bar_event::BarEvent;
}

/// As `taji_brokerage::calendar`.
pub mod calendar {
    pub use taji_brokerage::calendar::{
        SessionCalendar, equity_session, et_wall_instant, extended, hours, is_session_day,
        overnight, session_at, session_end_utc, session_open_utc, trade_date,
    };
}

/// As `taji_brokerage::capabilities`.
pub mod capabilities {
    pub use taji_brokerage::capabilities::{
        AssetCapability, CapabilityMatrix, DirectionScope, EquitySession, NativeBracket,
        OrderCoverage, ProtectionCapability, ProtectionMatrix, ProtectiveScope, RestingProtective,
        SessionSet, StructureScope, Tri,
    };
}

/// As `taji_brokerage::chain`.
pub mod chain {
    pub use taji_brokerage::chain::{
        Chain, ChainRow, Expiry, INDEX_ROOTS, Probability, bare_underlying, roots_of, underlying_of,
    };
}

/// As `taji_brokerage::data_request`.
pub mod data_request {
    pub use taji_brokerage::data_request::{
        Access, CostClass, Depth, Interval, ProviderCap, continuous_rank, dated_future_id,
        dated_future_parts, future_root, is_dated_future, is_occ,
    };
}

/// As `taji_brokerage::details`.
pub mod details {
    pub use taji_brokerage::details::{Kind, PriceFormat, exchange_word};
}

/// As `taji_brokerage::egress`.
pub mod egress {
    pub use taji_brokerage::egress::{
        Egress, Frame, Grant, Login, LoginId, Sealed, Secret, SendError, Socket, Ws,
    };

    #[cfg(feature = "egress-harness")]
    /// As `taji_brokerage::egress::harness`.
    pub mod harness {
        pub use taji_brokerage::egress::harness::{Sent, Upstream, fixed, golden};
    }
}

/// As `taji_brokerage::error`.
pub mod error {
    pub use taji_brokerage::error::BrokerageError;
}

/// As `taji_brokerage::execution`.
pub mod execution {
    pub use taji_brokerage::execution::{
        Asked, Execution, InstrumentPosition, LegRole, LegState, OrderSnapshot, fan_out,
    };
}

/// As `taji_brokerage::facts`.
pub mod facts {
    pub use taji_brokerage::facts::{ExpiryType, Facts, Rung, Settlement, Style, Ticks};
}

/// As `taji_brokerage::http`.
pub mod http {
    pub use taji_brokerage::http::{order_client, pooled};
}

/// As `taji_brokerage::intent`.
pub mod intent {
    pub use taji_brokerage::intent::{
        Adjust, AdjustTo, Algo, AlgoPriority, ConstraintWord, Constraints, Exec, GoodTill,
        Instrument, Join, Leg, LinkBasis, LinkUnit, NetPrice, OcaMode, Offset, OptionRight,
        OrderIntent, OrderKind, OrderSource, OrderWord, Peg, PositionIntentEffect, Predicate,
        PriceLink, PriceRule, RiskAversion, Rule, Scale, Side, SliceOrder, Stop, TaxLot, Tif,
        TifWord, Trail, Tranche, Trigger, TwapPricing, VolPer, VolReference, occ_root, occ_symbol,
    };
}

/// As `taji_brokerage::number`.
pub mod number {
    pub use taji_brokerage::number::know;
}

/// As `taji_brokerage::order`.
pub mod order {
    pub use taji_brokerage::order::Leg;
}

/// As `taji_brokerage::preview`.
pub mod preview {
    pub use taji_brokerage::preview::{ExerciseAction, ExerciseRequest};
}

/// As `taji_brokerage::queue`.
pub mod queue {
    pub use taji_brokerage::queue::{
        Admitted, Basis, Budget, Cap, Charge, Family, Full, Held, Kind, LimitKind, Opened, Spend,
        admit,
    };
}

/// As `taji_brokerage::read`.
pub mod read {
    pub use taji_brokerage::read::{
        DEC, Filled, OptionPrint, dec_at, dec_mantissa, fills_of, ns_string, open_end,
    };

    /// As `taji_brokerage::read::meta`.
    pub mod meta {
        pub use taji_brokerage::read::meta::{SCOPE, SUMMARY, of};
    }
}

/// As `taji_brokerage::reference`.
pub mod reference {
    pub use taji_brokerage::reference::{
        Caev, Currency, EstimateLine, FundamentalKind, Line, Period, RatingAction, SCANS, Stat,
        TickRung, Unit, knowable, new_york,
    };

    /// As `taji_brokerage::reference::constituents`.
    pub mod constituents {
        pub use taji_brokerage::reference::constituents::Row;
    }

    /// As `taji_brokerage::reference::corporate_actions`.
    pub mod corporate_actions {
        pub use taji_brokerage::reference::corporate_actions::{Row, to_batch};
    }

    /// As `taji_brokerage::reference::depth`.
    pub mod depth {
        pub use taji_brokerage::reference::depth::{Row, schema, to_batch};
    }

    /// As `taji_brokerage::reference::details`.
    pub mod details {
        pub use taji_brokerage::reference::details::{Row, to_batch};
    }

    /// As `taji_brokerage::reference::earnings`.
    pub mod earnings {
        pub use taji_brokerage::reference::earnings::Row;
    }

    /// As `taji_brokerage::reference::executive_comp`.
    pub mod executive_comp {
        pub use taji_brokerage::reference::executive_comp::Row;
    }

    /// As `taji_brokerage::reference::filing_sections`.
    pub mod filing_sections {
        pub use taji_brokerage::reference::filing_sections::{Row, to_batch};
    }

    /// As `taji_brokerage::reference::filings`.
    pub mod filings {
        pub use taji_brokerage::reference::filings::{Row, to_batch};
    }

    /// As `taji_brokerage::reference::fundamentals`.
    pub mod fundamentals {
        pub use taji_brokerage::reference::fundamentals::{Row, to_batch};
    }

    /// As `taji_brokerage::reference::holdings`.
    pub mod holdings {
        pub use taji_brokerage::reference::holdings::Row;
    }

    /// As `taji_brokerage::reference::imbalance`.
    pub mod imbalance {
        pub use taji_brokerage::reference::imbalance::{Row, schema, to_batch};
    }

    /// As `taji_brokerage::reference::index_daily`.
    pub mod index_daily {
        pub use taji_brokerage::reference::index_daily::Row;
    }

    /// As `taji_brokerage::reference::insider_trades`.
    pub mod insider_trades {
        pub use taji_brokerage::reference::insider_trades::{Row, to_batch};
    }

    /// As `taji_brokerage::reference::instrument`.
    pub mod instrument {
        pub use taji_brokerage::reference::instrument::{Row, to_batch};
    }

    /// As `taji_brokerage::reference::ipos`.
    pub mod ipos {
        pub use taji_brokerage::reference::ipos::{Row, to_batch};
    }

    /// As `taji_brokerage::reference::news`.
    pub mod news {
        pub use taji_brokerage::reference::news::{Row, to_batch};
    }

    /// As `taji_brokerage::reference::ownership_stakes`.
    pub mod ownership_stakes {
        pub use taji_brokerage::reference::ownership_stakes::Row;
    }

    /// As `taji_brokerage::reference::political_trades`.
    pub mod political_trades {
        pub use taji_brokerage::reference::political_trades::Row;
    }

    /// As `taji_brokerage::reference::estimates`.
    pub mod estimates {
        pub use taji_brokerage::reference::estimates::Row;
    }

    /// As `taji_brokerage::reference::ratings`.
    pub mod ratings {
        pub use taji_brokerage::reference::ratings::Row;
    }

    /// As `taji_brokerage::reference::transcripts`.
    pub mod transcripts {
        pub use taji_brokerage::reference::transcripts::Row;
    }

    /// As `taji_brokerage::reference::screener`.
    pub mod screener {
        pub use taji_brokerage::reference::screener::{Row, to_batch};
    }

    /// As `taji_brokerage::reference::search`.
    pub mod search {
        pub use taji_brokerage::reference::search::{Row, to_batch};
    }

    /// As `taji_brokerage::reference::statistics`.
    pub mod statistics {
        pub use taji_brokerage::reference::statistics::{Row, to_batch};
    }

    /// As `taji_brokerage::reference::status`.
    pub mod status {
        pub use taji_brokerage::reference::status::{Row, schema, to_batch};
    }
}

/// As `taji_brokerage::residency`.
pub mod residency {
    pub use taji_brokerage::residency::{compile, entry_order, tier};
}

/// As `taji_brokerage::stream_status`.
pub mod stream_status {
    pub use taji_brokerage::stream_status::StreamStatus;
}

/// As `taji_brokerage::traits`.
pub mod traits {
    pub use taji_brokerage::traits::{
        AutoLiq, ExecutionOps, FuturesOps, HistoricalData, LiveStream, ManyBars, ManyRaw, Margin,
        Money, Raw, RawBars, VenueClock, VenueReads, VenueRoute, unserved_session,
    };
}
