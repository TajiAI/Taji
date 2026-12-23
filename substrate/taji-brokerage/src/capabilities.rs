use std::sync::{Arc, LazyLock, PoisonError, RwLock, RwLockReadGuard};

use arrow::array::{
    ArrayRef, BooleanBuilder, Date32Builder, Decimal128Builder, Float64Builder, Int64Builder,
    ListBuilder, RecordBatch, StringBuilder,
};
use arrow::datatypes::{DataType, SchemaRef};
use taji_types::Timeframe;

use crate::InstrumentClass;
use crate::intent::{ConstraintWord, OrderKind, OrderWord, PriceRule, Rule, TifWord};

/// A declared fact with an explicit "not established" value. `Unverified` is
/// never a `No` in disguise: it renders as `Unverified` rather than degrading
/// silently to the safe path, which is also why two states
/// will not do — an undeclared venue has to read as something other than `No`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Tri {
    Yes,
    No,
    #[default]
    Unverified,
}

/// The equity sessions a venue's day is read in -- a CLOSED set.
/// It says when a SEATED protective can execute, never when one can be seated:
/// a stop rests at the venue around the clock
/// and is merely dormant outside its session set. An option order's
/// session too. A bars read's view: a future's `regular` is its calendar's
/// RTH and `extended` its Globex session; an option's `extended` runs 07:30
/// to 16:15 ET; any other non-equity has one session, `regular`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum EquitySession {
    Regular,
    Extended,
    /// Every hour of the 24/5 week: pre, regular, post and the night.
    #[serde(rename = "24h")]
    H24,
    /// The pre-market alone, 08:00-09:30 ET.
    Pre,
    /// The post-market alone, 16:00-20:00 ET.
    Post,
}

impl EquitySession {
    pub const ALL: [Self; 5] = [
        Self::Regular,
        Self::Extended,
        Self::H24,
        Self::Pre,
        Self::Post,
    ];

    #[must_use]
    pub const fn is_regular(&self) -> bool {
        matches!(self, Self::Regular)
    }

    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Self::Regular => "regular",
            Self::Extended => "extended",
            Self::H24 => "24h",
            Self::Pre => "pre",
            Self::Post => "post",
        }
    }

    #[must_use]
    pub fn of_wire(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.wire() == word)
    }

    /// The view a bars read naming no session takes: an intraday future's
    /// whole Globex session, every other read `Regular`.
    #[must_use]
    pub const fn default_for(class: InstrumentClass, tf: Timeframe) -> Self {
        match class {
            InstrumentClass::Future if tf.is_intraday() => Self::Extended,
            _ => Self::Regular,
        }
    }

    /// The session the store, the ledger and fetches hold `class`'s bars
    /// under: an intraday future's one Globex tape, whatever view was asked.
    #[must_use]
    pub const fn tape(self, class: InstrumentClass, tf: Timeframe) -> Self {
        match class {
            InstrumentClass::Future if tf.is_intraday() => Self::Extended,
            _ => self,
        }
    }

    /// The session a vendor is asked: an equity's own, an option's `Extended`
    /// or `Regular`, every other class's one session.
    #[must_use]
    pub const fn vendor(self, class: InstrumentClass) -> Self {
        match class {
            InstrumentClass::Equity => self,
            InstrumentClass::Option if matches!(self, Self::Extended) => self,
            _ => Self::Regular,
        }
    }

    /// The view `class`'s bars at `tf` read under this ask: an intraday
    /// equity takes every session, an intraday future `Regular` (RTH) or
    /// `Extended` (Globex), an intraday option `Extended` ([`crate::calendar::option_extended`])
    /// too, anything else its [`Self::default_for`]. A read whose session
    /// this changes is refused.
    #[must_use]
    pub const fn for_bars(self, class: InstrumentClass, tf: Timeframe) -> Self {
        match class {
            InstrumentClass::Equity if tf.is_intraday() => self,
            InstrumentClass::Future if tf.is_intraday() => match self {
                Self::Regular | Self::Extended => self,
                _ => Self::Extended,
            },
            InstrumentClass::Option if tf.is_intraday() && matches!(self, Self::Extended) => self,
            _ => Self::default_for(class, tf),
        }
    }
}

/// Which of the five sessions a fact holds in. A bool per session rather than
/// a set type: the axis is closed, so a field per session is the whole
/// vocabulary and a missing one fails to compile at every declaration site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SessionSet {
    /// Holds in the `regular` session.
    pub regular: bool,
    /// Holds in the `extended` session.
    pub extended: bool,
    /// Holds in the `24h` session: every hour of the 24/5 week.
    #[serde(rename = "24h")]
    pub h24: bool,
    /// Holds in the pre-market alone, 08:00-09:30 ET.
    pub pre: bool,
    /// Holds in the post-market alone, 16:00-20:00 ET.
    pub post: bool,
}

impl SessionSet {
    /// The universal baseline, and the floor every under-claim lands on.
    pub const fn regular_only() -> Self {
        Self {
            regular: true,
            extended: false,
            h24: false,
            pre: false,
            post: false,
        }
    }

    pub const fn none() -> Self {
        Self {
            regular: false,
            extended: false,
            h24: false,
            pre: false,
            post: false,
        }
    }

    /// Every session but the pre- and post-market alone, which only some
    /// venues send and an `all` declaration would over-claim.
    pub const fn all() -> Self {
        Self {
            regular: true,
            extended: true,
            h24: true,
            pre: false,
            post: false,
        }
    }

    pub fn contains(&self, session: EquitySession) -> bool {
        match session {
            EquitySession::Regular => self.regular,
            EquitySession::Extended => self.extended,
            EquitySession::H24 => self.h24,
            EquitySession::Pre => self.pre,
            EquitySession::Post => self.post,
        }
    }
}

/// Which side's protectives the venue will hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum DirectionScope {
    Any,
    /// Exits that CLOSE a long only -- a short's buy-to-close is refused.
    SellToCloseOnly,
}

/// Which position structures the venue will hold a protective over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum StructureScope {
    Any,
    SingleLegOnly,
}

/// ET wall-clock window for ENTERING a new protective order, minutes since midnight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct EntryWindowEt {
    /// Minutes since midnight ET from which a new protective may be entered.
    pub open_min: u16,
    /// Minutes since midnight ET at which entering a new protective ends.
    pub close_min: u16,
}

/// The four condition axes venues were measured to differ on -- a CLOSED set.
/// NO `Default` impl, NO `#[non_exhaustive]`, NO `#[serde(default)]` on any
/// field. That is the enforcement mechanism: a new condition axis is a new
/// field, every declaration literal fails to compile, every venue re-attests.
/// A partial scope on the wire fails deserialization loudly rather than
/// widening a `Yes`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ProtectiveScope {
    pub direction: DirectionScope,
    pub structure: StructureScope,
    /// Sessions in which a SEATED **standalone** protective is executable at
    /// the venue. Gates executability, never seating (a dormant stop rests).
    /// Native-pair seats do NOT read this field -- a bracket's session rule is
    /// a property of the ORDER CLASS, and they take the residency compiler's
    /// regular-only floor instead.
    pub sessions: SessionSet,
    /// `None` = new protectives may be entered any time the venue is open.
    pub entry_window: Option<EntryWindowEt>,
}

/// Will the venue hold a standalone resting protective, and under what
/// conditions. The scope is a variant PAYLOAD rather than a field beside the
/// answer, so "a `Yes` without its scope" is unrepresentable and the two can
/// never drift apart.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum RestingProtective {
    /// UNCONDITIONAL: every structure, every direction, every session
    /// AFFIRMATIVELY established, any time of day. If the session dimension is
    /// merely unstated by the vendor, this is NOT `Yes` -- declare `Scoped`
    /// with a session floor.
    Yes,
    /// Verified support INSIDE the scope; verified refusal outside it. A scope
    /// narrower than the evidence is permitted (under-claiming supervises more,
    /// which is the safe direction); wider is forbidden.
    Scoped(ProtectiveScope),
    No,
    #[default]
    Unverified,
}

/// Does the venue hold a bracket/OCO construct of its own? Independent of
/// whether it will hold a standalone resting stop — collapsing the two
/// silently supervises a stop the broker would have held.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum NativeBracket {
    BracketNative,
    /// The venue holds an OCO pair over a HELD POSITION and attaches no pair to
    /// an entry. A Position-anchored plan seats against `bracket_depth` as
    /// `BracketNative` does; an Order-anchored one's entry is plain, and its
    /// pairs seat once the entry is done.
    PairOnPosition,
    None,
    NotApplicable,
    #[default]
    Unverified,
}

/// What a venue holds of a protective order, per asset class: native
/// brackets, how many pairs per position, and whether one leg's fill cancels
/// the other at the venue. Declared, never probed.
// The facts the residency tier derivation reads, plus the one the
// supervision loop will. `BracketNative` beside `bracket_depth` None/Some(0)
// is a MALFORMED declaration: representable on purpose --
// `crate::residency::tier`'s ordered match compiles it to SUPERVISED-ONLY
// rendering Unverified. No validation here.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ProtectionCapability {
    #[serde(default)]
    pub native_bracket: NativeBracket,
    /// Native protective pairs per position; a FLOOR where the ceiling is
    /// unverified — under-declaring supervises more, the safe direction.
    /// Read for POSITION-anchored plans only: an Order-anchored plan's pairs are
    /// per entry order, one each, so there is no per-position ceiling to
    /// exhaust.
    #[serde(default)]
    pub bracket_depth: Option<u8>,
    /// Does a fill on one leg cancel the other, AT THE VENUE.
    #[serde(default)]
    pub oco: bool,
    /// Will the venue hold a standalone resting protective? `Yes` asserts
    /// UNCONDITIONAL support: every position of this asset class -- every
    /// structure (single- or multi-leg), every direction (long or short),
    /// every session the venue trades, affirmatively established. A venue whose
    /// support is conditional declares `Scoped` and says in what, which the
    /// residency compiler resolves per tranche; a venue nobody asked stays
    /// `Unverified`. Declaring a qualified `Yes` here makes the residency
    /// compiler seat protectives the venue refuses, and the honesty surface lie
    /// about crash protection.
    #[serde(default)]
    pub resting_protective: RestingProtective,
    /// May two protective orders over the same shares coexist, briefly -- the
    /// fact a supervision loop needs before it routes an exit under a
    /// full-quantity resident stop.
    #[serde(default)]
    pub duplicate_protective_ok: Tri,
}

/// The protection axis for one venue, per asset class. Declared, never
/// probed. Lives beside `CapabilityMatrix`, not inside it.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub struct ProtectionMatrix {
    #[serde(default)]
    pub equity: ProtectionCapability,
    #[serde(default)]
    pub option: ProtectionCapability,
    #[serde(default)]
    pub future: ProtectionCapability,
    #[serde(default)]
    pub crypto: ProtectionCapability,
    #[serde(default)]
    pub future_option: ProtectionCapability,
}

impl ProtectionMatrix {
    /// An index or forex, which no venue orders, holds nothing.
    pub fn get(&self, class: InstrumentClass) -> &ProtectionCapability {
        static NONE: LazyLock<ProtectionCapability> = LazyLock::new(Default::default);
        match class {
            InstrumentClass::Equity => &self.equity,
            InstrumentClass::Option => &self.option,
            InstrumentClass::Future => &self.future,
            InstrumentClass::Crypto => &self.crypto,
            InstrumentClass::FutureOption => &self.future_option,
            InstrumentClass::Index | InstrumentClass::Forex => &NONE,
        }
    }
}

/// Per-asset-class capability flags.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AssetCapability {
    /// Whether Taji sends the venue orders in this class.
    pub trade: bool,
    /// Whether Taji reads the venue's data in this class.
    pub data: bool,
    /// Whether Taji sends the venue multi-leg options.
    pub multi_leg: bool,
    /// Whether options on an index underlying are sent.
    pub index_underlyings: bool,
    #[serde(default)]
    pub orders: OrderCoverage,
}

/// Who holds an order's `activate` rule until it passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "ActivateHolder"))]
#[serde(rename_all = "snake_case")]
pub enum Holder {
    Venue,
    /// Fires only while Taji runs.
    Taji,
}

impl AssetCapability {
    /// Who holds an `activate` price rule on this class: the venue where it
    /// declares the word, else Taji where the class trades.
    #[must_use]
    pub fn activation(&self) -> Option<Holder> {
        if self.orders.constraints.contains(&ConstraintWord::Activate) {
            Some(Holder::Venue)
        } else {
            self.trade.then_some(Holder::Taji)
        }
    }

    /// Who holds `kind`: a price rule naming a `judge` is Taji's wherever the
    /// class trades, never sent. `Err` is the refusal's tail after `<acct>
    /// does not hold `: the missing words, or what Taji holds in their place.
    pub fn holder(&self, kind: &OrderKind) -> Result<Holder, String> {
        let missing = self.orders.missing(kind);
        let judged = (kind.constraints().into_iter())
            .flat_map(|c| &c.activate)
            .any(|rule| matches!(rule, Rule::Price(PriceRule { judge: Some(_), .. })));
        if missing.is_empty() && !judged {
            return Ok(Holder::Venue);
        }
        if missing.iter().any(|word| *word != ConstraintWord::Activate) {
            return Err(missing
                .iter()
                .map(|word| word.wire())
                .collect::<Vec<_>>()
                .join(", "));
        }
        if !self.trade || (!missing.is_empty() && self.activation() != Some(Holder::Taji)) {
            return Err(ConstraintWord::Activate.wire().to_string());
        }
        match held_rule(kind) {
            Some(_) => Ok(Holder::Taji),
            None => Err("activate (Taji holds one price rule with no trigger)".to_string()),
        }
    }
}

/// `kind`'s one `activate` price rule, no venue trigger, Taji holds.
#[must_use]
pub fn held_rule(kind: &OrderKind) -> Option<&PriceRule> {
    match kind.constraints()?.activate.as_slice() {
        [Rule::Price(rule)] if rule.trigger.is_none() => Some(rule),
        _ => None,
    }
}

/// The orders Taji sends a venue for one class today, nothing wider. Empty
/// sends none, the default of a declaration that names none.
// What the adapter's `place_order` sends without `Unsupported`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default)]
pub struct OrderCoverage {
    pub kinds: Vec<OrderWord>,
    pub tifs: Vec<TifWord>,
    /// The sessions an order may be sent to execute in.
    pub sessions: SessionSet,
    /// Dollar-sized orders.
    pub notional: bool,
    /// Fractional share quantities.
    pub fractional: bool,
    /// Whether this credential may open a short.
    pub short: Tri,
    /// The order constraint fields Taji sends this venue; empty sends none.
    pub constraints: Vec<ConstraintWord>,
}

impl Default for OrderCoverage {
    fn default() -> Self {
        Self {
            kinds: Vec::new(),
            tifs: Vec::new(),
            sessions: SessionSet::none(),
            notional: false,
            fractional: false,
            short: Tri::Unverified,
            constraints: Vec::new(),
        }
    }
}

impl OrderCoverage {
    /// The words of `kind` ([`OrderKind::words`]) this declaration does not
    /// send.
    #[must_use]
    pub fn missing(&self, kind: &OrderKind) -> Vec<ConstraintWord> {
        kind.words()
            .into_iter()
            .filter(|word| !self.constraints.contains(word))
            .collect()
    }
}

/// One data product a provider may serve, in the words `data/coverage` renders.
/// Account reads (fills, balances, watchlists, alerts) are not data products.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum DataProduct {
    Bars,
    Trades,
    Quotes,
    Depth,
    Chains,
    CorporateActions,
    News,
    Screener,
    Fundamentals,
    Earnings,
    /// A filer's SEC filings index: one row per accession.
    Filings,
    /// One filing's sections and text, and what changed from the filer's
    /// prior filing of the form: one row per section.
    FilingSections,
    /// Form 3, 4 and 5 transactions: one row per Table I or II line.
    InsiderTrades,
    /// 13F-HR holdings: one row per position of a filer's quarter.
    Holdings,
    /// Schedule 13D and 13G stakes: one row per reporting person.
    OwnershipStakes,
    /// The proxy statement's summary compensation table: one row per
    /// executive and fiscal year.
    ExecutiveComp,
    /// Trades a member of Congress disclosed: one row per trade, its amount
    /// the disclosed range.
    PoliticalTrades,
    /// Analysts' consensus as it stands: one row per symbol, period and line.
    Estimates,
    /// Analysts' rating and price target changes: one row per firm's action.
    Ratings,
    /// A company's earnings calls: one row per call, or, of the `call` named,
    /// one per speaker's turn.
    Transcripts,
    /// Symbols and roots by text, else (no `search` word) the tradable
    /// members of a symbol list or of whole exchanges in listing order, or a
    /// future root's dated contracts: one row per member.
    Search,
    /// A venue's published statistics: settlement, open interest, session
    /// high and low, auction prints.
    Statistics,
    /// The auction imbalance a venue publishes before an open or close.
    Imbalance,
    /// A symbol's trading state as the venue publishes it: halts, pauses,
    /// resumptions. Every row is an event.
    Status,
    /// What one instrument allows an order: tick, point value, quantity step
    /// and minimum, tradability, halt, and what a typed item trades as
    /// (`trades_as`).
    Instrument,
    /// One instrument's identity, profile, contract and key statistics,
    /// composed off the linked sources' `instrument` and `fundamentals`.
    Details,
    /// A registered table's rows, its symbols the table names: the store's
    /// alone, so no provider serves it and it is in no class's product list.
    Series,
    /// The economic calendar over a span, Taji's headline US events on the
    /// release provider's values at each release's own vintage where one is
    /// linked: no class or symbol, so it is in no class's product list.
    Economic,
    /// The market's offerings by listing day, each as last revised: every
    /// row an equity listing, no class or symbol asked, so in no class's
    /// product list.
    Ipos,
    /// The daily SPX, VIX, VIX1D and VVIX history: one row per index and
    /// day, a close and where stated the open, high and low.
    IndexDaily,
    /// An index's or a fund's members and their weights: one row per member, the day's
    /// figures joined on by the kernel.
    Constituents,
    /// An underlying's option prints over a span, each with the consolidated
    /// quote that stood before it: one row per print, the kernel's side and
    /// premium on it.
    OptionFlow,
    /// A plugin's own product, `<id>.<name>`, known once the plugin registers
    /// it: in no class's product list.
    #[serde(untagged)]
    Registered(ProductSlot),
}

/// The core products [`DataProduct::ALL`] leaves out.
pub(crate) const UNLISTED: [DataProduct; 3] = [
    DataProduct::Series,
    DataProduct::Economic,
    DataProduct::Ipos,
];

/// A registered product's declaration, held for the process.
#[derive(Debug)]
pub struct Own {
    pub word: &'static str,
    pub description: &'static str,
    /// The query words it takes beyond `symbols`, `from`, `to`, `limit`, `at`, `where`, `sort_by`.
    pub words: &'static [&'static str],
    /// Each of `words`' default, in the same order: what an ask that omits the word means.
    pub defaults: &'static [&'static str],
    pub schema: SchemaRef,
    takes: &'static [&'static str],
}

static PRODUCTS: RwLock<Vec<&'static Own>> = RwLock::new(Vec::new());

fn products() -> RwLockReadGuard<'static, Vec<&'static Own>> {
    PRODUCTS.read().unwrap_or_else(PoisonError::into_inner)
}

/// An index into the process's registered products; never persisted (serde
/// writes the word).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProductSlot(u16);

impl ProductSlot {
    fn own(self) -> &'static Own {
        products()[usize::from(self.0)]
    }
}

impl std::fmt::Debug for ProductSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self.own().word, f)
    }
}

impl serde::Serialize for ProductSlot {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.own().word)
    }
}

impl<'de> serde::Deserialize<'de> for ProductSlot {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let word = String::deserialize(deserializer)?;
        match DataProduct::of_wire(&word) {
            Some(DataProduct::Registered(slot)) => Ok(slot),
            _ => Err(serde::de::Error::custom(format!(
                "{word} is no registered product"
            ))),
        }
    }
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for ProductSlot {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ProductSlot".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "pattern": "^[a-z0-9_-]+\\.[a-z0-9_]+$",
            "description": "A plugin's own product, <id>.<name>"
        })
    }
}

/// A column type's word in `$defs.Column`; `None` for a type no column takes.
fn column_word(dtype: &DataType) -> Option<&'static str> {
    Some(match dtype {
        DataType::Utf8 => "string",
        DataType::Int64 => "int",
        DataType::Float64 => "float",
        DataType::Decimal128(38, 10) => "decimal",
        DataType::Boolean => "bool",
        DataType::Date32 => "date",
        DataType::List(item) if !item.is_nullable() => match item.data_type() {
            DataType::Float64 => "list<float>",
            DataType::Decimal128(38, 10) => "list<decimal>",
            DataType::Int64 => "list<int>",
            _ => return None,
        },
        _ => return None,
    })
}

/// One column's values as `batch` builds them.
enum Column {
    String(StringBuilder),
    Int(Int64Builder),
    Float(Float64Builder),
    Decimal(Decimal128Builder),
    Bool(BooleanBuilder),
    Date(Date32Builder),
    ListFloat(ListBuilder<Float64Builder>),
    ListDecimal(ListBuilder<Decimal128Builder>),
    ListInt(ListBuilder<Int64Builder>),
}

impl Column {
    fn of(dtype: &DataType) -> Self {
        match dtype {
            DataType::Int64 => Self::Int(Int64Builder::new()),
            DataType::Float64 => Self::Float(Float64Builder::new()),
            DataType::Decimal128(..) => Self::Decimal(
                Decimal128Builder::new()
                    .with_precision_and_scale(38, 10)
                    .expect("38, 10 is a valid decimal"),
            ),
            DataType::Boolean => Self::Bool(BooleanBuilder::new()),
            DataType::Date32 => Self::Date(Date32Builder::new()),
            DataType::List(item) => match item.data_type() {
                DataType::Float64 => Self::ListFloat(
                    ListBuilder::new(Float64Builder::new()).with_field(item.clone()),
                ),
                DataType::Decimal128(..) => Self::ListDecimal(
                    ListBuilder::new(
                        Decimal128Builder::new()
                            .with_precision_and_scale(38, 10)
                            .expect("38, 10 is a valid decimal"),
                    )
                    .with_field(item.clone()),
                ),
                DataType::Int64 => {
                    Self::ListInt(ListBuilder::new(Int64Builder::new()).with_field(item.clone()))
                }
                _ => Self::String(StringBuilder::new()),
            },
            _ => Self::String(StringBuilder::new()),
        }
    }

    /// `value` appended in its type's JSON form exactly; `None` off it.
    fn push(&mut self, value: &serde_json::Value) -> Option<()> {
        match self {
            Self::String(b) => b.append_value(value.as_str()?),
            Self::Int(b) => b.append_value(value.as_i64()?),
            Self::Float(b) => b.append_value(value.as_f64()?),
            Self::Decimal(b) => b.append_value(crate::read::dec_mantissa(
                value.as_str()?.parse::<rust_decimal::Decimal>().ok()?,
            )?),
            Self::Bool(b) => b.append_value(value.as_bool()?),
            Self::Date(b) => {
                let day = value.as_str().filter(|d| d.len() == 10)?;
                let day = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
                let epoch = chrono::NaiveDate::from_ymd_opt(1970, 1, 1)?;
                b.append_value(i32::try_from(day.signed_duration_since(epoch).num_days()).ok()?);
            }
            Self::ListFloat(b) => {
                let items: Vec<f64> = value
                    .as_array()?
                    .iter()
                    .map(serde_json::Value::as_f64)
                    .collect::<Option<_>>()?;
                for x in items {
                    b.values().append_value(x);
                }
                b.append(true);
            }
            Self::ListDecimal(b) => {
                let items: Vec<i128> = value
                    .as_array()?
                    .iter()
                    .map(|v| {
                        crate::read::dec_mantissa(
                            v.as_str()?.parse::<rust_decimal::Decimal>().ok()?,
                        )
                    })
                    .collect::<Option<_>>()?;
                for x in items {
                    b.values().append_value(x);
                }
                b.append(true);
            }
            Self::ListInt(b) => {
                let items: Vec<i64> = value
                    .as_array()?
                    .iter()
                    .map(serde_json::Value::as_i64)
                    .collect::<Option<_>>()?;
                for x in items {
                    b.values().append_value(x);
                }
                b.append(true);
            }
        }
        Some(())
    }

    fn push_null(&mut self) {
        match self {
            Self::String(b) => b.append_null(),
            Self::Int(b) => b.append_null(),
            Self::Float(b) => b.append_null(),
            Self::Decimal(b) => b.append_null(),
            Self::Bool(b) => b.append_null(),
            Self::Date(b) => b.append_null(),
            Self::ListFloat(b) => b.append_null(),
            Self::ListDecimal(b) => b.append_null(),
            Self::ListInt(b) => b.append_null(),
        }
    }

    fn finish(&mut self) -> ArrayRef {
        match self {
            Self::String(b) => Arc::new(b.finish()),
            Self::Int(b) => Arc::new(b.finish()),
            Self::Float(b) => Arc::new(b.finish()),
            Self::Decimal(b) => Arc::new(b.finish()),
            Self::Bool(b) => Arc::new(b.finish()),
            Self::Date(b) => Arc::new(b.finish()),
            Self::ListFloat(b) => Arc::new(b.finish()),
            Self::ListDecimal(b) => Arc::new(b.finish()),
            Self::ListInt(b) => Arc::new(b.finish()),
        }
    }
}

impl DataProduct {
    /// `word`'s product, interned once per process.
    ///
    /// # Errors
    /// A core product's word; a word registered with other columns; a column
    /// of a type no column takes; past `u16::MAX` registered products.
    pub fn register(
        word: &str,
        description: &str,
        words: &[(String, String)],
        schema: SchemaRef,
    ) -> Result<Self, String> {
        if Self::ALL.iter().chain(&UNLISTED).any(|p| p.wire() == word) {
            return Err(format!("{word} is a core product's word"));
        }
        if let Some(field) = (schema.fields().iter()).find(|f| column_word(f.data_type()).is_none())
        {
            return Err(format!(
                "{word}: column {} is of no column type",
                field.name()
            ));
        }
        let mut table = PRODUCTS.write().unwrap_or_else(PoisonError::into_inner);
        let held = table.iter().position(|own| own.word == word);
        // The columns are the stored rows' shape; the rest (a description, words, the
        // schema's metadata, `computed_by` naming the version) is the newest declaration's.
        if held.is_some_and(|i| table[i].schema.fields() != schema.fields()) {
            return Err(format!("{word} is registered with other columns"));
        }
        let i = held.unwrap_or(table.len());
        let slot = u16::try_from(i).map_err(|_| "registered product table is full")?;
        let leak = |s: &str| -> &'static str { Box::leak(s.to_owned().into_boxed_str()) };
        let defaults: &'static [&'static str] =
            Box::leak(words.iter().map(|(_, d)| leak(d)).collect::<Box<[_]>>());
        let words: &'static [&'static str] =
            Box::leak(words.iter().map(|(w, _)| leak(w)).collect::<Box<[_]>>());
        let takes = ["symbols", "from", "to", "limit", "at", "where", "sort_by"].into_iter();
        let own = Box::leak(Box::new(Own {
            word: leak(word),
            description: leak(description),
            words,
            defaults,
            schema,
            takes: Box::leak(takes.chain(words.iter().copied()).collect::<Box<[_]>>()),
        }));
        match held {
            Some(i) => table[i] = own,
            None => table.push(own),
        }
        Ok(Self::Registered(ProductSlot(slot)))
    }

    /// A registered product's declaration; `None` for a core product.
    #[must_use]
    pub fn own(self) -> Option<&'static Own> {
        match self {
            Self::Registered(slot) => Some(slot.own()),
            _ => None,
        }
    }

    /// `rows` (a JSON array of objects) as one batch on a registered
    /// product's schema, each value its column type's JSON form exactly.
    ///
    /// # Errors
    /// `row <i>: no column <k>`, `row <i>: <c> is missing`, `row <i>: <c> is
    /// not <type>`; a core product's.
    pub fn batch(self, rows: &serde_json::Value) -> Result<RecordBatch, String> {
        let own = self
            .own()
            .ok_or_else(|| format!("{} is no registered product", self.wire()))?;
        let rows = rows.as_array().ok_or("rows: not an array")?;
        let fields = own.schema.fields();
        let mut columns: Vec<Column> = fields.iter().map(|f| Column::of(f.data_type())).collect();
        for (i, row) in rows.iter().enumerate() {
            let row = row
                .as_object()
                .ok_or_else(|| format!("row {i}: not an object"))?;
            if let Some(k) = row.keys().find(|k| fields.find(k).is_none()) {
                return Err(format!("row {i}: no column {k}"));
            }
            let mut list_len: Option<(&str, usize)> = None;
            for (field, column) in fields.iter().zip(&mut columns) {
                let c = field.name();
                match row.get(c).filter(|v| !v.is_null()) {
                    None if field.is_nullable() => column.push_null(),
                    None => return Err(format!("row {i}: {c} is missing")),
                    Some(v) => {
                        column.push(v).ok_or_else(|| {
                            let word = column_word(field.data_type()).unwrap_or_default();
                            format!("row {i}: {c} is not {word}")
                        })?;
                        if matches!(field.data_type(), DataType::List(_)) {
                            let n = v.as_array().map_or(0, Vec::len);
                            match list_len {
                                None => list_len = Some((c.as_str(), n)),
                                Some((first, m)) if m != n => {
                                    return Err(format!(
                                        "row {i}: {first} has {m} entries and {c} {n}: lists in one row share a length"
                                    ));
                                }
                                Some(_) => {}
                            }
                        }
                    }
                }
            }
        }
        let columns = columns.iter_mut().map(Column::finish).collect();
        RecordBatch::try_new(own.schema.clone(), columns).map_err(|e| e.to_string())
    }

    pub const ALL: [DataProduct; 29] = [
        DataProduct::Bars,
        DataProduct::Trades,
        DataProduct::Quotes,
        DataProduct::Depth,
        DataProduct::Chains,
        DataProduct::CorporateActions,
        DataProduct::News,
        DataProduct::Screener,
        DataProduct::Fundamentals,
        DataProduct::Earnings,
        DataProduct::Filings,
        DataProduct::FilingSections,
        DataProduct::InsiderTrades,
        DataProduct::Holdings,
        DataProduct::OwnershipStakes,
        DataProduct::ExecutiveComp,
        DataProduct::PoliticalTrades,
        DataProduct::Estimates,
        DataProduct::Ratings,
        DataProduct::Transcripts,
        DataProduct::Search,
        DataProduct::Statistics,
        DataProduct::Imbalance,
        DataProduct::Status,
        DataProduct::Instrument,
        DataProduct::Details,
        DataProduct::IndexDaily,
        DataProduct::Constituents,
        DataProduct::OptionFlow,
    ];

    #[must_use]
    pub fn wire(self) -> &'static str {
        match self {
            DataProduct::Bars => "bars",
            DataProduct::Trades => "trades",
            DataProduct::Quotes => "quotes",
            DataProduct::Depth => "depth",
            DataProduct::Chains => "chains",
            DataProduct::CorporateActions => "corporate_actions",
            DataProduct::News => "news",
            DataProduct::Screener => "screener",
            DataProduct::Fundamentals => "fundamentals",
            DataProduct::Earnings => "earnings",
            DataProduct::Filings => "filings",
            DataProduct::FilingSections => "filing_sections",
            DataProduct::InsiderTrades => "insider_trades",
            DataProduct::Holdings => "holdings",
            DataProduct::OwnershipStakes => "ownership_stakes",
            DataProduct::ExecutiveComp => "executive_comp",
            DataProduct::PoliticalTrades => "political_trades",
            DataProduct::Estimates => "estimates",
            DataProduct::Ratings => "ratings",
            DataProduct::Transcripts => "transcripts",
            DataProduct::Search => "search",
            DataProduct::Statistics => "statistics",
            DataProduct::Imbalance => "imbalance",
            DataProduct::Status => "status",
            DataProduct::Instrument => "instrument",
            DataProduct::Details => "details",
            DataProduct::Series => "series",
            DataProduct::Economic => "economic",
            DataProduct::Ipos => "ipos",
            DataProduct::IndexDaily => "index_daily",
            DataProduct::Constituents => "constituents",
            DataProduct::OptionFlow => "option_flow",
            DataProduct::Registered(slot) => slot.own().word,
        }
    }

    /// [`Self::wire`] read back; `None` for a word that is not a product.
    #[must_use]
    pub fn of_wire(word: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|product| product.wire() == word)
            .or_else(|| {
                let i = products().iter().position(|own| own.word == word)?;
                Some(Self::Registered(ProductSlot(u16::try_from(i).ok()?)))
            })
    }

    /// The query words `get/<product>` takes beyond `class` and `provider`.
    #[must_use]
    pub fn takes(self) -> &'static [&'static str] {
        match self {
            DataProduct::Bars => &[
                "symbols",
                "timeframe",
                "from",
                "to",
                "limit",
                "session",
                "adjustment",
                "at",
                "store_only",
            ],
            DataProduct::Trades => &[
                "symbols", "from", "to", "limit", "session", "at", "quotes", "tape",
            ],
            DataProduct::Quotes => &[
                "symbols",
                "from",
                "to",
                "limit",
                "fields",
                "indicative",
                "at",
                "tape",
            ],
            DataProduct::Depth => &[
                "symbols", "from", "to", "limit", "at", "ticks", "levels", "tape",
            ],
            DataProduct::Imbalance | DataProduct::OptionFlow => {
                &["symbols", "from", "to", "limit", "at"]
            }
            DataProduct::Statistics => &[
                "symbols", "from", "to", "limit", "kind", "period", "at", "after",
            ],
            DataProduct::CorporateActions | DataProduct::News => {
                &["symbols", "from", "to", "limit", "at"]
            }
            DataProduct::Status => &["symbols", "from", "to", "limit", "at"],
            DataProduct::Chains => &[
                "symbols",
                "expiry",
                "expiry_from",
                "expiry_to",
                "dte",
                "dte_from",
                "dte_to",
                "period",
                "root",
                "strikes",
                "strike_min",
                "strike_max",
                "strike_pct",
                "strike_sd",
                "spread_pct",
                "right",
                "from",
                "at",
                "store_only",
            ],
            DataProduct::Screener => &[
                "from",
                "to",
                "limit",
                "scan",
                "filter",
                "sort",
                "frequency",
                "list",
                "market",
                "at",
                "where",
                "sort_by",
            ],
            DataProduct::Fundamentals => &["symbols", "kind", "at"],
            DataProduct::Filings => &[
                "symbols", "forms", "items", "period", "text", "from", "to", "limit", "at",
            ],
            DataProduct::FilingSections => &["accession", "section", "at"],
            DataProduct::InsiderTrades => &[
                "symbols",
                "insider",
                "kinds",
                "roles",
                "min_value",
                "from",
                "to",
                "limit",
                "at",
            ],
            DataProduct::Holdings => &["symbols", "filer", "quarter", "quarters", "limit", "at"],
            DataProduct::OwnershipStakes => &["symbols", "forms", "from", "to", "limit", "at"],
            DataProduct::ExecutiveComp => &["symbols", "from", "to", "at"],
            DataProduct::PoliticalTrades => &[
                "symbols",
                "politician",
                "kinds",
                "from",
                "to",
                "limit",
                "at",
            ],
            DataProduct::Estimates => &["symbols", "period", "at"],
            DataProduct::Ratings => &["symbols", "from", "to", "limit", "at"],
            DataProduct::Transcripts => &["symbols", "call", "at"],
            DataProduct::Earnings => &["symbols", "from", "to", "limit", "at"],
            DataProduct::Instrument => &["symbols", "from", "to", "cusip", "at"],
            DataProduct::Search => &[
                "search",
                "exact",
                "first",
                "criteria",
                "projection",
                "at",
                "symbols",
                "exchanges",
                "contracts",
                "members",
                "lists",
                "limit",
                "from",
                "to",
            ],
            DataProduct::Details => &["symbols", "at"],
            DataProduct::Series => &[],
            DataProduct::Economic => &["from", "to", "at", "releases", "countries"],
            DataProduct::Ipos => &["from", "to", "at"],
            DataProduct::IndexDaily => &["symbols", "from", "to", "at"],
            DataProduct::Constituents => &["symbols", "limit"],
            DataProduct::Registered(slot) => slot.own().takes,
        }
    }

    /// The words `get/<product>` refuses to run without, before any provider
    /// is asked. A `bars` tail without `from` is a read, and "`at` needs a
    /// `from`" is a condition on two words, not a word; so is `class`, which a
    /// read without `symbols` names and one with them refuses (each item names
    /// its kind).
    #[must_use]
    pub const fn requires(self) -> &'static [Need] {
        use Need::{OneOf, Word};
        match self {
            DataProduct::Bars => &[Word("symbols"), Word("timeframe")],
            DataProduct::Trades
            | DataProduct::OptionFlow
            | DataProduct::Depth
            | DataProduct::Status
            | DataProduct::Statistics
            | DataProduct::Imbalance => &[Word("symbols"), Word("from")],
            DataProduct::Quotes
            | DataProduct::Chains
            | DataProduct::Fundamentals
            | DataProduct::Instrument => &[Word("symbols")],
            // Text without symbols searches every company's filings.
            DataProduct::Filings => &[OneOf(&["symbols", "text"])],
            // Without symbols, the market's.
            DataProduct::News | DataProduct::Earnings | DataProduct::CorporateActions => {
                &[Word("from")]
            }
            DataProduct::Screener => &[Word("class"), OneOf(&["list", "scan"])],
            DataProduct::Search => &[OneOf(&[
                "search",
                "symbols",
                "exchanges",
                "contracts",
                "members",
                "lists",
            ])],
            DataProduct::Details => &[Word("symbols")],
            DataProduct::FilingSections => &[Word("accession")],
            DataProduct::ExecutiveComp | DataProduct::Estimates | DataProduct::Transcripts => {
                &[Word("symbols")]
            }
            DataProduct::InsiderTrades
            | DataProduct::Holdings
            | DataProduct::OwnershipStakes
            | DataProduct::PoliticalTrades
            | DataProduct::Ratings => &[],
            DataProduct::Series => &[Word("symbols")],
            DataProduct::Economic | DataProduct::Ipos => &[Word("from"), Word("to")],
            DataProduct::IndexDaily => &[Word("symbols"), Word("from")],
            DataProduct::Constituents => &[Word("symbols")],
            DataProduct::Registered(_) => &[Word("symbols")],
        }
    }
}

/// One requirement of [`DataProduct::requires`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    Word(&'static str),
    /// At least one of the words.
    OneOf(&'static [&'static str]),
}

/// What a broker trades and serves, per asset class.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct CapabilityMatrix {
    pub equity: AssetCapability,
    pub option: AssetCapability,
    pub future: AssetCapability,
    pub crypto: AssetCapability,
    /// Absent in a declaration written before the class: no venue trades it.
    #[serde(default)]
    pub future_option: AssetCapability,
}

impl CapabilityMatrix {
    /// An index or forex, which no venue orders, answers the empty capability.
    pub fn get(&self, class: InstrumentClass) -> &AssetCapability {
        static NONE: LazyLock<AssetCapability> = LazyLock::new(Default::default);
        match class {
            InstrumentClass::Equity => &self.equity,
            InstrumentClass::Option => &self.option,
            InstrumentClass::Future => &self.future,
            InstrumentClass::Crypto => &self.crypto,
            InstrumentClass::FutureOption => &self.future_option,
            InstrumentClass::Index | InstrumentClass::Forex => &NONE,
        }
    }

    /// The classes whose `trade` is true, in field order.
    pub fn traded(&self) -> Vec<InstrumentClass> {
        InstrumentClass::ORDERABLE
            .into_iter()
            .filter(|class| self.get(*class).trade)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intent::{
        Adjust, AdjustTo, Constraints, Exec, Instrument, OcaMode, Side, Stop, Tif, Tranche,
    };
    use rust_decimal::Decimal;

    /// An option's intraday bars take `regular` or `extended`, and the vendor
    /// is asked that session; any other ask, and a daily bar, view `regular`.
    #[test]
    fn an_options_intraday_bars_keep_the_extended_session() {
        use EquitySession::{Extended, H24, Post, Pre, Regular};
        let option = InstrumentClass::Option;
        let views = |tf| [Regular, Extended, H24, Pre, Post].map(|s| s.for_bars(option, tf));
        assert_eq!(
            views(Timeframe::OneMinute),
            [Regular, Extended, Regular, Regular, Regular]
        );
        assert_eq!(views(Timeframe::Daily), [Regular; 5]);
        assert_eq!(
            [Regular, Extended, H24, Pre, Post].map(|s| s.vendor(option)),
            [Regular, Extended, Regular, Regular, Regular]
        );
        assert_eq!(Extended.tape(option, Timeframe::OneMinute), Extended);
    }

    #[test]
    fn data_product_wire_is_its_serde_word() {
        for product in DataProduct::ALL {
            assert_eq!(serde_json::json!(product), product.wire(), "{product:?}");
            assert_eq!(DataProduct::of_wire(product.wire()), Some(product));
        }
        assert_eq!(DataProduct::of_wire("quote"), None);
    }

    /// Each core product's `Debug`, serde and wire forms, written out: a
    /// registered product opens the enum without moving any of them.
    #[test]
    fn core_products_keep_their_forms() {
        use DataProduct as P;
        let forms = [
            (P::Bars, "Bars", "bars"),
            (P::Trades, "Trades", "trades"),
            (P::Quotes, "Quotes", "quotes"),
            (P::Depth, "Depth", "depth"),
            (P::Chains, "Chains", "chains"),
            (P::CorporateActions, "CorporateActions", "corporate_actions"),
            (P::News, "News", "news"),
            (P::Screener, "Screener", "screener"),
            (P::Fundamentals, "Fundamentals", "fundamentals"),
            (P::Earnings, "Earnings", "earnings"),
            (P::Filings, "Filings", "filings"),
            (P::FilingSections, "FilingSections", "filing_sections"),
            (P::InsiderTrades, "InsiderTrades", "insider_trades"),
            (P::Holdings, "Holdings", "holdings"),
            (P::OwnershipStakes, "OwnershipStakes", "ownership_stakes"),
            (P::ExecutiveComp, "ExecutiveComp", "executive_comp"),
            (P::PoliticalTrades, "PoliticalTrades", "political_trades"),
            (P::Estimates, "Estimates", "estimates"),
            (P::Ratings, "Ratings", "ratings"),
            (P::Transcripts, "Transcripts", "transcripts"),
            (P::Search, "Search", "search"),
            (P::Statistics, "Statistics", "statistics"),
            (P::Imbalance, "Imbalance", "imbalance"),
            (P::Status, "Status", "status"),
            (P::Instrument, "Instrument", "instrument"),
            (P::Details, "Details", "details"),
            (P::Series, "Series", "series"),
            (P::Economic, "Economic", "economic"),
            (P::Ipos, "Ipos", "ipos"),
            (P::IndexDaily, "IndexDaily", "index_daily"),
            (P::Constituents, "Constituents", "constituents"),
            (P::OptionFlow, "OptionFlow", "option_flow"),
        ];
        for (p, debug, word) in forms {
            assert_eq!(
                (
                    format!("{p:?}"),
                    serde_json::to_string(&p).unwrap(),
                    p.wire()
                ),
                (debug.to_string(), format!("\"{word}\""), word)
            );
            assert_eq!(
                serde_json::from_str::<P>(&format!("\"{word}\"")).unwrap(),
                p
            );
        }
    }

    fn levels() -> SchemaRef {
        use arrow::datatypes::{Field, Schema};
        Arc::new(Schema::new(vec![
            Field::new("ts_utc", DataType::Int64, false),
            Field::new("price", crate::read::DEC, false),
            Field::new("size", DataType::Float64, true),
        ]))
    }

    #[test]
    fn a_registered_product_is_one_product() {
        let words = [("depth_side".to_string(), "bid".to_string())];
        let p = DataProduct::register("toy.levels", "A toy ladder", &words, levels()).unwrap();
        assert_eq!(
            DataProduct::register("toy.levels", "A toy ladder", &words, levels()),
            Ok(p)
        );
        assert_eq!(p.wire(), "toy.levels");
        assert_eq!(DataProduct::of_wire("toy.levels"), Some(p));
        assert_eq!(format!("{p:?}"), "Registered(\"toy.levels\")");
        let json = serde_json::to_string(&p).unwrap();
        assert_eq!(json, "\"toy.levels\"");
        assert_eq!(serde_json::from_str::<DataProduct>(&json).unwrap(), p);
        assert_eq!(
            p.takes(),
            [
                "symbols",
                "from",
                "to",
                "limit",
                "at",
                "where",
                "sort_by",
                "depth_side"
            ]
        );
        assert_eq!(p.requires(), [Need::Word("symbols")]);
        let own = p.own().unwrap();
        assert_eq!(
            (own.description, own.words, own.defaults),
            ("A toy ladder", &["depth_side"][..], &["bid"][..])
        );
        assert!(DataProduct::Bars.own().is_none());
        assert!(DataProduct::register("index_daily", "", &[], levels()).is_err());
        let other = Arc::new(arrow::datatypes::Schema::new(vec![
            arrow::datatypes::Field::new("ts_utc", DataType::Int64, false),
        ]));
        assert_eq!(
            DataProduct::register("toy.levels", "", &[], other),
            Err("toy.levels is registered with other columns".into())
        );
        assert_eq!(DataProduct::of_wire("never.seen"), None);
        assert!(serde_json::from_str::<DataProduct>("\"never.seen\"").is_err());
    }

    /// A plugin's update registers its product again with the same columns
    /// and new schema metadata (`computed_by` names the version): the slot
    /// stays, and the newer declaration is the one served.
    #[test]
    fn an_update_with_the_same_columns_keeps_the_slot_and_takes_the_new_declaration() {
        let stamped = |version: &str| {
            Arc::new(arrow::datatypes::Schema::new_with_metadata(
                levels().fields().clone(),
                std::collections::HashMap::from([("computed_by".to_string(), version.to_string())]),
            ))
        };
        let p = DataProduct::register("toy.update", "First", &[], stamped("0.1.0")).unwrap();
        let words = [("depth_side".to_string(), "ask".to_string())];
        assert_eq!(
            DataProduct::register("toy.update", "Second", &words, stamped("0.2.0")),
            Ok(p)
        );
        let own = p.own().unwrap();
        assert_eq!(
            (
                own.description,
                own.words,
                own.defaults,
                own.schema.metadata()["computed_by"].as_str()
            ),
            ("Second", &["depth_side"][..], &["ask"][..], "0.2.0")
        );
        assert_eq!(
            p.takes(),
            [
                "symbols",
                "from",
                "to",
                "limit",
                "at",
                "where",
                "sort_by",
                "depth_side"
            ]
        );
    }

    #[test]
    fn a_row_is_held_to_its_columns() {
        use arrow::array::{Array, AsArray};
        use arrow::datatypes::{Date32Type, Field, Float64Type, Int64Type, Schema};
        let every = Arc::new(Schema::new(vec![
            Field::new("name", DataType::Utf8, false),
            Field::new("n", DataType::Int64, false),
            Field::new("x", DataType::Float64, false),
            Field::new("price", crate::read::DEC, false),
            Field::new("open", DataType::Boolean, false),
            Field::new("day", DataType::Date32, false),
            Field::new("note", DataType::Utf8, true),
        ]));
        let p = DataProduct::register("toy.every", "", &[], every).unwrap();
        let good = serde_json::json!({ "name": "a", "n": 5, "x": 1.5, "price": "20.51",
            "open": true, "day": "1970-01-03" });
        let batch = p.batch(&serde_json::json!([good])).unwrap();
        assert_eq!(batch.num_rows(), 1);
        assert_eq!(batch.column(0).as_string::<i32>().value(0), "a");
        assert_eq!(batch.column(1).as_primitive::<Int64Type>().value(0), 5);
        assert_eq!(batch.column(2).as_primitive::<Float64Type>().value(0), 1.5);
        assert_eq!(
            crate::read::dec_at(batch.column(3).as_primitive(), 0),
            Some(rust_decimal::Decimal::new(2051, 2))
        );
        assert!(batch.column(4).as_boolean().value(0));
        assert_eq!(batch.column(5).as_primitive::<Date32Type>().value(0), 2);
        assert!(batch.column(6).is_null(0));
        assert_eq!(p.batch(&serde_json::json!([])).unwrap().num_rows(), 0);

        // The bad row is second, so each refusal names row 1.
        let with = |key: &str, value: serde_json::Value| {
            let mut row = good.clone();
            if value.is_null() {
                row.as_object_mut().unwrap().remove(key);
            } else {
                row[key] = value;
            }
            serde_json::json!([good, row])
        };
        for (rows, why) in [
            (with("level", 1.into()), "row 1: no column level"),
            (with("n", serde_json::Value::Null), "row 1: n is missing"),
            (with("n", "5".into()), "row 1: n is not int"),
            (with("n", 1.5.into()), "row 1: n is not int"),
            (with("price", 20.51.into()), "row 1: price is not decimal"),
            (with("open", "true".into()), "row 1: open is not bool"),
            (with("day", "1970-1-3".into()), "row 1: day is not date"),
            (with("name", 1.into()), "row 1: name is not string"),
            (with("x", "1.5".into()), "row 1: x is not float"),
        ] {
            assert_eq!(p.batch(&rows).map(|_| ()), Err(why.to_string()));
        }
        assert!(DataProduct::Bars.batch(&serde_json::json!([])).is_err());
    }

    #[test]
    fn list_columns_convert_and_require_equal_lengths_per_row() {
        use arrow::array::{Array, AsArray};
        use arrow::datatypes::{Field, Float64Type, Int64Type, Schema};
        let list = |item| DataType::List(Arc::new(Field::new("item", item, false)));
        let nullable_item = Arc::new(Schema::new(vec![Field::new(
            "bad",
            DataType::List(Arc::new(Field::new("item", DataType::Float64, true))),
            false,
        )]));
        assert!(DataProduct::register("toy.bad_list", "", &[], nullable_item).is_err());

        let schema = Arc::new(Schema::new(vec![
            Field::new("ts_utc", DataType::Int64, false),
            Field::new("price", list(crate::read::DEC), false),
            Field::new("value", list(DataType::Float64), false),
            Field::new("counts", list(DataType::Int64), true),
        ]));
        let p = DataProduct::register("toy.profile", "", &[], schema).unwrap();
        let rows = serde_json::json!([
            { "ts_utc": 100, "price": ["100.25", "100.5"], "value": [1.5, -2.0], "counts": [10, 20] },
            { "ts_utc": 200, "price": [], "value": [], "counts": null },
        ]);
        let batch = p.batch(&rows).unwrap();
        assert_eq!(batch.num_rows(), 2);
        let prices = batch.column(1).as_list::<i32>();
        let p0 = prices.value(0);
        assert_eq!(
            crate::read::dec_at(p0.as_primitive(), 0),
            Some(rust_decimal::Decimal::new(10025, 2))
        );
        assert_eq!(
            crate::read::dec_at(p0.as_primitive(), 1),
            Some(rust_decimal::Decimal::new(1005, 1))
        );
        assert_eq!(prices.value(1).len(), 0);
        let vals = batch.column(2).as_list::<i32>();
        assert_eq!(
            vals.value(0).as_primitive::<Float64Type>().values(),
            &[1.5, -2.0]
        );
        let counts = batch.column(3).as_list::<i32>();
        assert_eq!(
            counts.value(0).as_primitive::<Int64Type>().values(),
            &[10, 20]
        );
        assert!(counts.is_null(1));

        let unequal = serde_json::json!([
            { "ts_utc": 100, "price": ["100.25", "100.5"], "value": [1.5] },
        ]);
        assert_eq!(
            p.batch(&unequal).map(|_| ()),
            Err(
                "row 0: price has 2 entries and value 1: lists in one row share a length"
                    .to_string()
            )
        );
        let bad_item = serde_json::json!([
            { "ts_utc": 100, "price": [100.25], "value": [1.5] },
        ]);
        assert_eq!(
            p.batch(&bad_item).map(|_| ()),
            Err("row 0: price is not list<decimal>".to_string())
        );
    }

    /// A product never requires a word it does not take (but `class`, which every
    /// product takes beside its own).
    #[test]
    fn a_product_requires_only_words_it_takes() {
        for product in DataProduct::ALL {
            let words = |need: &Need| match *need {
                Need::Word(word) => vec![word],
                Need::OneOf(words) => words.to_vec(),
            };
            for word in product.requires().iter().flat_map(words) {
                assert!(
                    word == "class" || product.takes().contains(&word),
                    "{product:?} requires {word}"
                );
            }
        }
    }

    /// A held chains read, one with `at`, starts where its client says.
    #[test]
    fn chains_take_from() {
        assert!(DataProduct::Chains.takes().contains(&"from"));
    }

    #[test]
    fn asset_capability_default_is_all_false() {
        let cap = AssetCapability::default();
        assert!(!cap.trade);
        assert!(!cap.data);
        assert!(!cap.multi_leg);
        assert!(!cap.index_underlyings);
    }

    #[test]
    fn order_coverage_default_is_empty() {
        let orders = AssetCapability::default().orders;
        assert!(orders.kinds.is_empty(), "{orders:?}");
        assert!(orders.tifs.is_empty(), "{orders:?}");
        assert_eq!(orders.sessions, SessionSet::none());
        assert!(!orders.notional && !orders.fractional);
        assert_eq!(orders.short, Tri::Unverified);
        assert!(orders.constraints.is_empty(), "{orders:?}");
        // A declaration written before the axis existed reads as that default.
        let before: AssetCapability = serde_json::from_value(serde_json::json!({
            "trade": true, "data": false, "multi_leg": false, "index_underlyings": false
        }))
        .unwrap();
        assert_eq!(before.orders, OrderCoverage::default());
    }

    #[test]
    fn missing_names_the_words_not_declared() {
        let orders = OrderCoverage {
            constraints: vec![ConstraintWord::AllOrNone],
            ..OrderCoverage::default()
        };
        let equity = |c: Constraints| OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "AAPL".into(),
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Limit(Decimal::ONE)),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: Some(c),
            chase: None,
        };
        let c = Constraints {
            all_or_none: true,
            book_only: true,
            ..Constraints::default()
        };
        assert_eq!(orders.missing(&equity(c)), [ConstraintWord::BookOnly]);
        assert!(orders.missing(&equity(Constraints::default())).is_empty());
    }

    /// A group's adjusted stop is a word the declaration must hold.
    #[test]
    fn missing_names_an_adjusted_stop() {
        let stop = Stop {
            price: Decimal::ONE,
            limit: None,
            adjust: Some(Adjust {
                at: Decimal::TWO,
                to: AdjustTo::Stop(Decimal::ONE),
            }),
        };
        let oto = OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "AAPL".into(),
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Limit(Decimal::TWO)),
            exits: vec![Tranche {
                qty: Decimal::ONE,
                take: None,
                stop,
                oca: OcaMode::default(),
            }],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        assert_eq!(
            OrderCoverage::default().missing(&oto),
            [ConstraintWord::Adjust]
        );
        let held = OrderCoverage {
            constraints: vec![ConstraintWord::Adjust],
            ..OrderCoverage::default()
        };
        assert!(held.missing(&oto).is_empty());
    }

    /// A price rule on another symbol is the venue's where it declares
    /// `activate`, Taji's where the class trades without it, refused else.
    #[test]
    fn holder_names_who_holds_an_activation() {
        use crate::intent::{Join, Predicate, VolumeRule};
        let spx = |price: i64| {
            Rule::Price(PriceRule {
                symbol: "SPX".into(),
                predicate: Predicate::Lt,
                price: Decimal::new(price, 0),
                join: Join::And,
                trigger: None,
                judge: None,
            })
        };
        let sell = |activate: Vec<Rule>| OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "SPY".into(),
            },
            side: Side::Sell,
            qty: Decimal::ONE,
            entry: Some(Exec::Market),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: Some(Constraints {
                activate,
                ..Constraints::default()
            }),
            chase: None,
        };
        let venue_held = AssetCapability {
            trade: true,
            orders: OrderCoverage {
                constraints: vec![ConstraintWord::Activate, ConstraintWord::ActivateAt],
                ..OrderCoverage::default()
            },
            ..AssetCapability::default()
        };
        let taji_held = AssetCapability {
            trade: true,
            ..AssetCapability::default()
        };
        assert_eq!(venue_held.activation(), Some(Holder::Venue));
        assert_eq!(taji_held.activation(), Some(Holder::Taji));
        assert_eq!(AssetCapability::default().activation(), None);

        assert_eq!(venue_held.holder(&sell(vec![spx(5000)])), Ok(Holder::Venue));
        assert_eq!(taji_held.holder(&sell(vec![spx(5000)])), Ok(Holder::Taji));
        assert_eq!(taji_held.holder(&sell(vec![])), Ok(Holder::Venue));
        assert_eq!(
            taji_held.holder(&sell(vec![spx(5000), spx(4900)])),
            Err("activate (Taji holds one price rule with no trigger)".into())
        );
        let volume = Rule::Volume(VolumeRule {
            symbol: "SPX".into(),
            predicate: Predicate::Gt,
            volume: 1,
            join: Join::And,
        });
        assert_eq!(
            taji_held.holder(&sell(vec![volume])),
            Err("activate_volume".into())
        );
        assert_eq!(
            AssetCapability::default().holder(&sell(vec![spx(5000)])),
            Err("activate".into())
        );
        assert_eq!(serde_json::json!(Holder::Taji), "taji");
    }

    /// A rule with `judge` is Taji's where the venue declares `activate`;
    /// the same rule without it, the venue's.
    #[test]
    fn judged_rule_is_tajis_where_the_venue_declares_activate() {
        use crate::intent::{Join, Predicate};
        use crate::supervisor::{Judge, QuoteSide};
        let buy = |judge: Option<Judge>| OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Market),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: Some(Constraints {
                activate: vec![Rule::Price(PriceRule {
                    symbol: "SPY".into(),
                    predicate: Predicate::Gte,
                    price: Decimal::ONE,
                    join: Join::And,
                    trigger: None,
                    judge,
                })],
                ..Constraints::default()
            }),
            chase: None,
        };
        let declaring = AssetCapability {
            trade: true,
            orders: OrderCoverage {
                constraints: vec![ConstraintWord::Activate, ConstraintWord::ActivateAt],
                ..OrderCoverage::default()
            },
            ..AssetCapability::default()
        };
        let mid = Some(Judge::Quote(QuoteSide::Mid));
        assert_eq!(declaring.holder(&buy(mid)), Ok(Holder::Taji));
        assert_eq!(declaring.holder(&buy(None)), Ok(Holder::Venue));
        assert_eq!(
            AssetCapability::default().holder(&buy(mid)),
            Err("activate".into()),
            "a class the account does not trade"
        );
    }

    /// The declared constraints are words on the wire, not a bool.
    #[test]
    fn order_coverage_constraints_are_words() {
        let orders = OrderCoverage {
            constraints: vec![ConstraintWord::AllOrNone, ConstraintWord::ActivateAt],
            ..OrderCoverage::default()
        };
        let value = serde_json::to_value(&orders).unwrap();
        assert_eq!(
            value["constraints"],
            serde_json::json!(["all_or_none", "activate_at"])
        );
        assert_eq!(
            serde_json::from_value::<OrderCoverage>(value).unwrap(),
            orders
        );
    }

    #[test]
    fn get_returns_the_matching_asset_capability() {
        let matrix = CapabilityMatrix {
            option: AssetCapability {
                trade: true,
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(matrix.get(InstrumentClass::Option).trade);
        assert!(!matrix.get(InstrumentClass::Equity).trade);
        assert!(!matrix.get(InstrumentClass::Future).trade);
        assert!(!matrix.get(InstrumentClass::Crypto).trade);
        assert!(!matrix.get(InstrumentClass::FutureOption).trade);
    }

    #[test]
    fn capability_matrix_round_trips_through_json() {
        let matrix = CapabilityMatrix {
            equity: AssetCapability {
                trade: true,
                data: true,
                multi_leg: false,
                index_underlyings: false,
                orders: OrderCoverage::default(),
            },
            option: AssetCapability {
                trade: true,
                data: true,
                multi_leg: true,
                index_underlyings: true,
                orders: OrderCoverage::default(),
            },
            future: AssetCapability {
                trade: false,
                data: true,
                multi_leg: false,
                index_underlyings: false,
                orders: OrderCoverage::default(),
            },
            ..Default::default()
        };
        let value = serde_json::to_value(&matrix).unwrap();
        let back: CapabilityMatrix = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(serde_json::to_value(&back).unwrap(), value);
        assert!(back.option.trade);
        assert!(back.option.multi_leg);
        assert!(!back.crypto.trade);
        let mut before = value;
        before.as_object_mut().unwrap().remove("future_option");
        let before: CapabilityMatrix = serde_json::from_value(before).unwrap();
        assert!(
            !before.future_option.trade,
            "a declaration without the class"
        );
    }

    #[test]
    fn defaults_are_unverified_not_no() {
        assert_eq!(Tri::default(), Tri::Unverified);
        assert_eq!(NativeBracket::default(), NativeBracket::Unverified);

        let matrix = ProtectionMatrix::default();
        for class in InstrumentClass::ORDERABLE {
            let p = matrix.get(class);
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

    #[test]
    fn protection_matrix_get_returns_the_matching_class() {
        let matrix = ProtectionMatrix {
            option: ProtectionCapability {
                resting_protective: RestingProtective::Yes,
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(
            matrix.get(InstrumentClass::Option).resting_protective,
            RestingProtective::Yes
        );
        for class in [
            InstrumentClass::Equity,
            InstrumentClass::Future,
            InstrumentClass::Crypto,
            InstrumentClass::FutureOption,
        ] {
            assert_eq!(
                matrix.get(class).resting_protective,
                RestingProtective::Unverified,
                "{class:?}"
            );
        }
    }

    #[test]
    fn protection_matrix_round_trips_through_json() {
        let matrix = ProtectionMatrix {
            equity: ProtectionCapability {
                native_bracket: NativeBracket::BracketNative,
                bracket_depth: Some(1),
                oco: true,
                resting_protective: RestingProtective::Yes,
                duplicate_protective_ok: Tri::No,
            },
            option: ProtectionCapability {
                native_bracket: NativeBracket::None,
                bracket_depth: None,
                oco: false,
                // The scope carrier on the wire: a `Scoped` cell round-trips
                // its four axes or fails to deserialize at all.
                resting_protective: RestingProtective::Scoped(ProtectiveScope {
                    direction: DirectionScope::SellToCloseOnly,
                    structure: StructureScope::SingleLegOnly,
                    sessions: SessionSet::regular_only(),
                    entry_window: Some(EntryWindowEt {
                        open_min: 585,
                        close_min: 960,
                    }),
                }),
                duplicate_protective_ok: Tri::Unverified,
            },
            future: ProtectionCapability {
                native_bracket: NativeBracket::NotApplicable,
                ..Default::default()
            },
            // Malformed on purpose: BracketNative with no usable depth stays
            // representable, and `residency::tier` compiles it to
            // SUPERVISED-ONLY.
            crypto: ProtectionCapability {
                native_bracket: NativeBracket::BracketNative,
                bracket_depth: Some(0),
                ..Default::default()
            },
            ..Default::default()
        };
        let value = serde_json::to_value(matrix).unwrap();
        let back: ProtectionMatrix = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(back, matrix);
        assert_eq!(serde_json::to_value(back).unwrap(), value);
        assert_eq!(value["equity"]["native_bracket"], "BracketNative");
        assert_eq!(value["equity"]["resting_protective"], "Yes");
        assert_eq!(
            value["option"]["resting_protective"]["Scoped"]["direction"],
            "SellToCloseOnly"
        );
        assert!(
            !value["option"]["resting_protective"]["Scoped"]["sessions"]["24h"]
                .as_bool()
                .expect("the session axis serializes as bools")
        );
        assert_eq!(value["future"]["native_bracket"], "NotApplicable");
        assert_eq!(value["crypto"]["bracket_depth"], 0);
    }

    /// The wire-level half: a declaration that says nothing says
    /// `Unverified`, never `No`.
    #[test]
    fn empty_json_object_deserializes_all_unverified() {
        let matrix: ProtectionMatrix = serde_json::from_value(serde_json::json!({})).unwrap();
        for class in InstrumentClass::ORDERABLE {
            let p = matrix.get(class);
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

    /// The carrier's enforcement mechanism, on the wire: a `Scoped` cell
    /// missing an axis is a partial scope, and a partial scope must fail loudly
    /// rather than deserialize into a silently widened `Yes`. `entry_window` is
    /// deliberately NOT the omitted field -- serde reads a missing `Option` as
    /// `None`, which is the axis's own "any time the venue is open" value, so
    /// only a non-optional axis demonstrates the refusal.
    #[test]
    fn a_partial_scope_fails_deserialization_rather_than_widening() {
        let partial = serde_json::json!({
            "equity": { "resting_protective": { "Scoped": {
                "direction": "Any",
                "sessions": { "regular": true, "extended": false, "24h": false },
                "entry_window": null
            }}}
        });
        assert!(
            serde_json::from_value::<ProtectionMatrix>(partial).is_err(),
            "a scope with no structure axis must not deserialize"
        );
    }

    #[test]
    fn session_set_contains_reads_the_closed_axis() {
        let ro = SessionSet::regular_only();
        assert!(ro.contains(EquitySession::Regular));
        assert!(!ro.contains(EquitySession::Extended));
        assert!(!ro.contains(EquitySession::H24));
        for s in [
            EquitySession::Regular,
            EquitySession::Extended,
            EquitySession::H24,
        ] {
            assert!(SessionSet::all().contains(s), "{s:?}");
        }
    }
}
