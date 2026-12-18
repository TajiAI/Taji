//! The vendor contract (feature `vendor`): what a data vendor declares
//! ([`Facts`]) and does ([`Source`]), what binds a venue's account row
//! ([`VenueArm`]), its one door into the kernel ([`Cx`], over the kernel's
//! [`Host`]), its Python worker ([`Cx::worker`]), the vocabulary their
//! signatures name, the helpers a source reads ([`read`], [`chain`]) and
//! streams ([`ticks`]) with, the reads the kernel's `economic` join asks
//! ([`releases`]), and the filings and 13F vocabulary the kernel's store
//! keeps ([`filings`], [`holdings`]).

use std::any::Any;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Weak};
use std::time::Duration;

use crate::Cx;
use bytes::Bytes;
use rust_decimal::Decimal;
use serde_json::Value;
use taji_brokerage::chain::ChainRow;
use taji_brokerage::data_request::{Access, ProviderCap};
use taji_brokerage::egress::Login;
use taji_brokerage::queue::Spend;
use taji_brokerage::reference::{self, FundamentalKind};
use taji_brokerage::traits::{LiveStream, Raw};
use taji_brokerage::{
    BrokerageError, DataProduct, EquitySession, Get, HistoricalData, InstrumentClass, ReadError,
    Subject,
};
use taji_types::{OHLCV, Timeframe};
use tokio::task::AbortHandle;

pub mod book;
pub mod brokerage;
pub mod chain;
mod data;
mod error;
pub mod filings;
mod gate;
pub mod holdings;
pub mod offer;
mod order_event;
pub mod python;
pub mod read;
pub mod releases;
mod tape;
pub mod ticks;
pub mod types;
pub mod venue;

pub use data::{
    CHECK_TIMEOUT, ClassGrant, Day, Env, Hotlist, KeyVerdict, Native, Pair, ProductKey, Pulled,
    Span, TickAsk, TickEvent, Unit, assert_fills, strike_inside,
};
pub use error::{VendorError, vendor_error};
pub use gate::{Gate, READ, Read, SOCKETS, deadline, first_page, within};
pub use order_event::{OrderAction, OrderEvent};
pub use tape::{TickRx, TickTx, WeakTickTx, tick_channel};
pub use venue::{
    Accepted, Admission, Auth, Bind, BindError, Bound, BoundArm, Candidate, Fee, Levy, LinkFacts,
    LinkMethod, LinkRefusal, LinkVerdict, Listed, VenueArm, VenueFacts,
};

/// The fields a captured sign-in ([`Source::captured`]) is admitted under.
pub mod captured {
    /// The device the sign-in was issued to: the login's label, never rotated.
    pub const DEVICE_TOKEN: &str = "device_token";
    /// The refresh token, rotated at each grant and kept by the host.
    pub const REFRESH_TOKEN: &str = "refresh_token";
}

/// The field names of an OAuth sign-in's record, the words the host and a plugin both spell.
pub mod oauth {
    /// The app's client id.
    pub const CLIENT_ID: &str = "client_id";
    /// The app's client secret.
    pub const CLIENT_SECRET: &str = "client_secret";
    /// The access token, which lapses.
    pub const ACCESS_TOKEN: &str = "access_token";
    pub use super::captured::REFRESH_TOKEN;
}

/// What a provider's order book covers for an instrument class: levels per side
/// and ISO 10383 MIC venue codes; `None` where the vendor does not say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct BookScope {
    /// The levels a side holds.
    pub levels: Option<u16>,
    /// The venues the book joins, by MIC.
    pub venues: Option<&'static [&'static str]>,
}

/// A key tier's marker and the plan a key holds on it.
pub type Tier = (&'static str, fn() -> Plan);

/// What a source declares; one `static FACTS: Facts` per source file, built
/// from its consts.
pub struct Facts {
    /// The provider's interned id: its `taji_brokerage::ProviderId::wire` word.
    pub id: &'static str,
    /// What it reads, by class, product and span.
    pub reads: &'static [(InstrumentClass, DataProduct, Span)],
    /// Per class and product it reads, the optional columns of the product's
    /// rows it fills ([`taji_brokerage::read::fills_of`]), held to its decoders
    /// by [`assert_fills`].
    pub fills: &'static [(InstrumentClass, DataProduct, &'static [&'static str])],
    /// The words it honours that not every provider does.
    pub words: &'static [(DataProduct, Span, &'static str)],
    /// What it reads with no class.
    pub unclassed: &'static [(DataProduct, Span)],
    /// What it reads without `symbols`.
    pub market_wide: &'static [DataProduct],
    /// The fundamentals kinds it serves.
    pub kinds: &'static [FundamentalKind],
    /// The hotlists it scans.
    pub hotlists: &'static [Hotlist],
    /// The reads its details rows map.
    pub details_from: &'static [DataProduct],
    /// Whether its details rows are its own call's ([`Source::details`]),
    /// answered only at now, not mapped off its reads.
    pub own_details: bool,
    /// The sessions past the regular one it serves a class in (an equity's,
    /// an option's `Extended` bars), each with the products it serves there.
    pub sessions: &'static [(InstrumentClass, EquitySession, &'static [DataProduct])],
    /// Whether its `instrument` read takes `symbology` (`raw_symbol` where the
    /// ask names none), `futures` where it reads futures' `instrument`; `Err`
    /// says why not. `NONE`'s: a raw symbol, and a futures reader's
    /// `continuous`.
    pub symbology: fn(symbology: &str, futures: bool) -> Result<(), String>,
    /// The classes its `search` lists, naming no text.
    pub lists: &'static [InstrumentClass],
    /// The classes its `search` lists only off a symbol list (a `members` or
    /// `lists` word).
    pub lists_members: &'static [InstrumentClass],
    /// The classes its `search` finds nothing of by text.
    pub finds_none: &'static [InstrumentClass],
    /// The range products whose answer is kept as of its ask, never grown as
    /// a stored range: a capped answer, or series that share one key.
    pub unranged: &'static [DataProduct],
    /// What its mapper ([`Facts::rows`]) reads of a `product` body: the body
    /// itself by default, else the vendor's own answers the body carries.
    pub inputs: fn(product: DataProduct, body: &Value) -> Vec<Value>,
    /// Where it states a quarter's actual revenue, which the kernel's
    /// `earnings` join fills.
    pub revenue_actual: Stated,
    /// The raw formats its parser reads.
    pub formats: &'static [&'static str],
    /// Its gate's shared permits, at least 2; [`SOCKETS`] where the vendor documents no limit.
    pub permits: usize,
    /// How many symbols it streams of a product at once; absent is uncapped.
    pub capacity: &'static [(DataProduct, usize)],
    /// How many symbols of a class it streams of a product at once, over `capacity` for that class.
    pub class_capacity: &'static [(InstrumentClass, DataProduct, usize)],
    /// Its settings below the provider ([`SourceOption`]).
    pub options: &'static [SourceOption],
    /// Whether it bills per ask.
    pub metered: bool,
    /// Whether a read asks its grants first: a class or product they refuse
    /// is passed over unasked.
    pub grants_first: bool,
    /// Whether its terms bar keeping any of its content: no answer of it is
    /// pulled into the store.
    pub stores_none: bool,
    /// The plan a key holds on each tier its marker names.
    pub tiers: &'static [Tier],
    /// Whether it streams overnight.
    pub overnight_live: bool,
    /// The classes a key's plan decides.
    pub gated: &'static [InstrumentClass],
    /// How each live read of a class no plan gates streams: `Realtime` or
    /// `Delayed`. A read with no row streams real-time.
    pub live_access: &'static [(InstrumentClass, DataProduct, Access)],
    /// The products it answers only as they stand now.
    pub now_only: &'static [DataProduct],
    /// The products it streams on a plan no probe has learned.
    pub unknown_streams: &'static [DataProduct],
    /// The products its stream polls for rather than is pushed: ranked after
    /// every pushed one.
    pub polled: &'static [DataProduct],
    /// The live products of a class it serves as a conflated sample of the
    /// tape, never scaled to it: ranked after every whole pushed one, before
    /// a polled one.
    pub sampled: &'static [(InstrumentClass, DataProduct)],
    /// Seconds after its stamp a product's row is released: the hub holds this
    /// source's range of that product complete to the newest released stamp and
    /// asks it for nothing past it; another source's range of it is not held back.
    pub available: &'static [(DataProduct, i64)],
    /// Stored pages of one of `formats`, as the read's `Value`.
    pub parse: fn(format: &str, pages: &[Bytes], ask: &Unit, at_utc: i64) -> Result<Value, String>,
    /// One answer frame's typed rows of `product`; [`Rows::None`] where it maps none.
    /// The default maps a `constituents` frame's members ([`members`]) and nothing else.
    pub rows: fn(product: DataProduct, raw: &Value, seen: i64) -> Rows,
    /// Its bars format and that format's parser.
    pub bars: Option<(&'static str, BarsParse)>,
    /// Its bars table row; `None` stands in no bars table.
    pub bars_cap: Option<&'static ProviderCap>,
    /// Why a live ask of a product does not stream here, past what its
    /// reads and grants say.
    pub refuses: fn(product: DataProduct, ask: &Get) -> Option<String>,
    /// How far back a live `from` replays, in seconds; `None` checks no bound.
    pub replay_s: Option<i64>,
    /// The most symbols one [`Source::quotes_now`] call carries; 1, it reads
    /// no quote list and each symbol is quoted alone.
    pub quote_batch: usize,
    /// The feed words its rows name that serve late.
    pub delayed_feeds: &'static [&'static str],
    /// Whether its chain rows' `ts` is when the vendor's book stood, not when
    /// the row arrived.
    pub stamps_book: bool,
    /// How late its live rows arrive whatever its plan, in seconds: a poll's.
    /// `None`: its grants say.
    pub live_lag_s: Option<i64>,
    /// Whether it streams a spread as one instrument
    /// ([`Source::open_spread`]); else the hub composes the legs.
    pub streams_spreads: bool,
    /// What it is seated on.
    pub seat: Seat,
    /// Whether its data is off until its setting `data.<id>` is `true`.
    pub opt_in: bool,
    /// What its vendor's docs and specs offer, for `data/coverage`; `None`
    /// declares none.
    pub offer: Option<&'static offer::Offer>,
    /// Its part in the kernel's `economic` join; `None` takes none.
    pub releases: Option<releases::Role>,
    /// Whether a plugin's process serves it: a live-only stream, a Taji-held
    /// exit's, never rides it.
    pub process: bool,
    /// The depth book scope it states per instrument class.
    pub book: &'static [(InstrumentClass, BookScope)],
    /// The classes whose live `depth` it sends as order events
    /// ([`TickTx::order`]); the kernel builds their book.
    pub by_order: &'static [InstrumentClass],
    /// The core products a process source's rows derive from: its manifest's
    /// `[grants] reads` that a process can stream. Its live streams are as late
    /// as the latest of these, routed as its own reads are.
    pub derives_from: &'static [DataProduct],
}

/// What a source is seated on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seat {
    /// Nothing: seated at boot and at each unlock, listed after every provider holding a credential.
    Keyless,
    /// Nothing, and only when the kernel asks (`Hub::seat_asked`).
    Asked,
    /// Its own data key, sealed under its id. `anew`: its reads ask the vault for the key again,
    /// so its hub carries only while the key reads.
    Key {
        /// Whether its reads ask the vault for the key again.
        anew: bool,
    },
    /// A sign-in captured off the user's browser, sealed under its id and rotated by the host;
    /// carries as `Key { anew: true }`.
    Captured,
    /// The login a row of the venue under its id seals.
    Venue,
    /// The session the arm of the venue under its id holds ([`Source::in_session`]); boot and an
    /// unlock never seat it.
    Session,
}

impl Seat {
    /// Seated on no credential: [`Seat::Keyless`] or [`Seat::Asked`].
    #[must_use]
    pub const fn keyless(self) -> bool {
        matches!(self, Self::Keyless | Self::Asked)
    }

    /// Seated on a record sealed under its own id: a key or a captured sign-in.
    #[must_use]
    pub const fn record(self) -> bool {
        matches!(self, Self::Key { .. } | Self::Captured)
    }

    /// Whether its reads ask the vault for the record again.
    #[must_use]
    pub const fn anew(self) -> bool {
        matches!(self, Self::Key { anew: true } | Self::Captured)
    }
}

impl Facts {
    /// Declares nothing; every `FACTS` literal ends `..Facts::NONE`.
    pub const NONE: Facts = Facts {
        id: "",
        reads: &[],
        fills: &[],
        words: &[],
        unclassed: &[],
        market_wide: &[],
        kinds: &[],
        hotlists: &[],
        details_from: &[],
        own_details: false,
        sessions: &[],
        symbology: |symbology, futures| match symbology {
            "raw_symbol" => Ok(()),
            "continuous" if futures => Ok(()),
            _ => Err(format!("does not take symbology {symbology}")),
        },
        lists: &[],
        lists_members: &[],
        finds_none: &[],
        unranged: &[],
        inputs: |_, body| vec![body.clone()],
        revenue_actual: Stated::Row,
        formats: &[],
        permits: SOCKETS,
        capacity: &[],
        class_capacity: &[],
        options: &[],
        metered: false,
        grants_first: false,
        stores_none: false,
        tiers: &[],
        overnight_live: false,
        gated: &[],
        live_access: &[],
        derives_from: &[],
        now_only: &[],
        unknown_streams: &[],
        polled: &[],
        sampled: &[],
        available: &[],
        parse: |format, _, _, _| Err(format!("{format} is not parsed")),
        rows: |product, raw, _| match product {
            DataProduct::Constituents => members(raw),
            _ => Rows::None,
        },
        bars: None,
        bars_cap: None,
        refuses: |_, _| None,
        replay_s: None,
        quote_batch: 1,
        delayed_feeds: &[],
        stamps_book: false,
        live_lag_s: None,
        streams_spreads: false,
        seat: Seat::Keyless,
        opt_in: false,
        offer: None,
        releases: None,
        process: false,
        book: &[],
        by_order: &[],
    };
}

/// A source's maker: the kernel builds a fresh one for each hub it boots.
pub type Make = Arc<dyn Fn() -> Arc<dyn Source> + Send + Sync>;

/// Stored bar pages of a format, as `pulled` asked them.
pub type BarsParse =
    fn(format: &str, pages: &[Bytes], item: &Subject, pulled: Pulled) -> Result<Vec<OHLCV>, String>;

/// A row type a [`Rows`] carries.
pub trait Row: Sized {
    /// `rows`' own, else none.
    fn of(rows: Rows) -> Vec<Self>;
}

macro_rules! rows {
    ($($kind:ident($row:path)),* $(,)?) => {
        /// One answer frame's typed rows, by product.
        pub enum Rows {
            /// No rows.
            None,
            $(#[doc = concat!("The `", stringify!($kind), "` rows.")] $kind(Vec<$row>),)*
        }
        $(impl Row for $row {
            fn of(rows: Rows) -> Vec<Self> {
                match rows {
                    Rows::$kind(rows) => rows,
                    Rows::None => Vec::new(),
                    _ => {
                        log::error!("hub: rows of another product read as {}", stringify!($kind));
                        Vec::new()
                    }
                }
            }
        })*
    };
}

rows! {
    Instrument(reference::instrument::Row),
    Search(reference::search::Row),
    Details(reference::details::Row),
    Fundamentals(reference::fundamentals::Row),
    News(reference::news::Row),
    Ipos(reference::ipos::Row),
    CorporateActions(reference::corporate_actions::Row),
    Earnings(reference::earnings::Row),
    Screener(reference::screener::Row),
    Statistics(reference::statistics::Row),
    Imbalance(reference::imbalance::Row),
    Status(reference::status::Row),
    Depth(reference::depth::Row),
    IndexDaily(reference::index_daily::Row),
    Filings(reference::filings::Row),
    FilingSections(reference::filing_sections::Row),
    InsiderTrades(reference::insider_trades::Row),
    Holdings(reference::holdings::Row),
    OwnershipStakes(reference::ownership_stakes::Row),
    ExecutiveComp(reference::executive_comp::Row),
    Constituents(reference::constituents::Row),
}

/// What a member source states of one member: the rest of a
/// `constituents` row is the kernel's join, so any other field is not read.
#[derive(serde::Deserialize)]
struct Member {
    symbol: String,
    name: Option<String>,
    weight: Option<Decimal>,
    knowable_utc: i64,
}

/// `raw["rows"]`, a member source's members, as `constituents` rows; a row
/// without a symbol or its instant is dropped.
fn members(raw: &Value) -> Rows {
    let member = |row: &Value| serde_json::from_value::<Member>(row.clone()).ok();
    Rows::Constituents(
        (raw["rows"].as_array().into_iter().flatten())
            .filter_map(member)
            .map(|m| reference::constituents::Row {
                symbol: m.symbol,
                name: m.name,
                weight: m.weight,
                knowable_utc: m.knowable_utc,
                ..reference::constituents::Row::default()
            })
            .collect(),
    )
}

/// What a seat files with the hub: its REST client and its stream, and
/// whether the credential is the one seated before.
pub struct Seated {
    /// Its REST client.
    pub history: Option<Arc<dyn HistoricalData>>,
    /// Its stream.
    pub live: Option<Arc<dyn LiveStream>>,
    /// Whether the credential is the one seated before.
    pub kept: bool,
}

/// What the store's catalog records of a vendor's bars
/// ([`Source::catalogued`]).
#[derive(Debug, Default)]
pub struct Catalogued {
    /// The vendor's dataset they are bought from.
    pub dataset: Option<String>,
    /// The tier their price came off.
    pub tier: Option<String>,
}

/// Where a provider states a figure the kernel's `earnings` join fills
/// ([`Facts::revenue_actual`]), each read apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stated {
    /// Its own earnings rows.
    Row,
    /// Its quarterly income statements.
    Statement,
    /// Its filings' income statements, asked only for the quarters the
    /// join's rows take ([`read::PERIODS_FROM`]).
    Filings,
}

/// Each class's grant; a `None` class keeps its prior.
pub type Plan = BTreeMap<InstrumentClass, Option<ClassGrant>>;

/// A quote ask's words.
pub type Words = BTreeMap<String, String>;

/// An account row as a source reads it: the venue's own number is never
/// here, only its last four and its hash.
#[derive(Clone, Copy)]
pub struct AccountRow<'a> {
    /// The row's id.
    pub id: &'a str,
    /// Its `Venue::wire` word.
    pub venue: &'a str,
    /// The environment the row is in.
    pub env: Env,
    /// The last four of its number.
    pub tail: &'a str,
    /// The hash of its number.
    pub hash: &'a str,
    /// The kind the venue calls it.
    pub kind: &'a str,
    /// The record its login is admitted from.
    pub record: &'a str,
}

/// Why a source serves nothing now ([`Source::down`]): who acts, and the source's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Downed {
    /// Who acts.
    pub state: DownState,
    /// Why, in the source's words.
    pub reason: String,
}

/// A setting below a provider, stored as `data.<id>.<key>` ([`Source::option`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceOption {
    /// Its key.
    pub key: &'static str,
    /// Its name to the person.
    pub label: &'static str,
    /// What it adds, in one line.
    pub caption: &'static str,
    /// The products only it serves.
    pub products: &'static [(InstrumentClass, DataProduct)],
}

/// How an option that is on fares ([`Source::option_state`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OptionState {
    /// It cannot serve, and who acts.
    Down(Downed),
    /// It serves; a health sentence.
    Note(String),
}

/// Who acts on a [`Downed`] source: nobody yet, the person signing in, the source on its own, or the person reopening.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownState {
    /// It is starting.
    Starting,
    /// It waits for the person's sign-in.
    SignIn,
    /// It tries again on its own.
    Retrying,
    /// It waits for a reopen or a restart.
    Stopped,
}

impl DownState {
    /// Its wire word.
    #[must_use]
    pub fn wire(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::SignIn => "sign_in",
            Self::Retrying => "retrying",
            Self::Stopped => "stopped",
        }
    }
}

/// One data vendor's side of the hub: what it declares ([`Facts`]), what it seats and reads.
#[async_trait::async_trait]
pub trait Source: Any + Send + Sync {
    /// What the source declares: its id, its reads, its hosts.
    fn facts(&self) -> &'static Facts;

    /// Build or drop the client and stream for what `cx` says is linked now;
    /// `None` when unlinked, the streams it held ended. `Some` with neither
    /// half serves reads alone. Runs inside the hub's runtime.
    fn seat(&self, cx: &Cx) -> Option<Seated>;

    /// The plan the seated credential grants, asked of the vendor; the hub
    /// seats and persists it. `None`: the vendor did not answer; the hub
    /// seats nothing and the learned refusals stand.
    async fn probe(&self, cx: &Cx) -> Option<Plan>;

    /// The plan this source knows without the network, which the hub seats
    /// synchronously: as its seat is filed, before [`Source::probe`] lands,
    /// and at each vault unlock it stays seated across, where a flow off the
    /// hub (a re-detect) may have changed it. Only such a source implements
    /// it; `None` keeps the grants held.
    fn replan(&self, _cx: &Cx) -> Option<Plan> {
        None
    }

    /// The history client where the seat filed none, built on the first ask
    /// (may block); the hub files an `Ok` in `rest`. Runs inside the hub's
    /// runtime, so it may spawn on or block on `Handle::current()`.
    fn history(&self, _cx: &Cx) -> Result<Arc<dyn HistoricalData>, VendorError> {
        Err(VendorError::NoStoredCredentials)
    }

    /// A bars refusal in the hub's words.
    fn error(&self, _item: &Subject, e: BrokerageError) -> VendorError {
        vendor_error(e)
    }

    /// The hosts its credential may reach; empty, only the login of the venue it is seated on is admitted, toward none.
    fn hosts(&self) -> Vec<String> {
        Vec::new()
    }

    /// The fields of its credential its login may read as values, for a flow
    /// no marker can express; empty by default.
    fn reveals(&self) -> &'static [&'static str] {
        &[]
    }

    /// Whether its record is a sign-in captured off the user's own browser
    /// session, a `{key: refresh token, secret: device token}` pair the host
    /// admits and keeps rotated, rather than a data key.
    fn captured(&self) -> bool {
        self.facts().seat == Seat::Captured
    }

    /// A [`Seat::Session`] source: whether its venue's arm holds a session now.
    fn in_session(&self, _cx: &Cx) -> bool {
        false
    }

    /// The vendor's verdict on `login`'s key or captured sign-in before it is
    /// sealed and the plan it grants, no plan where the probe after the seat
    /// learns it; `None` where this source checks no key so. What it probed
    /// through is kept for the next [`Source::seat`] on that login.
    async fn check(&self, _login: &Login) -> Option<(KeyVerdict, Option<Plan>)> {
        None
    }

    /// `item`'s quotes now: the book and the last print, either absent.
    async fn quote(
        &self,
        _cx: &Cx,
        _item: &Subject,
        _words: &Words,
        _now: i64,
    ) -> Result<Pair, VendorError> {
        Err(VendorError::NoSource(format!(
            "{} has no hub quote",
            self.facts().id
        )))
    }

    /// `items`' quotes now off one vendor call, each of `class`; a symbol the
    /// vendor holds none for is left out.
    async fn quotes_now(
        &self,
        _cx: &Cx,
        class: InstrumentClass,
        _items: &[Subject],
        _now: i64,
    ) -> Result<Vec<(Subject, Result<Pair, ReadError>)>, VendorError> {
        Err(VendorError::NoSource(format!(
            "{} reads no {} quote list",
            self.facts().id,
            class.wire()
        )))
    }

    /// Each leg's quote onto its row, and the feed that answered where the
    /// vendor names one.
    async fn quote_legs(
        &self,
        _cx: &Cx,
        _rows: &mut [ChainRow],
    ) -> Result<Option<&'static str>, VendorError> {
        Err(VendorError::NoSource(format!(
            "{} prices no option legs",
            self.facts().id
        )))
    }

    /// Today's forming daily bar of `item`, the session of which opened at `open`.
    async fn forming_day(
        &self,
        _cx: &Cx,
        _item: &Subject,
        _open: i64,
    ) -> Result<Option<Day>, VendorError> {
        Err(VendorError::NoSource(format!(
            "{} has no forming day",
            self.facts().id
        )))
    }

    /// Answers one ask with the vendor's rows as JSON.
    async fn read(&self, cx: &Cx, ask: &Unit) -> Result<Value, VendorError>;

    /// What [`Source::read`] of `ask` would cost, as the vendor quotes it;
    /// zero where it bills nothing per ask.
    async fn cost(&self, _cx: &Cx, _ask: &Unit) -> Result<Decimal, VendorError> {
        Ok(Decimal::ZERO)
    }

    /// What `raw`, `ask`'s answer, cost where a quote can miss what was
    /// bought; zero otherwise.
    async fn billed(&self, _cx: &Cx, _ask: &Unit, _raw: &Raw) -> Result<Decimal, VendorError> {
        Ok(Decimal::ZERO)
    }

    /// What the store's catalog records of `class` bars pulled at
    /// `timeframe`.
    fn catalogued(&self, _cx: &Cx, _class: InstrumentClass, _timeframe: Timeframe) -> Catalogued {
        Catalogued::default()
    }

    /// `item`'s details rows off the vendor now, known at `now`, for a source
    /// that reads them by its own call rather than off its reads' rows; `Err`
    /// names why.
    async fn details(
        &self,
        _cx: &Cx,
        item: &Subject,
        _now: i64,
    ) -> Result<Vec<reference::details::Row>, String> {
        Err(format!("{} reads no details of {item}", self.facts().id))
    }

    /// Its details rows off `answered`, each `(product, body)` of its
    /// [`Facts::details_from`], known from `seen`, where its mapper reads
    /// them at once; `None` maps each body through [`Facts::rows`].
    fn details_rows(
        &self,
        _answered: &[(DataProduct, Value)],
        _seen: i64,
    ) -> Option<Vec<reference::details::Row>> {
        None
    }

    /// `ask`'s answer before it is parsed, as the vendor sent it; `None` where the source keeps none.
    async fn raw_read(&self, _cx: &Cx, _ask: &Unit) -> Option<Result<Raw, VendorError>> {
        None
    }

    /// Opens `ask`'s stream onto `tx` until the returned handle is aborted; `NoSource` where it streams none.
    fn open_ticks(&self, _cx: &Cx, ask: &TickAsk, _tx: TickTx) -> Result<AbortHandle, VendorError> {
        Err(VendorError::NoSource(ask.product.wire().to_string()))
    }

    /// Why it publishes no `ask` now; `None` while it does or keeps no hours.
    fn shut(&self, _cx: &Cx, _ask: &TickAsk) -> Option<String> {
        None
    }

    /// `legs` streamed as the one spread `ask` names, the vendor's own net
    /// onto `tx`, `native` cleared where it composes the legs after all.
    /// `NoSource` where it streams no such spread: the hub composes it.
    fn open_spread(
        &self,
        _cx: &Cx,
        ask: &TickAsk,
        _legs: &[taji_brokerage::intent::Leg],
        _tx: TickTx,
        _native: Native,
    ) -> Result<AbortHandle, VendorError> {
        Err(VendorError::NoSource(format!(
            "{} streams no spread {}",
            self.facts().id,
            ask.asked
        )))
    }

    /// The seated stream's login and what it spends now.
    fn stream_spend(&self) -> Option<(String, Spend)> {
        None
    }

    /// The window's first chart drew: work a source holds until then starts
    /// here, off the caller's thread.
    fn painted(&self, _cx: &Cx) {}

    /// What a `/fetch` of `ask` downloads, as the vendor states its size: the
    /// dry run's quote for a free read whose weight is bytes, not price.
    async fn download_quote(&self, _cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
        Err(VendorError::NoSource(format!(
            "{} quotes no download of {}",
            self.facts().id,
            ask.product.wire()
        )))
    }

    /// Each login it holds and what each spends now, as
    /// `/read/link/rate_limits` lists them.
    fn rate_limits(&self) -> Vec<(String, Vec<Spend>)> {
        Vec::new()
    }

    /// Whether the seated sign-in was refused as spent: only a new link
    /// repairs it.
    fn expired(&self) -> bool {
        false
    }

    /// Whether a refresh of the seated sign-in answered a new refresh token.
    fn rotated(&self) -> bool {
        false
    }

    /// The tier word of the held key, off each class's grant, as `link.data.<id>.tier` reads it; `None` where the source names none.
    fn link_tier(
        &self,
        _access: &dyn Fn(InstrumentClass) -> Option<Access>,
    ) -> Option<&'static str> {
        None
    }

    /// Why it serves nothing now, and who acts; routing passes it over unpinned.
    fn down(&self) -> Option<Downed> {
        None
    }

    /// Whether it can start again where `down` says why ([`Source::reopen`]).
    fn reopens(&self) -> bool {
        false
    }

    /// It starts again where `down` says why, as `POST /verb/link/data/reopen` asks; only where it
    /// [`Source::reopens`].
    fn reopen(&self) {}

    /// Whether the hub reads it now: `on` while it is seated and its data is not off. Told at each
    /// seat and unseat and each time its data is switched, a repeat included; called under the
    /// hub's seating lock, so it only sets a flag, spawns or aborts.
    fn switch(&self, _cx: &Cx, _on: bool) {}

    /// Whether its option `key` ([`Facts::options`]) is on, told as [`Source::switch`] is.
    fn option(&self, _cx: &Cx, _key: &str, _on: bool) {}

    /// How its option `key` fares while on; `None` where it says nothing.
    fn option_state(&self, _key: &str) -> Option<OptionState> {
        None
    }

    /// Whether it keeps a sign-in for its option `key`, which [`Source::option_sign_out`] forgets.
    fn option_signed_in(&self, _key: &str) -> bool {
        false
    }

    /// It forgets the sign-in its option `key` keeps, as `POST /verb/link/data/sign_out` asks once
    /// the option is off.
    async fn option_sign_out(&self, _key: &str) -> Result<(), VendorError> {
        Err(VendorError::NoSource(format!(
            "{} does not sign out",
            self.facts().id
        )))
    }
}

/// A plugin buying data inside one of its verb calls on a desk: its id, the
/// budget you set for it, and the call's desk, which each pull of the buy names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Buyer {
    /// The plugin's id.
    pub plugin: String,
    /// Its data budget: what its pulls may cost in all.
    pub ceiling: Decimal,
    /// The desk its call is bound to.
    pub desk: String,
}

/// A source's and a venue arm's doors into the kernel for one provider, on
/// [`Cx::hub`]: its gate, its grants, the kernel's runtime and its logins; a
/// dropped host, or a verb's door, answers nothing linked.
impl Cx {
    /// The doors into the kernel for provider `id`, on `host` and its `runtime`.
    #[must_use]
    pub fn hub(host: Weak<dyn Host>, runtime: tokio::runtime::Handle, id: &str) -> Self {
        Self {
            id: id.into(),
            post: None,
            hub: Some((host, runtime)),
            buyer: None,
        }
    }

    /// This door on a plugin's buy: what it pulls names `buyer`.
    #[must_use]
    pub fn buying(self, buyer: Option<Buyer>) -> Self {
        Self { buyer, ..self }
    }

    /// The kernel behind it, opaque here; `None` once it is gone.
    #[must_use]
    pub fn native(&self) -> Option<Arc<dyn Any + Send + Sync>> {
        Some(self.host()?)
    }

    /// Private: a `Host` answers on any id it is handed.
    fn host(&self) -> Option<Arc<dyn Host>> {
        self.hub.as_ref()?.0.upgrade()
    }

    /// The hub's runtime; on a verb's door, the caller's.
    fn runtime(&self) -> tokio::runtime::Handle {
        (self.hub.as_ref()).map_or_else(tokio::runtime::Handle::current, |(_, rt)| rt.clone())
    }

    fn live(&self) -> Result<Arc<dyn Host>, VendorError> {
        self.host()
            .ok_or_else(|| VendorError::NoSource(format!("{}: the hub is gone", self.id)))
    }

    /// `fut` through this provider's gate.
    ///
    /// # Errors
    /// The gate's `RateLimited`, else `fut`'s own.
    pub async fn call<T>(
        &self,
        fut: impl Future<Output = Result<T, VendorError>>,
    ) -> Result<T, VendorError> {
        self.live()?.gate(&self.id)?.call(fut).await
    }

    /// What this provider's grants say of `class` (and `product`).
    #[must_use]
    pub fn access(&self, class: InstrumentClass, product: Option<DataProduct>) -> Option<Access> {
        self.host()?.access(&self.id, class, product)
    }

    /// `plan` seated as this provider's grants, its learned refusals cleared;
    /// nothing once the hub is gone.
    pub fn seat_grants(&self, plan: Plan) {
        if let Some(host) = self.host() {
            host.seat_grants(&self.id, plan);
        }
    }

    /// This provider's plan forgotten, so a new key's is unknown until its
    /// probe lands; nothing once the hub is gone.
    pub fn forget_grants(&self) {
        if let Some(host) = self.host() {
            host.forget_grants(&self.id);
        }
    }

    /// Why this provider's grants refuse `class` `product` at `span`; nothing
    /// once the hub is gone.
    #[must_use]
    pub fn why_not(
        &self,
        class: InstrumentClass,
        product: DataProduct,
        span: Span,
    ) -> Option<String> {
        self.host()?.why_not(&self.id, class, product, span)
    }

    /// Every open wire and tick upstream on this provider lapsed with `why`;
    /// nothing once the hub is gone.
    pub fn lapse(&self, why: &str) {
        if let Some(host) = self.host() {
            host.lapse(&self.id, why);
        }
    }

    /// This provider's `down` changed ([`Source::down`]); nothing once the hub
    /// is gone. Never called inside [`Source::switch`].
    pub fn moved(&self) {
        if let Some(host) = self.host() {
            host.moved(&self.id);
        }
    }

    /// `task` on the hub's runtime.
    pub fn spawn(&self, task: impl Future<Output = ()> + Send + 'static) -> AbortHandle {
        self.runtime().spawn(task).abort_handle()
    }

    /// `client` kept warm while it lives, each warm a bulk call through this
    /// provider's gate.
    pub fn keep_warm<C, F, Fut>(&self, client: &Arc<C>, every: Duration, warm: F)
    where
        C: ?Sized + Send + Sync + 'static,
        F: Fn(Arc<C>) -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        if let Some(host) = self.host() {
            host.keep_warm(&self.id, every, weak_warm(client, warm));
        }
    }

    /// `client` warmed now and every `every` while it lives, on the hub's
    /// runtime and off this provider's gate: a venue arm's, whose warm must
    /// not queue behind bulk data reads.
    pub fn keep_arm_warm<C, F, Fut>(&self, client: &Arc<C>, every: Duration, warm: F)
    where
        C: ?Sized + Send + Sync + 'static,
        F: Fn(Arc<C>) -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let _ = warm_while(&self.runtime(), every, weak_warm(client, warm));
    }

    /// This provider's login as the hub admitted it: `None` its data key's,
    /// `Some(env)` its venue's pair of that env; nothing while none is, or
    /// once the hub is gone.
    #[must_use]
    pub fn login(&self, env: Option<Env>) -> Option<Login> {
        self.host()?.login(&self.id, env)
    }

    /// Whether the vault reads this provider's data key, or the sign-in sealed
    /// under its id, now, the key dropped unread: what asks this anew refuses
    /// once the vault locks in place, though the login's values stay in the
    /// table.
    ///
    /// # Errors
    /// `NoStoredCredentials` while it does not, or once the hub is gone.
    pub fn stored(&self) -> Result<(), VendorError> {
        (self.host())
            .ok_or(VendorError::NoStoredCredentials)?
            .stored(&self.id)
    }

    /// The instant the hub's clock reads; the system clock once the hub is
    /// gone.
    #[must_use]
    pub fn wall(&self) -> i64 {
        self.host().map_or_else(
            || taji_brokerage::clock::now().as_second(),
            |host| host.wall(&self.id),
        )
    }

    /// This provider's Python worker, confined to `ask`; `None` where the
    /// kernel has no Python, or once the hub is gone.
    #[must_use]
    pub fn worker(&self, ask: WorkerAsk) -> Option<taji_python::Worker> {
        self.host()?.worker(&self.id, ask)
    }

    /// This provider's own directory, `<state dir>/plugins/<id>`; `None`
    /// where the kernel has no state dir, or once the hub is gone.
    #[must_use]
    pub fn home(&self) -> Option<PathBuf> {
        self.host()?.home(&self.id)
    }

    /// The stored span `(from, to)` of this provider's series `key`; nothing
    /// once the hub is gone.
    #[must_use]
    pub fn range(&self, key: &ProductKey) -> Option<(i64, i64)> {
        self.host()?.range(&self.id, key)
    }

    /// This provider's held rows of `key` over `[from, to)`.
    ///
    /// # Errors
    /// The store's words, or the hub's gone.
    pub fn load(&self, key: &ProductKey, from: i64, to: i64) -> Result<Vec<(i64, String)>, String> {
        self.door()?.load(&self.id, key, from, to)
    }

    /// `rows` joined to this provider's series `key`, its span grown by
    /// `span`.
    ///
    /// # Errors
    /// The store's words, the write unqueued, or the hub's gone.
    pub fn write(
        &self,
        key: &ProductKey,
        rows: &[(i64, String)],
        span: (i64, i64),
        fetched_at_utc: i64,
    ) -> Result<(), String> {
        self.door()?
            .write(&self.id, key, rows, span, fetched_at_utc)
    }

    /// [`Self::write`] of `rows` that are new events, a plugin's push: none
    /// restates a held row.
    ///
    /// # Errors
    /// The store's words, the write unqueued, or the hub's gone.
    pub fn extend(
        &self,
        key: &ProductKey,
        rows: &[(i64, String)],
        span: (i64, i64),
        fetched_at_utc: i64,
    ) -> Result<(), String> {
        self.door()?
            .extend(&self.id, key, rows, span, fetched_at_utc)
    }

    /// The newest stored answer of this provider to `ask` fetched at or
    /// before `at`; nothing once the hub is gone.
    #[must_use]
    pub fn newest(&self, ask: &Unit, at: i64) -> Option<(i64, Value)> {
        self.host()?.newest(&self.id, ask, at)
    }

    /// The newest stored answer of this provider to each now ask of `ask`'s
    /// series; none once the hub is gone.
    #[must_use]
    pub fn newest_each(&self, ask: &Unit) -> Vec<Value> {
        self.host()
            .map(|host| host.newest_each(&self.id, ask))
            .unwrap_or_default()
    }

    /// Whether this provider's now answer of `product` fetched at `fetched`
    /// still answers at `now`; never once the hub is gone.
    #[must_use]
    pub fn reusable(&self, product: DataProduct, fetched: i64, now: i64) -> bool {
        self.host()
            .is_some_and(|host| host.reusable(&self.id, product, fetched, now))
    }

    /// The rows of this provider's `product` histories no ask narrowed whose
    /// text holds any of `needles`.
    ///
    /// # Errors
    /// The store's words, or the hub's gone.
    pub fn rows_holding(
        &self,
        product: DataProduct,
        needles: &[String],
    ) -> Result<Vec<String>, String> {
        self.door()?.rows_holding(&self.id, product, needles)
    }

    /// The symbol of each of `cusips` a listed equity has.
    ///
    /// # Errors
    /// The store's words, or the hub's gone.
    pub fn listed_symbols(
        &self,
        cusips: HashSet<String>,
    ) -> Result<HashMap<String, String>, String> {
        self.door()?.listed_symbols(&self.id, cusips)
    }

    /// The sector the listings state of each of `symbols`.
    ///
    /// # Errors
    /// The store's words, or the hub's gone.
    pub fn listed_sectors(
        &self,
        symbols: HashSet<String>,
    ) -> Result<HashMap<String, String>, String> {
        self.door()?.listed_sectors(&self.id, symbols)
    }

    /// The CUSIP of `symbol`, a listed equity.
    ///
    /// # Errors
    /// The store's words, or the hub's gone.
    pub fn listed_cusip(&self, symbol: &str) -> Result<Option<String>, String> {
        self.door()?.listed_cusip(&self.id, symbol)
    }

    /// `class`'s listings `search` finds, the first `limit`; none once the hub is gone.
    pub fn listed(&self, class: InstrumentClass, search: &str, limit: usize) -> Vec<Value> {
        self.door()
            .map_or_else(|_| Vec::new(), |door| door.listed(class, search, limit))
    }

    /// `row` as a chain frame on this provider, its IV and greeks at the store's places.
    pub fn chain_frame(&self, row: ChainRow, ts: i64) -> Option<TickEvent> {
        self.host()?.chain_frame(&self.id, row, ts)
    }

    /// SEC's Form 13F sets as the store holds them.
    ///
    /// # Errors
    /// `NoSource` where the kernel holds none, or once the hub is gone.
    pub fn sets(&self) -> Result<Box<dyn holdings::Sets>, VendorError> {
        self.live()?.sets(&self.id, self.buyer.as_ref())
    }

    /// The `tier` word of this provider's link marker; `None` where the host
    /// keeps none, or once the hub is gone.
    #[must_use]
    pub fn tier(&self) -> Option<String> {
        self.host()?.tier(&self.id)
    }

    /// When this provider's held roster was read.
    ///
    /// # Errors
    /// `NoSource` where the host holds no roster, or once the hub is gone;
    /// else the store's words.
    pub fn roster_read_at(&self) -> Result<Option<i64>, VendorError> {
        self.live()?.roster_read_at(&self.id)
    }

    /// This provider's roster row for `symbol`, off `pulled` else the held
    /// roster.
    ///
    /// # Errors
    /// As [`Self::roster_read_at`].
    pub fn roster_row(
        &self,
        pulled: Option<&[Value]>,
        symbol: &str,
    ) -> Result<Option<Value>, VendorError> {
        self.live()?.roster_row(&self.id, pulled, symbol)
    }

    /// This provider's roster rows `search` finds, the first `limit`.
    ///
    /// # Errors
    /// As [`Self::roster_read_at`].
    pub fn roster_found(
        &self,
        pulled: Option<&[Value]>,
        search: &str,
        limit: usize,
    ) -> Result<Vec<Value>, VendorError> {
        self.live()?.roster_found(&self.id, pulled, search, limit)
    }

    /// This provider's tradable roster rows.
    ///
    /// # Errors
    /// As [`Self::roster_read_at`].
    pub fn roster_tradable(&self, pulled: Option<&[Value]>) -> Result<Vec<Value>, VendorError> {
        self.live()?.roster_tradable(&self.id, pulled)
    }

    /// `ask` off this provider through the host's store-first read, its pull
    /// logged.
    ///
    /// # Errors
    /// `NoSource` where the host serves none, or once the hub is gone; else
    /// the read's.
    pub async fn serve(&self, ask: &Unit) -> Result<Value, VendorError> {
        self.live()?.serve(&self.id, ask).await
    }

    /// `legs`' quotes on this provider composed into their spread's onto `tx`
    /// until a leg ends them; nothing once the hub is gone.
    pub async fn composed(&self, legs: Vec<taji_brokerage::intent::Leg>, tx: TickTx) {
        if let Ok(host) = self.live() {
            host.composed(&self.id, legs, tx).await;
        }
    }

    /// `instrument`'s facts, its vendor half off this provider's `instrument`
    /// read; Taji's table alone once the hub is gone.
    pub async fn instrument_facts(
        &self,
        instrument: &taji_brokerage::intent::Instrument,
    ) -> taji_brokerage::facts::Facts {
        match self.live() {
            Ok(host) => host.instrument_facts(&self.id, instrument).await,
            Err(_) => chain::stated(Some(instrument), Default::default()),
        }
    }

    /// [`Self::live`] in a store door's words.
    fn door(&self) -> Result<Arc<dyn Host>, String> {
        self.live().map_err(|e| e.to_string())
    }
}

/// What a source's worker may reach: its proxy's hosts, and its environment beside the host's own.
pub struct WorkerAsk {
    /// The hosts its proxy reaches.
    pub hosts: &'static [&'static str],
    /// Its environment, beside the host's own.
    pub env: Vec<(String, String)>,
}

/// The kernel's side of a [`Cx`], each call naming the provider by its id.
/// The hub implements it; a plugin never does.
pub trait Host: Any + Send + Sync {
    /// `id`'s vendor gate.
    ///
    /// # Errors
    /// `NoSource` where `id` has none.
    fn gate(&self, id: &str) -> Result<Arc<Gate>, VendorError>;
    /// What `id`'s grants say of `class` (and `product`).
    fn access(
        &self,
        id: &str,
        class: InstrumentClass,
        product: Option<DataProduct>,
    ) -> Option<Access>;
    /// `plan` seated as `id`'s grants, its learned refusals cleared.
    fn seat_grants(&self, id: &str, plan: Plan);
    /// `id`'s plan forgotten, so a new key's is unknown until its probe lands.
    fn forget_grants(&self, id: &str);
    /// Why `id`'s grants refuse `class` `product` at `span`.
    fn why_not(
        &self,
        id: &str,
        class: InstrumentClass,
        product: DataProduct,
        span: Span,
    ) -> Option<String>;
    /// Every open wire and tick upstream on `id` lapsed with `why`.
    fn lapse(&self, id: &str, why: &str);
    /// `id`'s `down` changed; a host that frames none ignores it.
    fn moved(&self, _id: &str) {}
    /// `warm` run now and every `every` until it answers `None`, each a bulk
    /// call through `id`'s gate.
    fn keep_warm(&self, id: &str, every: Duration, warm: Warm);
    /// `id`'s login as the hub admitted it: `None` its data key's, `Some(env)` its venue's pair of that env.
    fn login(&self, id: &str, env: Option<Env>) -> Option<Login>;
    /// Whether the vault reads `id`'s data key now; a host with no vault
    /// reads none.
    ///
    /// # Errors
    /// `NoStoredCredentials` while it does not.
    fn stored(&self, _id: &str) -> Result<(), VendorError> {
        Err(VendorError::NoStoredCredentials)
    }
    /// The instant `id`'s hub reads on its clock; a host with none reads the
    /// system's.
    fn wall(&self, _id: &str) -> i64 {
        taji_brokerage::clock::now().as_second()
    }
    /// `id`'s worker, one a provider, started confined to `ask` at its first call.
    fn worker(&self, _id: &str, _ask: WorkerAsk) -> Option<taji_python::Worker> {
        None
    }
    /// `id`'s own directory under the state dir; a host with none has none.
    fn home(&self, _id: &str) -> Option<PathBuf> {
        None
    }
    /// The store doors ([`Cx::range`] to [`Cx::sets`]), each on `id`'s own
    /// series whatever provider a key names; a host with no store holds
    /// nothing.
    fn range(&self, _id: &str, _key: &ProductKey) -> Option<(i64, i64)> {
        None
    }
    /// `id`'s held rows of `key` over `[from, to)`.
    fn load(
        &self,
        _id: &str,
        _key: &ProductKey,
        _from: i64,
        _to: i64,
    ) -> Result<Vec<(i64, String)>, String> {
        Err(NO_STORE.into())
    }
    /// `rows` joined to `id`'s series `key`, its span grown by `span`.
    fn write(
        &self,
        _id: &str,
        _key: &ProductKey,
        _rows: &[(i64, String)],
        _span: (i64, i64),
        _fetched_at_utc: i64,
    ) -> Result<(), String> {
        Err(NO_STORE.into())
    }
    /// [`Self::write`] of `rows` that are new events, a plugin's push: none
    /// restates a held row.
    fn extend(
        &self,
        _id: &str,
        _key: &ProductKey,
        _rows: &[(i64, String)],
        _span: (i64, i64),
        _fetched_at_utc: i64,
    ) -> Result<(), String> {
        Err(NO_STORE.into())
    }
    /// The newest stored answer of `id` to `ask` fetched at or before `at`.
    fn newest(&self, _id: &str, _ask: &Unit, _at: i64) -> Option<(i64, Value)> {
        None
    }
    /// The newest stored answer of `id` to each now ask of `ask`'s series.
    fn newest_each(&self, _id: &str, _ask: &Unit) -> Vec<Value> {
        Vec::new()
    }
    /// Whether `id`'s now answer of `product` fetched at `fetched` still answers at `now`.
    fn reusable(&self, _id: &str, _product: DataProduct, _fetched: i64, _now: i64) -> bool {
        false
    }
    /// The rows of `id`'s `product` histories no ask narrowed whose text holds any of `needles`.
    fn rows_holding(
        &self,
        _id: &str,
        _product: DataProduct,
        _needles: &[String],
    ) -> Result<Vec<String>, String> {
        Err(NO_STORE.into())
    }
    /// The symbol of each of `cusips` a listed equity has.
    fn listed_symbols(
        &self,
        _id: &str,
        _cusips: HashSet<String>,
    ) -> Result<HashMap<String, String>, String> {
        Err(NO_STORE.into())
    }
    /// The sector the listings state of each of `symbols`.
    fn listed_sectors(
        &self,
        _id: &str,
        _symbols: HashSet<String>,
    ) -> Result<HashMap<String, String>, String> {
        Err(NO_STORE.into())
    }
    /// The CUSIP of `symbol`, a listed equity.
    fn listed_cusip(&self, _id: &str, _symbol: &str) -> Result<Option<String>, String> {
        Err(NO_STORE.into())
    }
    /// `class`'s listings `search` finds, the first `limit`.
    fn listed(&self, _class: InstrumentClass, _search: &str, _limit: usize) -> Vec<Value> {
        Vec::new()
    }
    /// `row` as a chain frame on `id`, its IV and greeks at the store's places.
    fn chain_frame(&self, _id: &str, _row: ChainRow, _ts: i64) -> Option<TickEvent> {
        None
    }
    /// SEC's Form 13F sets as the store holds them, each pull naming `buyer`.
    fn sets(
        &self,
        id: &str,
        _buyer: Option<&Buyer>,
    ) -> Result<Box<dyn holdings::Sets>, VendorError> {
        Err(no_store(id))
    }
    /// `id`'s link marker's `tier` word; a host with none keeps none.
    fn tier(&self, _id: &str) -> Option<String> {
        None
    }
    /// The roster and serve doors ([`Cx::roster_read_at`] to [`Cx::serve`]);
    /// a host with no store answers `NoSource`.
    fn roster_read_at(&self, id: &str) -> Result<Option<i64>, VendorError> {
        Err(no_store(id))
    }
    /// `id`'s roster row for `symbol`, off `pulled` else the held roster.
    fn roster_row(
        &self,
        id: &str,
        _pulled: Option<&[Value]>,
        _symbol: &str,
    ) -> Result<Option<Value>, VendorError> {
        Err(no_store(id))
    }
    /// `id`'s roster rows `search` finds, the first `limit`.
    fn roster_found(
        &self,
        id: &str,
        _pulled: Option<&[Value]>,
        _search: &str,
        _limit: usize,
    ) -> Result<Vec<Value>, VendorError> {
        Err(no_store(id))
    }
    /// `id`'s tradable roster rows.
    fn roster_tradable(
        &self,
        id: &str,
        _pulled: Option<&[Value]>,
    ) -> Result<Vec<Value>, VendorError> {
        Err(no_store(id))
    }
    /// `ask` off `id` through the host's store-first read, its pull logged.
    fn serve<'a>(
        &'a self,
        id: &'a str,
        _ask: &'a Unit,
    ) -> Pin<Box<dyn Future<Output = Result<Value, VendorError>> + Send + 'a>> {
        Box::pin(async move { Err(no_store(id)) })
    }
    /// `legs`' quotes on `id` composed into their spread's onto `tx` until a
    /// leg ends them; a host that composes none returns at once.
    fn composed<'a>(
        &'a self,
        _id: &'a str,
        _legs: Vec<taji_brokerage::intent::Leg>,
        _tx: TickTx,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async {})
    }
    /// `instrument`'s facts, its vendor half off `id`'s `instrument` read.
    fn instrument_facts<'a>(
        &'a self,
        _id: &'a str,
        instrument: &'a taji_brokerage::intent::Instrument,
    ) -> Pin<Box<dyn Future<Output = taji_brokerage::facts::Facts> + Send + 'a>> {
        Box::pin(async move { chain::stated(Some(instrument), Default::default()) })
    }
}

/// What a [`Host`] with no store answers its store doors.
const NO_STORE: &str = "the kernel holds no store";

fn no_store(id: &str) -> VendorError {
    VendorError::NoSource(format!("{id}: {NO_STORE}"))
}

/// One warm of a kept client; `None`: the client is gone and the timer ends.
pub type Warm = Box<dyn Fn() -> Option<Pin<Box<dyn Future<Output = ()> + Send>>> + Send>;

fn weak_warm<C, F, Fut>(client: &Arc<C>, warm: F) -> Warm
where
    C: ?Sized + Send + Sync + 'static,
    F: Fn(Arc<C>) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let client = Arc::downgrade(client);
    Box::new(move || {
        let held = client.upgrade()?;
        Some(Box::pin(warm(held)) as Pin<Box<dyn Future<Output = ()> + Send>>)
    })
}

/// `warm` on `runtime` now and every `every` until it answers `None`.
pub fn warm_while(runtime: &tokio::runtime::Handle, every: Duration, warm: Warm) -> AbortHandle {
    runtime
        .spawn(async move {
            while let Some(warmed) = warm() {
                warmed.await;
                tokio::time::sleep(every).await;
            }
        })
        .abort_handle()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_member_sources_rows_type_as_constituents() {
        let raw = serde_json::json!({"rows": [
            {"symbol": "BRK.B", "name": "BERKSHIRE HATHAWAY INC CL B", "weight": "1.62",
             "knowable_utc": 1_764_633_600},
            {"symbol": "AAPL", "name": null, "weight": "6.9", "knowable_utc": 1_764_633_600},
            {"symbol": "XYZ", "weight": "0.1", "knowable_utc": 1, "sector": "Energy"},
            {"name": "CASH", "weight": "0.1", "knowable_utc": 1},
        ]});
        let Rows::Constituents(rows) = (Facts::NONE.rows)(DataProduct::Constituents, &raw, 0)
        else {
            panic!("not constituents");
        };
        assert_eq!(
            rows,
            vec![
                reference::constituents::Row {
                    symbol: "BRK.B".into(),
                    name: Some("BERKSHIRE HATHAWAY INC CL B".into()),
                    weight: Some("1.62".parse().unwrap()),
                    knowable_utc: 1_764_633_600,
                    ..Default::default()
                },
                reference::constituents::Row {
                    symbol: "AAPL".into(),
                    weight: Some("6.9".parse().unwrap()),
                    knowable_utc: 1_764_633_600,
                    ..Default::default()
                },
                reference::constituents::Row {
                    symbol: "XYZ".into(),
                    weight: Some("0.1".parse().unwrap()),
                    knowable_utc: 1,
                    ..Default::default()
                },
            ]
        );
        assert!(matches!(
            (Facts::NONE.rows)(DataProduct::IndexDaily, &raw, 0),
            Rows::None
        ));
    }

    /// A host holding one gate, for provider `one`, whose chain frame names
    /// the row's contract and bid, that answers nothing else.
    struct OneGate(Arc<Gate>);

    impl Host for OneGate {
        fn gate(&self, id: &str) -> Result<Arc<Gate>, VendorError> {
            (id == "one")
                .then(|| self.0.clone())
                .ok_or_else(|| VendorError::NoSource(id.into()))
        }
        fn access(&self, _: &str, _: InstrumentClass, _: Option<DataProduct>) -> Option<Access> {
            None
        }
        fn seat_grants(&self, _: &str, _: Plan) {}
        fn forget_grants(&self, _: &str) {}
        fn why_not(&self, _: &str, _: InstrumentClass, _: DataProduct, _: Span) -> Option<String> {
            None
        }
        fn lapse(&self, _: &str, _: &str) {}
        fn keep_warm(&self, _: &str, _: Duration, _: Warm) {}
        fn login(&self, _: &str, _: Option<Env>) -> Option<Login> {
            None
        }
        fn chain_frame(&self, _: &str, row: ChainRow, _: i64) -> Option<TickEvent> {
            Some(TickEvent::Shut(format!("{} {:?}", row.contract, row.bid)))
        }
    }

    /// A chain relay folds each tagged update into its own contract's row and
    /// sends the row the fold answers; a fold's end ends it with that event,
    /// and a receiver ending ends it with none.
    #[tokio::test]
    async fn a_chain_relay_folds_each_update_into_its_contract() {
        let host: Arc<dyn Host> = Arc::new(OneGate(Arc::new(Gate::new(SOCKETS))));
        let cx = Cx::hub(
            Arc::downgrade(&host),
            tokio::runtime::Handle::current(),
            "one",
        );
        let held = ["AAPL261218C00200000", "AAPL261218P00200000"]
            .map(|occ| ChainRow::listing("AAPL", occ).unwrap())
            .to_vec();
        let relay = |held: Vec<ChainRow>| {
            let (cx, (tx, rx)) = (cx.clone(), tick_channel(8));
            let (call, calls) = tokio::sync::mpsc::unbounded_channel::<i64>();
            let (put, puts) = tokio::sync::mpsc::unbounded_channel::<i64>();
            let rxs = [(0, calls), (1, puts)].map(|(i, mut rx)| {
                (
                    i,
                    futures_util::stream::poll_fn(move |task| rx.poll_recv(task)),
                )
            });
            let task = tokio::spawn(async move {
                ticks::chain_relay(&cx, &tx, held, rxs, |row, bid: i64, _| {
                    if bid < 0 {
                        return Err(Box::new(TickEvent::Lapsed("ended".into())));
                    }
                    let given = row.bid.is_none_or(|was| was != Decimal::from(bid));
                    row.bid = Some(Decimal::from(bid));
                    Ok(given.then(|| row.clone()))
                })
                .await
            });
            (call, put, rx, task)
        };
        let (call, put, mut rx, task) = relay(held.clone());
        let mut frames = Vec::new();
        for bids in [
            [(&call, 1)].as_slice(),
            &[(&put, 2)],
            &[(&call, 1), (&call, 3)],
        ] {
            for (to, bid) in bids {
                to.send(*bid).unwrap();
            }
            let TickEvent::Shut(frame) = rx.recv().await.unwrap() else {
                panic!("a chain frame")
            };
            frames.push(frame);
        }
        assert_eq!(
            frames,
            [
                "AAPL261218C00200000 Some(1)",
                "AAPL261218P00200000 Some(2)",
                "AAPL261218C00200000 Some(3)"
            ]
        );
        put.send(-1).unwrap();
        assert_eq!(task.await.unwrap(), Some(TickEvent::Lapsed("ended".into())));
        let (call, _put, _rx, task) = relay(held);
        drop(call);
        assert_eq!(task.await.unwrap(), None);
    }

    /// A `Cx` calls through its own provider's gate, another id's has none,
    /// and once the host is dropped every call answers that the hub is gone.
    #[tokio::test]
    async fn a_cx_calls_through_its_providers_gate_until_the_host_is_gone() {
        let host: Arc<dyn Host> = Arc::new(OneGate(Arc::new(Gate::new(SOCKETS))));
        let runtime = tokio::runtime::Handle::current();
        let (one, other) = (
            Cx::hub(Arc::downgrade(&host), runtime.clone(), "one"),
            Cx::hub(Arc::downgrade(&host), runtime, "other"),
        );
        assert_eq!(one.call(async { Ok(7) }).await.unwrap(), 7);
        assert!(matches!(
            other.call(async { Ok(()) }).await,
            Err(VendorError::NoSource(id)) if id == "other"
        ));
        assert!(one.native().is_some());
        drop(host);
        assert!(one.native().is_none());
        assert!(matches!(
            one.call(async { Ok(()) }).await,
            Err(VendorError::NoSource(why)) if why == "one: the hub is gone"
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn keep_arm_warm_warms_now_and_on_period_until_dropped() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let host: Arc<dyn Host> = Arc::new(OneGate(Arc::new(Gate::new(SOCKETS))));
        let cx = Cx::hub(
            Arc::downgrade(&host),
            tokio::runtime::Handle::current(),
            "one",
        );
        let client = Arc::new(());
        let count = Arc::new(AtomicUsize::new(0));
        let every = Duration::from_secs(60);

        let hits = count.clone();
        cx.keep_arm_warm(&client, every, move |_| {
            let hits = hits.clone();
            async move {
                hits.fetch_add(1, Ordering::Relaxed);
            }
        });

        tokio::task::yield_now().await;
        assert_eq!(count.load(Ordering::Relaxed), 1);

        tokio::time::advance(every).await;
        tokio::task::yield_now().await;
        assert_eq!(count.load(Ordering::Relaxed), 2);

        drop(client);
        tokio::time::advance(every).await;
        tokio::task::yield_now().await;
        assert_eq!(count.load(Ordering::Relaxed), 2);
    }
}
