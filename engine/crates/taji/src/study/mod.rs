//! Studies: given a set of events, what happened after each, against what
//! happens at every eligible bar. The statistic is computed here and nowhere
//! else (C1), so the floor, the variant count and the verdict's bar hold for
//! every study whoever wrote its definition. [`stat`] is that statistic as
//! pure functions over outcomes the runner measured: an [`Event`] per event,
//! judged at its bar's close and keyed by its entry bar's start, so events on
//! different symbols entering on one bar pool into one period; and one per
//! eligible bar per symbol for the base rate, each judged alone. [`run`] turns a
//! [`Spec`] into those outcomes off each symbol's closed bars and stores the
//! study at `<desk>/studies/<id>.json`; [`card`] is what it answers.
//! [`path`] is what a `path` measure, a `touches` hit and the `session`
//! horizon read off a symbol's bars, and the path summary on a card;
//! [`events`] reads a product's rows as events. [`needs`] is what a spec
//! reads, which readiness judges and a gap names; [`ranked_needs`] adds a
//! rank study's table's. [`compare`] prices a trade idea's candidate
//! instruments over a study's session paths.

pub mod card;
pub mod compare;
pub mod events;
pub mod feature;
pub mod near;
pub mod path;
pub mod run;
pub mod runs;
pub mod stat;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use taji_brokerage::{InstrumentClass, Subject};
use taji_pane_layout::Trigger;
use taji_plugin::{Fresh, Need};
use taji_types::Row;

/// A study's body: the events, what is measured after each, and over what.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    pub events: Events,
    /// `forward` when unset.
    #[serde(default)]
    pub measure: Option<Measure>,
    /// `up`, `down`, `exceeds` or `touches`; `up` when unset. For
    /// `excursion` and `path`, the side held: `down` runs in favour as price
    /// falls.
    #[serde(default)]
    pub hit: Option<Hit>,
    /// Bars after entry, or `"session"`; `[1, 5, 20]` when unset. A `path`'s
    /// is its span's `after`, or `"session"`: scored to its session's close,
    /// the path drawn only where its span ends inside that session.
    #[serde(default)]
    pub horizons: Option<Horizons>,
    /// Each return less this symbol's over the same bars.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    pub benchmark: Option<Subject>,
    /// `exceeds`: the size a return must pass.
    #[serde(default)]
    pub threshold: Option<Threshold>,
    /// Each scores the events apart by a feature above a figure at the entry
    /// bar, beside the whole.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub splits: Vec<SplitBy>,
    /// Each keeps only the events whose feature at the entry bar is on its
    /// side, one unread dropped; the base rate stays every eligible bar.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub only: Vec<Only>,
    /// The features the counted days most like today are found on; one
    /// symbol only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub near: Vec<Feature>,
    /// A bin's width in the symbol's price units: each row's
    /// distribution of moves; one symbol only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bins: Option<f64>,
    /// The span's start, UTC seconds; every bar held when unset.
    #[serde(default)]
    pub from_utc: Option<i64>,
    /// The span's end, UTC seconds; now when unset.
    #[serde(default)]
    pub to_utc: Option<i64>,
    /// The study this one varies: every study sharing its lineage counts as
    /// a variant, and the verdict's bar is divided by their count. Unset,
    /// the newest study on this desk asking the same question over the same
    /// symbols: the same playbook, else the same events kind naming the same
    /// product, table or trigger, the trigger's numbers aside.
    #[serde(default)]
    pub revises: Option<String>,
    /// A recipe's name for the study.
    #[serde(default, rename = "as", skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The variants of this study's lineage counted elsewhere: they divide
    /// the bar as if run here. Not beside `revises`: a revision takes its
    /// root's.
    #[serde(default, skip_serializing_if = "uncarried")]
    pub carried: Option<u32>,
    /// Each row lists every case at any n, with no mean, quantiles or edge:
    /// what a playbook whose card leads with `each_event` runs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub each_event: bool,
}

fn uncarried(carried: &Option<u32>) -> bool {
    carried.is_none_or(|n| n == 0)
}

impl Spec {
    /// The symbols the study reads, in first-named order.
    #[must_use]
    pub fn symbols(&self) -> Vec<Subject> {
        let mut out: Vec<Subject> = Vec::new();
        let named: Vec<&Subject> = match &self.events {
            Events::Trigger {
                symbols: Some(symbols),
                ..
            } => symbols.iter().collect(),
            Events::Trigger { trigger, .. } => match &**trigger {
                Trigger::Level { symbol, .. } => vec![symbol],
                Trigger::Instant { .. } => Vec::new(),
            },
            Events::List { list, .. } => list.iter().map(|l| &l.symbol).collect(),
            Events::Product { symbols, .. } => symbols.iter().collect(),
            // Known only once each period is ranked.
            Events::Rank(_) => Vec::new(),
        };
        for symbol in named {
            if !out.contains(symbol) {
                out.push(symbol.clone());
            }
        }
        out
    }

    /// Every feature the spec reads: its `splits`', then its `only`'s, then
    /// its `near`'s, each in order.
    pub fn reads(&self) -> impl Iterator<Item = &FeatureOf> {
        (self.splits.iter().map(|s| &s.of))
            .chain(self.only.iter().map(|o| &o.of))
            .chain(self.near.iter().map(|f| &f.of))
    }

    /// Every product it reads besides bars: its events', then each trigger's
    /// product operands, then its features' product and distance columns.
    pub fn products(&self) -> impl Iterator<Item = ProductRead<'_>> {
        let events = match &self.events {
            Events::Product { product, .. } => Some(ProductRead {
                product,
                words: None,
                on: None,
            }),
            _ => None,
        };
        fn column<'a>(
            column: &'a taji_pane_layout::ProductColumn,
            on: Option<&'a Subject>,
        ) -> ProductRead<'a> {
            ProductRead {
                product: &column.name,
                words: Some(&column.words),
                on,
            }
        }
        let operands =
            (self.triggers().flat_map(Trigger::operands)).filter_map(move |one| match one {
                taji_pane_layout::Operand::Product { product } => Some(column(product, None)),
                _ => None,
            });
        let features = self.reads().filter_map(|of| match of {
            FeatureOf::Product { product: c, on } | FeatureOf::Distance { distance: c, on } => {
                Some(column(c, on.as_ref()))
            }
            _ => None,
        });
        events.into_iter().chain(operands).chain(features)
    }

    /// Every trigger the spec replays: its events', then its features'.
    pub fn triggers(&self) -> impl Iterator<Item = &Trigger> {
        let events = match &self.events {
            Events::Trigger { trigger, .. } => Some(&**trigger),
            _ => None,
        };
        events
            .into_iter()
            .chain(self.reads().filter_map(|of| match of {
                FeatureOf::Trigger(trigger) => Some(&**trigger),
                _ => None,
            }))
    }
}

/// A product a spec reads ([`Spec::products`]).
pub struct ProductRead<'a> {
    /// Its word, `<plugin>.<product>` or a hub word.
    pub product: &'a str,
    /// A column's words; none on its events'.
    pub words: Option<&'a std::collections::BTreeMap<String, serde_json::Value>>,
    /// The symbol a feature reads it on; the spec's own when `None`.
    pub on: Option<&'a Subject>,
}

/// What `spec` reads, derived from it so the list cannot disagree with what
/// runs: closed bars from `from_utc` on each class its symbols and its
/// benchmark are of, its event product's rows on its symbols' classes, and
/// each feature's read on its symbol's class, a product's naming none on its
/// symbols'. A spec naming no symbol needs them on no class of its own.
#[must_use]
pub fn needs(spec: &Spec) -> Vec<Need> {
    let back = back(spec.from_utc);
    let product = match &spec.events {
        Events::Product { product, .. } => Some(product.as_str()),
        _ => None,
    };
    let need = |product: &str, class: Option<&str>| Need {
        product: product.to_owned(),
        span: "history".to_owned(),
        class: class.map(str::to_owned),
        fields: Vec::new(),
        back: back.clone(),
        fresh: Some(Fresh::Close),
        optional: false,
    };
    let class = |symbol: &Subject| symbol.class().map(InstrumentClass::wire);
    let mut events: Vec<Option<&str>> = spec.symbols().iter().map(class).collect();
    if events.is_empty() {
        events.push(None);
    }
    let mut out: Vec<Need> = Vec::new();
    let wanted = (events.iter())
        .flat_map(|&at| std::iter::once(need("bars", at)).chain(product.map(|p| need(p, at))))
        .chain(spec.benchmark.iter().map(|b| need("bars", class(b))))
        .chain(spec.reads().flat_map(|of| match of {
            FeatureOf::Close { symbol, .. } => vec![need("bars", class(symbol))],
            FeatureOf::Product {
                product: column,
                on,
            }
            | FeatureOf::Distance {
                distance: column,
                on,
            } => match on {
                Some(on) => vec![need(&column.name, class(on))],
                None => events.iter().map(|&at| need(&column.name, at)).collect(),
            },
            FeatureOf::Time
            | FeatureOf::Gap
            | FeatureOf::Trend(_)
            | FeatureOf::Trigger(_)
            | FeatureOf::Column { .. } => Vec::new(),
        }));
    for one in wanted {
        if !out.contains(&one) {
            out.push(one);
        }
    }
    out
}

/// [`needs`] of a rank study replaying `table`'s spec: what the table reads
/// beside its own, once each.
#[must_use]
pub fn ranked_needs(spec: &Spec, table: &crate::table::Spec) -> Vec<Need> {
    let mut out = needs(spec);
    for need in crate::table::needs(table) {
        if !out.contains(&need) {
            out.push(need);
        }
    }
    out
}

/// A need's `back` for a span starting at `from_utc`: its UTC day.
#[must_use]
pub fn back(from_utc: Option<i64>) -> Option<String> {
    (from_utc.and_then(|utc| jiff::Timestamp::from_second(utc).ok()))
        .map(|at| at.strftime("%Y-%m-%d").to_string())
}

/// Where a study's events come from.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum Events {
    /// Every closed bar at whose close `trigger` holds, as the watch pass
    /// judges it (correction 1): knowable at that bar's close.
    Trigger {
        trigger: Box<Trigger>,
        /// The symbols it is replayed on; the trigger's own when unset.
        #[serde(default)]
        #[schemars(with = "Option<Vec<String>>")]
        symbols: Option<Vec<Subject>>,
        /// The bars' interval word (`D`, `1h`); the trigger's `interval`,
        /// else `D`, when unset.
        #[serde(default)]
        timeframe: Option<String>,
    },
    /// Events the agent named, each knowable at its `at_utc`; the card reads
    /// `Events chosen by your agent.`
    List {
        list: Vec<Listed>,
        /// The bars' interval word; `D` when unset.
        #[serde(default)]
        timeframe: Option<String>,
    },
    /// The rows of `product` that pass `where`, each
    /// knowable at its `knowable_utc`, a tick row at its `ts_init`. A row
    /// naming no symbol (`economic`) is an event on every one of `symbols`.
    Product {
        /// The product whose rows are the events: `earnings`, `economic`,
        /// `statistics`, or a plugin's.
        product: String,
        /// Each column's test; a row passes when every one holds.
        #[serde(default, rename = "where")]
        filter: std::collections::BTreeMap<String, events::Compare>,
        /// The symbols measured; an `economic` row is an event on each.
        #[schemars(with = "Vec<String>")]
        symbols: Vec<Subject>,
        /// The bars' interval word; `D` when unset.
        #[serde(default)]
        timeframe: Option<String>,
    },
    /// A ranked table's top rows at each period's first session open, the
    /// table computed and ranked as of that instant.
    Rank(Ranked),
}

/// By key: `trigger`, `list`, `product`, else a rank.
impl<'de> Deserialize<'de> for Events {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Row::read(deserializer, |mut row| {
            Ok(if row.has("trigger") {
                Self::Trigger {
                    trigger: row.take("trigger")?,
                    symbols: row.opt("symbols")?,
                    timeframe: row.opt("timeframe")?,
                }
            } else if row.has("list") {
                Self::List {
                    list: row.take("list")?,
                    timeframe: row.opt("timeframe")?,
                }
            } else if row.has("product") {
                Self::Product {
                    product: row.take("product")?,
                    filter: row.opt("where")?.unwrap_or_default(),
                    symbols: row.take("symbols")?,
                    timeframe: row.opt("timeframe")?,
                }
            } else {
                Self::Rank(row.rest()?)
            })
        })
    }
}

/// Events a ranked table picks: its `top` rows `each` period, one period a
/// group however many symbols it spans.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ranked {
    /// A ranked table on this desk, by id: its spec and rank are replayed.
    pub rank: String,
    /// How many of the highest scores are events each period; a null score is none.
    pub top: usize,
    pub each: Each,
    /// The bars' interval word; `D` when unset.
    #[serde(default)]
    pub timeframe: Option<String>,
}

/// How often a rank study ranks: at the first session open of each, on the
/// US equity calendar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Each {
    /// An ISO week, Monday first.
    Week,
    Month,
    Quarter,
    Year,
}

/// The size an `exceeds` return must pass.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Threshold {
    /// A fraction: 0.02 is 2%.
    Figure(f64),
    /// A column of the event's own row, a fraction; its base rate is its
    /// symbol's bars judged at that same threshold.
    Column {
        /// The row's column.
        column: String,
        /// The column is a volatility annualised over this many of the
        /// study's bars (252 for daily equities): each horizon's threshold is
        /// it × √(horizon ÷ per_year).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        per_year: Option<f64>,
    },
}

/// One event the agent named.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "ListedEvent")]
#[serde(deny_unknown_fields)]
pub struct Listed {
    /// The item, `kind:key`.
    #[schemars(with = "String")]
    pub symbol: Subject,
    /// When it was knowable, UTC seconds.
    pub at_utc: i64,
    /// Events sharing a group are one period, entering on the group's
    /// earliest entry bar: one cycle, however many symbols it spans.
    #[serde(default)]
    pub group: Option<String>,
}

/// What is measured from each entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Measure {
    /// `close[e+h] / close[e] - 1`.
    Forward,
    /// `close[e+h-1] / close[e-1] - 1`: the move across the event itself.
    Window,
    /// How far price ran for and against within the horizon.
    Excursion,
    /// The return at each offset from `before` bars ahead of entry to `after`
    /// bars past it, with its runs, extremes and drawdown;
    /// scored on the return `after` bars out.
    Path {
        /// `[before, after]`, in bars.
        span: [usize; 2],
    },
}

/// A spec's horizons: bars after entry, or each entry's session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Horizons {
    Bars(Vec<usize>),
    /// From entry to that session's close, one period per session. Measured
    /// close to close, so an entry on its session's last bar has no
    /// `forward` outcome, nor any on daily bars; `window` has one.
    Session(SessionWord),
}

/// The word `"session"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SessionWord {
    Session,
}

/// One of a spec's `splits`: the events scored apart by a feature above a
/// figure.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SplitBy {
    /// The feature compared.
    pub of: FeatureOf,
    /// Holds where the feature is above this.
    pub above: f64,
    /// The side above, then at or below; the kernel's words when unset.
    #[serde(default, rename = "as", skip_serializing_if = "Option::is_none")]
    pub sides: Option<[String; 2]>,
}

/// One of a spec's `only`: the events kept by a feature above a figure.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Only {
    /// The feature compared.
    pub of: FeatureOf,
    /// The figure it is compared with.
    pub above: f64,
    /// `true` keeps the events where the feature is above `above`; `false`,
    /// those at or below it.
    #[serde(default = "holds", skip_serializing_if = "is_true")]
    pub holds: bool,
}

fn holds() -> bool {
    true
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_true(holds: &bool) -> bool {
    *holds
}

/// A feature the days most like today are found on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Feature {
    /// What is read.
    pub of: FeatureOf,
    /// Its name on the card; the kernel's words when unset.
    #[serde(default, rename = "as", skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// A number at each bar of the study's symbol, as it stood at that bar's
/// close, or at each event off its own row. A feature naming no symbol reads
/// the study's own.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FeatureOf {
    /// Minutes from its session's first bar held to its start.
    Time,
    /// Its session's first open over the prior session's last close, less 1.
    Gap,
    /// Its close over the close this many bars before, less 1.
    Trend(usize),
    /// Another symbol's close: its last `timeframe` bar ending at or before
    /// this bar's end, in the study's session, read as its bars are.
    Close {
        /// The item, `kind:key`.
        #[schemars(with = "String")]
        symbol: Subject,
        /// The bars' interval word (`D`: the last session's close); the
        /// study's when unset.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeframe: Option<String>,
    },
    /// 1 where the trigger holds at the bar's close, as a study's trigger
    /// events are judged, else 0: replayed on the study's symbol and bars,
    /// so its `symbol` is one the study reads. Compared above a figure in
    /// `[0, 1)`.
    Trigger(Box<Trigger>),
    /// A product's column: the newest row knowable by the bar's end.
    #[serde(untagged)]
    Product {
        product: taji_pane_layout::ProductColumn,
        /// The symbol whose rows are read; the study's when unset.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "Option<String>")]
        on: Option<Subject>,
    },
    /// Its close less a product's price column, read as `product` is.
    #[serde(untagged)]
    Distance {
        distance: taji_pane_layout::ProductColumn,
        /// The symbol whose rows are read; the study's when unset.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "Option<String>")]
        on: Option<Subject>,
    },
    /// A column of the event's own row, with product events; a null is
    /// unread. Not in `near`.
    #[serde(untagged)]
    Column {
        /// The row's column.
        column: String,
    },
}

/// By key, so each refusal is its member's own: a word, `trend`, `close`,
/// `trigger`, `column`, or `product` or `distance` with their `on`.
impl<'de> Deserialize<'de> for FeatureOf {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error as _;
        const WORDS: &[&str] = &[
            "time", "gap", "trend", "close", "product", "distance", "trigger", "column",
        ];
        match serde_json::Value::deserialize(deserializer)? {
            serde_json::Value::String(word) => match word.as_str() {
                "time" => Ok(Self::Time),
                "gap" => Ok(Self::Gap),
                _ => Err(D::Error::unknown_variant(&word, WORDS)),
            },
            row => Row::read(row, |mut row| {
                let (feature, keys): (Self, &'static [&'static str]) = if row.has("product") {
                    let (product, on) = (row.take("product")?, row.opt("on")?);
                    (Self::Product { product, on }, &["product", "on"])
                } else if row.has("distance") {
                    let (distance, on) = (row.take("distance")?, row.opt("on")?);
                    (Self::Distance { distance, on }, &["distance", "on"])
                } else if row.has("trigger") {
                    (Self::Trigger(row.take("trigger")?), &["trigger"])
                } else if row.has("column") {
                    (
                        Self::Column {
                            column: row.take("column")?,
                        },
                        &["column"],
                    )
                } else if row.has("trend") {
                    (Self::Trend(row.take("trend")?), &["trend"])
                } else if row.has("close") {
                    let close = row.take::<serde_json::Value>("close")?;
                    let feature = Row::read(close, |mut close| {
                        let (symbol, timeframe) = (close.take("symbol")?, close.opt("timeframe")?);
                        close.end(&["symbol", "timeframe"])?;
                        Ok(Self::Close { symbol, timeframe })
                    })?;
                    (feature, &["close"])
                } else {
                    row.end(WORDS)?;
                    return Err(serde_json::Error::custom("a feature names what it reads"));
                };
                row.end(keys)?;
                Ok(feature)
            })
            .map_err(D::Error::custom),
        }
    }
}

impl FeatureOf {
    /// The event's own row's column a `column` feature reads: the one
    /// feature read at each event, not at every bar.
    #[must_use]
    pub fn column(&self) -> Option<&str> {
        match self {
            Self::Column { column } => Some(column),
            _ => None,
        }
    }
}

/// The spread quoted at an event's entry: a round trip's cost at half each way.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct QuotedSpread {
    /// Ask less bid, in price units on the study's split-adjusted bars'
    /// basis; absent where the symbol's splits were not read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<f64>,
    /// `points` ÷ the quote's mid: a fraction.
    pub ret: f64,
}

/// One event on one symbol.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Event {
    /// The entry bar's start, unix seconds: the first bar starting at or
    /// after the event's knowable instant ([`stat::entry`]).
    pub at: i64,
    /// Per horizon, in the study's horizon order; `None` where the horizon
    /// does not fit inside the study's `[from, to]` or the bars held.
    pub outcomes: Vec<Option<Outcome>>,
    /// From a row whose source stated its time, which Taji cannot check
    /// (`stated`, a kernel column of a plugin's product).
    pub stated: bool,
    /// The first horizon's outcome among the unstated events alone, one
    /// position at a time as though no stated event were held: what the
    /// count since Keep pools ([`stat::since_kept`]). `None` for a stated
    /// event.
    pub observed: Option<Outcome>,
    /// The spread quoted at its entry, where one was read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<QuotedSpread>,
    /// An earnings report's move its options implied at the base session's
    /// close, a fraction, where the recorder held that chain.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub implied: Option<f64>,
}

/// What one event did over one horizon.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, JsonSchema)]
pub struct Outcome {
    /// The measure's return ([`stat::forward`], [`stat::window`]), less the
    /// benchmark's over the same bars where one is set.
    pub ret: f64,
    /// `excursion`: the largest run in favour and against; 0 otherwise.
    pub favour: f64,
    pub against: f64,
    /// `exceeds`: the size the return must pass, as given, or a row's
    /// annualised column scaled to the bars this outcome spans.
    pub threshold: f64,
    /// `touches`: price traded through the level within the horizon, or
    /// under `closes` closed past it.
    pub touched: bool,
    /// `touches`: the lowest and highest price reached from the measure's
    /// first close through the horizon, under `closes` the lowest and highest
    /// close, each as its distance from that first close (price ÷ close − 1).
    pub reach: [f64; 2],
    /// `touches`: the level tested, as its distance from the same close; a
    /// base bar's is unread.
    pub level: f64,
    /// Under a threshold column or `touches`, the share of its symbol's base
    /// bars that hit at this event's own threshold or distance
    /// ([`stat::Base::judge`]); `None` for a base bar and any other hit.
    pub usual: Option<f64>,
    /// The move from the measure's first close to its last, in price units.
    pub points: f64,
}

/// What a hit is, judged on a period's mean outcome.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Hit {
    /// The return is above zero.
    Up,
    /// The return is below zero.
    Down,
    /// The return's size is above the threshold.
    Exceeds,
    /// The `excursion` measure's: the run in favour was larger than the run against.
    Excursion,
    /// Price traded through `level` within the horizon, in most of the
    /// period's events. Each event's base rate is the share of its symbol's
    /// session opens from which price went as far as the level stood from
    /// that event's own first close.
    Touches {
        level: Level,
        /// `below`/`above`: a hit is a close from entry through the horizon
        /// past the level that side; unset, price traded through it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        closes: Option<Closes>,
    },
}

/// The side a `touches` close is judged on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Closes {
    /// A close under the level.
    Below,
    /// A close over the level.
    Above,
}

/// The price a `touches` hit tests.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "TouchLevel")]
#[serde(untagged)]
pub enum Level {
    Figure(f64),
    /// A price column of the event's own row: `prior_close` of a
    /// `taji.sessions` row is its gap's fill. With trigger events, a product
    /// column the trigger reads, as of the event's bar: the wall it crossed.
    Column {
        column: String,
    },
}

/// How long an event is followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Horizon {
    /// This many bars.
    Bars(usize),
    /// From entry to that session's close.
    Session,
}

/// When an earnings row's report fell against the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Timing {
    /// Before the market opens.
    Bmo,
    /// After the market closes.
    Amc,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn spec(body: serde_json::Value) -> Spec {
        serde_json::from_value(body).expect("a spec")
    }

    /// A trigger it does not read is refused with that trigger's fault. A
    /// feature naming no symbol reads the study's own: an `on` beside it is
    /// refused, not read as the study's and labelled as asked.
    #[test]
    fn a_member_the_spec_cannot_read_is_refused_with_its_own_fault() {
        let said = serde_json::from_value::<Events>(json!({
            "trigger": {"symbol": "equity:SPY", "when": "crosses_up",
                        "of": {"indicator": {"name": "rsi", "plot": "rsi"}},
                        "price": 3, "session": "regular"},
            "symbols": ["equity:SPY"],
        }))
        .unwrap_err()
        .to_string();
        assert!(said.contains("missing field `params`"), "{said}");

        let listed = json!({"list": [{"symbol": "equity:AAPL", "at_utc": 0}]});
        let gap = json!({"of": "gap", "on": "index:$VIX"});
        let trend = json!({"of": {"trend": 3, "on": "index:$VIX"}, "above": 0});
        let own = "unknown field `on`";
        for (member, feature, fault) in [
            ("splits", &gap, own),
            ("only", &gap, own),
            ("near", &gap, own),
            ("splits", &trend, "unknown field `on`, expected `trend`"),
        ] {
            let mut body = json!({"events": listed});
            body[member] = json!([feature]);
            if member != "near" {
                body[member][0]["above"] = json!(0);
            }
            let said = serde_json::from_value::<Spec>(body)
                .unwrap_err()
                .to_string();
            assert!(said.contains(fault), "{member}: {said}");
        }
    }

    #[test]
    fn a_specs_needs_are_its_bars_and_rows_on_each_class_it_reads() {
        let need = |product: &str, class: &str| Need {
            product: product.into(),
            span: "history".into(),
            class: Some(class.into()),
            fields: Vec::new(),
            back: Some("2023-06-01".into()),
            fresh: Some(Fresh::Close),
            optional: false,
        };
        assert_eq!(
            needs(&spec(json!({
                "events": {"product": "earnings", "symbols": ["equity:AAPL", "equity:MSFT"]},
                "benchmark": "index:SPX",
                "from_utc": 1_685_577_600,
            }))),
            [
                need("bars", "equity"),
                need("earnings", "equity"),
                need("bars", "index")
            ]
        );

        let listed = json!({"list": [{"symbol": "equity:AAPL", "at_utc": 0}]});
        let closes = json!({
            "events": listed,
            "splits": [{"of": {"close": {"symbol": "index:VIX"}}, "above": 20}, {"of": "time", "above": 4}],
            "near": [{"of": {"close": {"symbol": "index:VIX"}}}, {"of": {"close": {"symbol": "crypto:BTC/USD"}}}],
        });
        assert_eq!(
            spec(closes.clone()).symbols(),
            [crate::it("equity:AAPL")],
            "a feature's symbol is no event's"
        );
        for (case, body, want) in [
            (
                "a close's symbol, once",
                closes,
                vec![("bars", "equity"), ("bars", "index"), ("bars", "crypto")],
            ),
            (
                "a column on its `on`'s class, else the study's",
                products(),
                vec![
                    ("bars", "equity"),
                    ("cboe-daily.index_daily", "index"),
                    ("fake.levels", "equity"),
                ],
            ),
            (
                "a column naming no symbol, on each symbol's class",
                json!({
                    "events": {"list": [{"symbol": "equity:AAPL", "at_utc": 0}, {"symbol": "index:SPX", "at_utc": 0}]},
                    "splits": [{"of": {"product": {"name": "fake.levels", "column": "net"}}, "above": 0}],
                }),
                vec![
                    ("bars", "equity"),
                    ("bars", "index"),
                    ("fake.levels", "equity"),
                    ("fake.levels", "index"),
                ],
            ),
            (
                "an only, as a split",
                narrowed(),
                vec![
                    ("bars", "equity"),
                    ("fake.levels", "index"),
                    ("bars", "index"),
                ],
            ),
        ] {
            let read = needs(&spec(body));
            let read: Vec<(&str, Option<&str>)> = (read.iter())
                .map(|n| (n.product.as_str(), n.class.as_deref()))
                .collect();
            let want: Vec<_> = want
                .into_iter()
                .map(|(p, class)| (p, Some(class)))
                .collect();
            assert_eq!(read, want, "{case}");
        }
    }

    /// A spec reading one product column on a named symbol, one on its own.
    fn products() -> serde_json::Value {
        json!({
            "events": {"list": [{"symbol": "equity:AAPL", "at_utc": 0}]},
            "splits": [{"of": {"product": {"name": "cboe-daily.index_daily", "column": "close"}, "on": "index:$VIX"}, "above": 20}],
            "near": [{"of": {"distance": {"name": "fake.levels", "column": "call_wall"}}}],
        })
    }

    /// A spec keeping the events one feature holds at and another does not.
    fn narrowed() -> serde_json::Value {
        json!({
            "events": {"list": [{"symbol": "equity:AAPL", "at_utc": 0}]},
            "only": [
                {"of": {"product": {"name": "fake.levels", "column": "net"}, "on": "index:$SPX"}, "above": 0},
                {"of": {"close": {"symbol": "index:VIX"}}, "above": 20, "holds": false},
            ],
        })
    }

    #[test]
    fn a_spec_round_trips_and_writes_no_key_for_a_member_unset() {
        // The spec read again off its own JSON, and that JSON.
        let round = |body: serde_json::Value| {
            let first = spec(body);
            let back = serde_json::to_value(&first).expect("serializes");
            assert_eq!(spec(back.clone()), first, "{back}");
            (first, back)
        };
        let (_, touches) = round(json!({
            "events": {"list": [{"symbol": "equity:AAPL", "at_utc": 0}]},
            "hit": {"touches": {"level": 101.5}},
            "horizons": [1],
        }));
        assert_eq!(touches["hit"], json!({"touches": {"level": 101.5}}));
        let spike = spec(json!({
            "events": {"trigger": {"symbol": "equity:AAPL", "when": "moving_up_pct", "value": 3, "bars": 1, "session": "regular"}},
            "horizons": [1, 5],
        }));
        let spike = serde_json::to_value(spike).expect("serializes");
        for back in [touches, spike] {
            for key in ["splits", "near", "bins", "as", "carried"] {
                assert!(back.get(key).is_none(), "{key}: {back}");
            }
        }

        round(json!({
            "events": {"list": [{"symbol": "equity:AAPL", "at_utc": 0}]},
            "hit": {"touches": {"level": {"column": "call_wall"}, "closes": "below"}},
            "splits": [{"of": {"product": {"name": "fake.levels", "column": "net"}}, "above": 0, "as": ["Positive", "Negative"]}],
            "near": [{"as": "trend", "of": {"trend": 12}}, {"of": {"distance": {"name": "fake.levels", "column": "call_wall"}}}, {"of": "gap"}],
            "bins": 0.25,
        }));
        let (named, back) = round(json!({
            "events": {"list": [{"symbol": "equity:AAPL", "at_utc": 1}]},
            "as": "gap-fade",
        }));
        assert_eq!(named.name.as_deref(), Some("gap-fade"));
        assert_eq!(back["as"], "gap-fade");
        let (_, back) = round(products());
        assert_eq!(back["splits"][0]["of"]["on"], "index:$VIX");
        assert!(back["near"][0]["of"].get("on").is_none(), "{back}");
        let (_, back) = round(narrowed());
        assert!(back["only"][0].get("holds").is_none(), "{back}");
        assert_eq!(back["only"][1]["holds"], false);
    }

    #[test]
    fn a_specs_triggers_are_its_events_then_its_features() {
        let level = |symbol: &str, price: f64| json!({"symbol": symbol, "when": "above", "price": price, "session": "regular"});
        let spec: Spec = serde_json::from_value(json!({
            "events": {"trigger": level("equity:AAPL", 1.0)},
            "splits": [{"of": {"trigger": level("equity:AAPL", 2.0)}, "above": 0}, {"of": "gap", "above": 0}],
            "only": [{"of": {"trigger": level("equity:AAPL", 3.0)}, "above": 0}],
            "near": [{"of": {"trigger": level("equity:AAPL", 4.0)}}],
        }))
        .expect("a spec");
        let prices: Vec<Option<serde_json::Value>> = (spec.triggers())
            .map(|t| {
                serde_json::to_value(t)
                    .expect("serializes")
                    .get("price")
                    .cloned()
            })
            .collect();
        assert_eq!(prices, [1.0, 2.0, 3.0, 4.0].map(|p| Some(json!(p))));
        let listed: Spec = serde_json::from_value(json!({
            "events": {"list": [{"symbol": "equity:AAPL", "at_utc": 0}]},
            "splits": [{"of": "gap", "above": 0}],
        }))
        .expect("a spec");
        assert_eq!(listed.triggers().count(), 0);
    }

    #[test]
    fn a_rank_studys_needs_add_what_its_table_reads_once() {
        let spec: Spec = serde_json::from_value(json!({
            "events": {"rank": "t", "top": 3, "each": "week"},
            "from_utc": 1_685_577_600,
        }))
        .expect("a spec");
        let table: crate::table::Spec = serde_json::from_value(json!({
            "universe": {"list": ["equity:AAPL"]},
            "columns": ["last", {"fold": "count", "product": "earnings", "last": 4}],
        }))
        .expect("a table spec");
        let words = |needs: Vec<Need>| -> Vec<(String, Option<String>, Option<Fresh>)> {
            (needs.into_iter())
                .map(|n| (n.product, n.class, n.fresh))
                .collect()
        };
        assert_eq!(
            words(needs(&spec)),
            [("bars".to_owned(), None, Some(Fresh::Close))]
        );
        assert_eq!(
            words(ranked_needs(&spec, &table)),
            [
                ("bars".to_owned(), None, Some(Fresh::Close)),
                ("bars".to_owned(), Some("equity".to_owned()), None),
                ("earnings".to_owned(), Some("equity".to_owned()), None),
            ]
        );
    }
}
