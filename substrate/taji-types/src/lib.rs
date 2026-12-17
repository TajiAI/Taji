//! The vocabulary the other crates share: OHLCV bars and quotes with exact
//! decimal prices ([`px`]), timeframes and bar-boundary arithmetic, aggregation,
//! canonical-timestamp validation, the US-equities calendar and session
//! windows, data-quality and liveness states, desk, turn and plugin ids, and
//! [`Row`], an enum's JSON read by its keys.
//! A leaf: it depends on no crate in this workspace.

#![forbid(unsafe_code)]

pub mod aggregate;
pub mod boundary;
pub mod calendar;
pub mod canonical;
pub mod clock;
pub mod ids;
pub mod liveness;
pub mod ohlcv;
pub mod px;
pub mod quality;
pub mod quote;
pub mod row;
pub mod session;
pub mod stage;
#[cfg(feature = "testing")]
pub mod testing;
pub mod venue;

pub use aggregate::{aggregate, aggregate_from};
pub use boundary::{MONDAY_EPOCH_DAYS, bar_start, bar_start_from, crosses_boundary};
pub use calendar::{ExchangeCalendar, MarketDay, UsEquitiesCalendar, holiday_name};
pub use canonical::{
    NormalizeReport, TimestampFormat, ValidationError, enforce_canonical, normalize_to_utc,
    snap_canonical, validate_bars,
};
pub use ids::{DeskId, TurnId, is_plugin_id};
pub use liveness::LivenessState;
pub use ohlcv::*;
pub use quality::DataQuality;
pub use quote::Quote;
pub use row::Row;
pub use session::{DayBoundaries, Session, classify_session};
pub use venue::Venue;
