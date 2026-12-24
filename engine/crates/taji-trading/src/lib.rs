//! Taji's composition root for the order path.
//!
//! This crate is the ONLY place in taji that may hold `Arc<dyn ExecutionOps>`.
//! Everything invariant-bearing behind it — the actor, the risk gate, the
//! `Journal` trait, the lifecycle fold, the reconciler, the halt
//! controller and the clock — arrives from `stadium`. Nothing is copied in.
//!
//! [`TradingRoot`] reaches upward through its commands over one
//! `StadiumHandle` per account, which it keeps to itself,
//! [`ReadModel`]'s query interface, and a journal-append notification; the rest
//! of the root's public items are the plain data those carry (the `pub use`s
//! below). No credential, no broker handle and no journal writer is reachable
//! above it — `tests/dependency_audit.rs` enforces that structurally.
//!
//! The crate's other half is the market-data `hub`: the one door every bar and
//! data read passes through, answering from its store and sending a provider
//! only the span it lacks, and fanning one live upstream per (provider, symbol,
//! timeframe) out to every consumer.
//!
//! The command surface (`commands`) adds no further door, and neither do the
//! strategy door (`strategy`), the held exits (`exits`) or the rules
//! driver: place, cancel, a strategy's sends, the advisory
//! `evaluate`, a tripped protective level and the
//! N entry slices of an Order-anchored plan are all conveniences over the same
//! `StadiumHandle` the root holds, and every one of them takes or
//! returns plain data.

// A read's future nests every source's: its layout outgrows the default 128.
#![recursion_limit = "256"]
// Unsafe code only where an item allows it: the Windows power request in `awake`.
#![deny(unsafe_code)]

pub mod accounts;
mod arms;
pub mod awake;
mod chase;
mod clearance;
mod commands;
pub mod config;
mod creds;
pub mod depth;
mod error;
mod exits;
pub mod fold;
mod groups;
pub mod hub;
pub mod instrument;
mod journal;
mod marks;
mod model;
mod order_book;
pub mod owner;
#[cfg(any(test, feature = "test-support"))]
mod quarterly;
pub mod quotes;
mod read_model;
mod root;
pub mod route;
mod rules;
pub mod slippage;
pub mod strategy;
pub mod track;
pub mod venues;

pub use accounts::{Account, Brokerage};
pub use arms::{LoginLimits, rate_limits};
pub use commands::AGENT_SOURCE;
pub use commands::{AgentOrder, HumanIntent, HumanOrder, Placed, SeatOrder, Verdict};
pub use config::{AccountConfig, Arm, Env, Fee, SeatGate, TradingConfig};
pub use error::{RowsError, TradingError, Word};
pub use exits::{Bind, ExitKind, Exits, HeldExits, HeldOrder};
pub use groups::{GroupMember, GroupRefusal, Groups, PositionGroup, groups_of};
pub use journal::JournalAppend;
pub use marks::{Mark, Marks};
pub use model::{AccountBook, Capability, MarkState, Position};
pub use model::{AccountFills, Fill, FillSource, Intent, Order, Orders, PlacedOrder};
pub use model::{Actor, Direction, Draft, DraftPatch, Exec, ExitPair, Field, PaneRef};
pub use model::{ArmWord, arm_word, clip, describe_trading_node, direction_of};
pub use model::{EXTENDED_BRACKET, default_targets, ladder, stop_distance};
pub use model::{ExitAt, ExitBy, ExitUnit, Funds, PairAsk};
pub use model::{Glyph, HeldLeg, LabelSide, Placement, RoundTrips, VenueOrder};
pub use model::{Inferred, LineState, LiveIntent, ModelEvent, live_intent};
pub use model::{LOT, PLAN_TRANCHES};
pub use model::{Moved, sells_calls, waits_for_open};
pub use model::{OrderRow, PendingLeg, PendingReprice, Plan, PlanLeg};
pub use model::{RefreshFailure, StopCover, StopHolder};
pub use model::{Refusal, RepriceAnswer, Reseat};
pub use model::{Shown, Size, SymbolView, TradingModel};
pub use model::{TifChip, default_tif, market_kind, next_open_words, open_risk, session};
pub use model::{buying_power_of, default_pair, exit_by, funds_pct};
pub use model::{distance, infer_order_type, lot, position_symbol, unescape};
pub use model::{next_pair_qty, reward_risk, spread_sizes, trail_line};
pub use model::{side_word, size_draft};
pub use read_model::{AccountView, BookRow, BreakKind, BreakRow, Breaks, HaltView};
pub use read_model::{OrderView, ReadModel, VenueOrderRow};
pub use root::{Claim, Held, Known, TradingRoot, Unwritten};
pub use rules::{FireDetail, Replacement, RuleFired, RulesDriver};
pub use stadium::actor::order_legs;
pub use track::Track;
