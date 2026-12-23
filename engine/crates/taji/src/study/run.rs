//! A study run: a [`Spec`] checked and defaulted into a [`Plan`], each
//! symbol's closed bars read ([`hub_bars`] on `Lane::Bulk`, correction 2),
//! with its product event rows ([`events`]), and [`measure`]d into events
//! and base bars (an earnings `window` run with `each_event` reads each
//! case's implied move off the chain held at its base close, [`ReadImplied`]),
//! the whole scored into a [`Card`],
//! and the study stored at `<desk>/studies/<id>.json` with its lineage. A
//! rank study first ranks its table as of each period ([`events::picks`]),
//! then measures the rows picked as listed events, one period a group.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use serde::{Deserialize, Serialize};
use taji_brokerage::read::Lane as ReadLane;
use taji_brokerage::{DataProduct, EquitySession, Get, ProviderId, Subject};
use taji_chart_objects::DeskId;
use taji_indicators::stream::Bar;
use taji_indicators_host::{Found, IndicatorHost};
use taji_pane_layout::{Operand, Trigger};
use taji_plugin::{Manifest, Need};
use taji_script::Lane;
use taji_trading::hub::HistoryPlane;
use taji_trading::hub::store::Store;
use taji_types::{OHLCV, Timeframe};

use super::card::{self, Card, Gap};
use super::events::{self, ReadRows};
use super::feature;
use super::path::{self, Today};
use super::runs::{RunState, StudyRun};
use super::stat::{self, Assumed, AssumedValue};
use super::{
    Event, Events, Feature, FeatureOf, Hit, Horizon, Horizons, Level, Measure, Only, Outcome, Spec,
    SplitBy, Threshold,
};
use crate::badge::Sourced;
use crate::data::SubscriptionKey;
use crate::desks_dir::STUDIES;
use crate::plugin::readiness::World;
use crate::watches::Unread;

/// What a variant counts toward on focus: other studies on these symbols
/// this recent.
pub const FOCUS_SECS: i64 = 90 * 86_400;

/// An intraday study's span when `from_utc` is unset: this many bar lengths
/// of wall clock back from `to`, so fewer bars than that where the market
/// is shut part of each day.
pub const INTRADAY_BARS: i64 = 5_000;

/// How long past an earnings case's base close its held chain may be
/// snapped: a later one would include an after-close report's move.
pub const IMPLIED_SECS: i64 = 300;

/// What a gap reads for a symbol a cancel left unread.
pub const CANCELLED: &str = "cancelled before it was read";

/// A symbol's closed bars on a key over `[from, to]`.
pub type ReadBars<'a> = dyn Fn(&SubscriptionKey, i64, i64) -> Result<Bars, Unread> + 'a;

/// `symbol`'s move implied for its report on a day, off the chain the store
/// holds snapped in `[close, until]` (seconds), a fraction; `None` unheld.
pub type ReadImplied<'a> = dyn Fn(&Subject, jiff::civil::Date, i64, i64) -> Option<f64> + 'a;

/// Bars read, oldest first, and the provider that served them.
#[derive(Debug, Clone, Default)]
pub struct Bars {
    pub ohlcv: Vec<OHLCV>,
    pub provider: Option<ProviderId>,
}

/// A test's bars, served by no provider.
#[cfg(test)]
impl From<Vec<OHLCV>> for Bars {
    fn from(ohlcv: Vec<OHLCV>) -> Self {
        Self {
            ohlcv,
            provider: None,
        }
    }
}

/// Told `(id, done, of)` before any read, between reads before the first
/// symbol, after each period a rank study ranks and after each symbol;
/// `false` cancels what is not yet read.
pub type Progress<'a> = dyn Fn(&str, usize, usize) -> bool + 'a;

/// A study as its lineage and the on-focus count read it: from a stored
/// study, these members alone, so a member a later Taji adds to the rest
/// never drops it from the count.
#[derive(Debug, Clone, Deserialize)]
pub struct Lineage {
    pub id: String,
    /// When it ran.
    pub at_utc: i64,
    /// The first study of its lineage.
    pub root: String,
    /// The symbols it reads.
    pub symbols: Vec<Subject>,
    /// The variants of its lineage counted elsewhere, its root's.
    #[serde(default)]
    pub carried: u32,
    /// The question it asks ([`asks`]); `None` stored before it was kept.
    #[serde(default)]
    pub asks: Option<String>,
}

/// Holds a run from before its first read: told the runs held on this desk,
/// under one lock with them, `begin` answers this run's [`Lineage`], held
/// from then on, so of runs starting together each counts those before it.
/// That lineage, and the runs it was told.
pub type Hold<'a> = dyn Fn(&dyn Fn(&[Lineage]) -> Result<Lineage, String>) -> Result<(Lineage, Vec<Lineage>), String>
    + 'a;

/// [`Hold`] for a run with no other beside it.
///
/// # Errors
/// `begin`'s.
pub fn alone(
    begin: &dyn Fn(&[Lineage]) -> Result<Lineage, String>,
) -> Result<(Lineage, Vec<Lineage>), String> {
    Ok((begin(&[])?, Vec::new()))
}

/// What a run reads and where it stores.
pub struct Context<'a> {
    pub desk: DeskId,
    /// The desk's directory.
    pub dir: &'a Path,
    pub host: &'a IndicatorHost,
    /// The study's own script lane (`Lane::start()`), never the shared one.
    pub lane: &'a Lane,
    pub bars: &'a ReadBars<'a>,
    pub hold: &'a Hold<'a>,
    pub progress: &'a Progress<'a>,
    /// Product event rows, each part with its provider ([`events::hub_served`]).
    pub rows: &'a ReadRows<'a>,
    /// What a playbook defaulted before the spec was written, listed first
    /// on the card.
    pub assumed: &'a [Assumed],
    /// What a gap's `would` is judged against.
    pub world: &'a World,
    /// Where the recorder's rows are read: a card's `recorded_from`; `None`
    /// names no recorded history.
    pub store: Option<&'a Store>,
    /// An earnings case's implied move off the chain the store holds
    /// ([`ReadImplied`]); `None` reads none.
    pub implied: Option<&'a ReadImplied<'a>>,
    pub now: i64,
}

impl Context<'_> {
    /// What its features and triggers read.
    #[must_use]
    pub fn reads(&self) -> feature::Reads<'_> {
        feature::Reads {
            bars: self.bars,
            rows: self.rows,
            host: self.host,
            desk: self.desk,
            lane: self.lane,
            now: self.now,
        }
    }
}

/// A run that ended with its card.
#[derive(Debug, Clone)]
pub struct Study {
    pub id: String,
    /// When it ran.
    pub at_utc: i64,
    /// The first study of its lineage: its own id unless it `revises` one.
    pub root: String,
    /// The symbols it reads.
    pub symbols: Vec<Subject>,
    pub spec: Spec,
    /// `done`, or `cancelled` where a cancel left a symbol unread.
    pub state: RunState,
    pub card: Card,
}

/// What a study carries from outside its spec: a re-run's id and Keep
/// instant, the question of the playbook it ran from.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Carried {
    /// A re-run's: the id it runs under again; a fresh run mints one.
    #[serde(skip)]
    pub id: Option<String>,
    #[serde(default)]
    pub kept_utc: Option<i64>,
    #[serde(default)]
    pub due: super::runs::Due,
    #[serde(default)]
    pub question: Option<String>,
}

/// The question a study asks, which a run with no `revises` is the next
/// variant of: its events' kind and what they name, a trigger's numbers
/// aside, so another threshold asks it again, by a playbook or not.
fn asks(spec: &Spec) -> String {
    fn unnumbered(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Number(_) => *value = serde_json::Value::Null,
            serde_json::Value::Array(values) => values.iter_mut().for_each(unnumbered),
            serde_json::Value::Object(values) => values.values_mut().for_each(unnumbered),
            _ => {}
        }
    }
    match &spec.events {
        Events::Trigger { trigger, .. } => {
            let mut trigger = serde_json::to_value(trigger).unwrap_or_default();
            unnumbered(&mut trigger);
            format!("trigger {trigger}")
        }
        Events::List { .. } => "list".to_owned(),
        Events::Product { product, .. } => format!("product {product}"),
        Events::Rank(ranked) => format!("rank {}", ranked.rank),
    }
}

/// A run as stored at `<desk>/studies/<id>.json`: as it is read, failures
/// and cancelled runs included, with what its [`Lineage`] reads, the
/// playbook's question and defaults a re-run takes again, and what it keeps
/// beside its card under [`card::FORMAT`].
#[derive(Serialize)]
struct Record<'a> {
    #[serde(flatten)]
    run: StudyRun,
    at_utc: i64,
    root: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    carried: Option<u32>,
    symbols: &'a [Subject],
    #[serde(skip_serializing_if = "Option::is_none")]
    question: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    asks: Option<&'a str>,
    played: &'a [Assumed],
    format: u32,
    #[serde(flatten)]
    kept: card::Kept,
}

impl Record<'_> {
    fn store(&self, dir: &Path) -> Result<(), String> {
        let body = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        let path = dir.join(STUDIES).join(format!("{}.json", self.run.id));
        taji_persist::write_atomic(&path, &body).map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// `spec` stored under `dir` as study `id`, a run not yet begun: `running`,
/// no card, `at_utc` 0, so it is [`super::runs::Runs::due`] at once and
/// [`super::runs::Runs::again`] runs it under `id`, `question` and `played`
/// as a playbook's run carries them.
///
/// # Errors
/// The store's refusal.
pub fn plant(
    dir: &Path,
    id: &str,
    spec: Spec,
    question: Option<&str>,
    played: &[Assumed],
) -> Result<(), String> {
    let symbols = spec.symbols();
    let carried = spec.carried.filter(|n| *n > 0);
    Record {
        run: StudyRun {
            id: id.to_owned(),
            spec: Some(spec),
            state: RunState::Running,
            done: 0,
            of: symbols.len(),
            card: None,
            reason: None,
            kept_utc: None,
            due: super::runs::Due::Close,
            elapsed_ms: None,
            refused: None,
        },
        at_utc: 0,
        root: id,
        carried,
        symbols: &symbols,
        question,
        asks: None,
        played,
        format: card::FORMAT,
        kept: card::Kept::default(),
    }
    .store(dir)
}

/// A spec with every default taken, each listed in `assumed`.
#[derive(Debug, Clone)]
pub struct Plan {
    pub measure: Measure,
    /// `Up`, `Down`, `Exceeds` or `Touches`; `excursion`'s and `path`'s side.
    pub hit: Hit,
    pub horizons: Vec<Horizon>,
    pub timeframe: Timeframe,
    /// The trigger's session; the class's default for listed events.
    pub session: Option<EquitySession>,
    pub from: i64,
    pub to: i64,
    pub threshold: f64,
    /// A row threshold's bars a year, which scales it to each horizon.
    pub per_year: Option<f64>,
    pub benchmark: Option<Subject>,
    pub listed: bool,
    /// The product whose rows are the events.
    pub product: Option<DataProduct>,
    /// Each scores the events apart beside the whole.
    pub splits: Vec<SplitBy>,
    /// The events kept: each holds at the entry bar.
    pub only: Vec<Only>,
    /// The features the days most like today are found on.
    pub near: Vec<Feature>,
    /// Each row's distribution: the spec's `bins` in price units, or a
    /// `path`'s returns at the row's horizon in percent.
    pub bins: Option<(stat::Unit, f64)>,
    /// The spec's `each_event`.
    pub each_event: bool,
    pub assumed: Vec<Assumed>,
}

impl Plan {
    /// What a hit is judged by: `excursion`'s runs, else `hit`.
    #[must_use]
    pub fn judged(&self) -> Hit {
        if self.measure == Measure::Excursion {
            Hit::Excursion
        } else {
            self.hit.clone()
        }
    }

    /// `symbol`'s series under this plan.
    #[must_use]
    pub fn key(&self, symbol: Subject) -> SubscriptionKey {
        self.key_on(symbol, self.timeframe)
    }

    /// `symbol`'s series at `timeframe` in this plan's session.
    #[must_use]
    pub fn key_on(&self, symbol: Subject, timeframe: Timeframe) -> SubscriptionKey {
        let key = SubscriptionKey::new(symbol, timeframe);
        match self.session {
            Some(session) => key.session(session),
            None => key,
        }
    }
}

/// `spec` checked and defaulted at `now`.
///
/// # Errors
/// A spec that cannot run, in words; a feature, threshold or `touches` level
/// on a figure read now is C4's: a column is the event's own row's, or for a
/// `touches` level a product column its trigger reads, as of its bar.
pub fn plan(spec: &Spec, now: i64) -> Result<Plan, String> {
    let mut assumed = Vec::new();
    let mut assume = |param: &str, value: AssumedValue| {
        assumed.push(Assumed {
            param: param.to_owned(),
            value,
        });
    };
    if spec.carried.is_some() && spec.revises.is_some() {
        return Err("carried and revises together: a revision takes its root's carried".into());
    }
    let measure = spec.measure.unwrap_or_else(|| {
        assume("measure", AssumedValue::Word("forward".into()));
        Measure::Forward
    });
    let hit = spec.hit.clone().unwrap_or_else(|| {
        assume("hit", AssumedValue::Word("up".into()));
        Hit::Up
    });
    match (measure, &hit) {
        (_, Hit::Excursion) => return Err("excursion is a measure, not a hit".into()),
        (Measure::Excursion, Hit::Exceeds | Hit::Touches { .. }) => {
            return Err("an excursion is judged by its runs, not by a threshold or a level".into());
        }
        (_, Hit::Exceeds) if spec.threshold.is_none() => {
            return Err("exceeds needs a threshold".into());
        }
        (_, Hit::Touches { .. }) if spec.benchmark.is_some() => {
            return Err("touches tests a price level, which a benchmark does not move".into());
        }
        (Measure::Excursion, _) if spec.benchmark.is_some() => {
            return Err(
                "an excursion measures price's own runs, which a benchmark does not move".into(),
            );
        }
        (Measure::Path { .. }, _) if spec.benchmark.is_some() => {
            return Err("a path draws price's own returns, which a benchmark does not move".into());
        }
        _ => {}
    }
    let horizons = match (measure, spec.horizons.clone()) {
        (Measure::Path { span: [_, after] }, None) => vec![Horizon::Bars(after)],
        (Measure::Path { .. }, Some(Horizons::Session(_))) => vec![Horizon::Session],
        (Measure::Path { .. }, Some(Horizons::Bars(_))) => {
            return Err("a path's horizon is its span's after, or session, not bars".into());
        }
        (_, Some(Horizons::Bars(bars))) => bars.into_iter().map(Horizon::Bars).collect(),
        (_, Some(Horizons::Session(_))) => vec![Horizon::Session],
        (_, None) => {
            assume("horizons", AssumedValue::Bars(vec![1, 5, 20]));
            [1, 5, 20].map(Horizon::Bars).to_vec()
        }
    };
    if horizons.is_empty() || horizons.contains(&Horizon::Bars(0)) {
        return Err("horizons are one bar or more, at least one".into());
    }
    let (words, session) = match &spec.events {
        Events::Trigger {
            trigger, timeframe, ..
        } => match &**trigger {
            Trigger::Level {
                interval, session, ..
            } => (
                timeframe.as_ref().or(interval.as_ref()),
                Some(crate::watches::hours(*session)),
            ),
            Trigger::Instant { .. } => (timeframe.as_ref(), None),
        },
        Events::List { timeframe, .. }
        | Events::Product { timeframe, .. }
        | Events::Rank(super::Ranked { timeframe, .. }) => (timeframe.as_ref(), None),
    };
    let words = words.map_or_else(
        || {
            assume("timeframe", AssumedValue::Word("D".into()));
            "D"
        },
        String::as_str,
    );
    let timeframe = self::timeframe(words)?;
    let product = match &spec.events {
        Events::Product { product, .. } => Some(events::product(product)?),
        _ => None,
    };
    let operand = |column: &str| match &spec.events {
        Events::Trigger { trigger, .. } => match &**trigger {
            Trigger::Level { condition, .. } => {
                (condition.operands().into_iter().flatten()).any(|one| reads_column(one, column))
            }
            Trigger::Instant { .. } => false,
        },
        _ => false,
    };
    let column = match (&spec.threshold, &hit) {
        (Some(Threshold::Column { column, .. }), _) => Some(column.as_str()),
        (
            _,
            Hit::Touches {
                level: Level::Column { column },
                ..
            },
        ) if !operand(column) => Some(column.as_str()),
        _ => spec.reads().find_map(FeatureOf::column),
    };
    if let (Some(column), None) = (column, product) {
        return Err(format!(
            "C4: {column} would be read as it is now, not as it stood at each event; \
             name a column of the event's own row, with product events, or a trigger judged at the entry bar; \
             a touches level may also name a product column the event's trigger reads"
        ));
    }
    features(spec, measure)?;
    let per_year = match spec.threshold {
        Some(Threshold::Column { per_year, .. }) => per_year,
        _ => None,
    };
    if per_year.is_some_and(|n| !(n.is_finite() && n > 0.0)) {
        return Err("per_year is a count of bars above 0".into());
    }
    for trigger in spec.triggers() {
        if let Trigger::Level { and, .. } = trigger {
            crate::watches::beside(and)?;
        }
    }
    if !matches!(spec.events, Events::Rank(_)) {
        let symbols = spec.symbols();
        for of in spec.reads() {
            if let FeatureOf::Trigger(trigger) = of
                && let Trigger::Level { symbol, .. } = &**trigger
                && !symbols.contains(symbol)
            {
                return Err(format!(
                    "a trigger feature is replayed on the study's symbols: {symbol} is not one"
                ));
            }
        }
    }
    if let Events::Rank(ranked) = &spec.events {
        if ranked.top == 0 {
            return Err("top is one row or more".into());
        }
        if spec.from_utc.is_none() {
            return Err("a rank study ranks each period from from_utc: set from_utc".into());
        }
    }
    if product == Some(DataProduct::Economic) && spec.from_utc.is_none() {
        return Err(format!(
            "economic events are read live, {} days a read: set from_utc",
            taji_trading::hub::sources::economic::MAX_DAYS
        ));
    }
    let to = spec.to_utc.unwrap_or(now);
    let from = spec.from_utc.unwrap_or_else(|| {
        if timeframe.seconds() < 86_400 {
            let from = to - INTRADAY_BARS * timeframe.seconds();
            assume("from_utc", AssumedValue::Utc(from));
            from
        } else {
            assume("from_utc", AssumedValue::Word("the first bar held".into()));
            0
        }
    });
    if spec.to_utc.is_none() {
        assume("to_utc", AssumedValue::Utc(now));
    }
    if from >= to {
        return Err(format!("from_utc {from} is not before to_utc {to}"));
    }
    Ok(Plan {
        measure,
        hit,
        horizons,
        timeframe,
        session,
        from,
        to,
        threshold: match spec.threshold {
            Some(Threshold::Figure(figure)) => figure,
            _ => 0.0,
        },
        per_year,
        benchmark: spec.benchmark.clone(),
        listed: matches!(spec.events, Events::List { .. }),
        product,
        splits: spec.splits.clone(),
        only: spec.only.clone(),
        near: spec.near.clone(),
        bins: match (spec.bins, measure) {
            (Some(width), _) => Some((stat::Unit::Price, width)),
            (None, Measure::Path { .. }) => Some((stat::Unit::Percent, 1.0)),
            (None, _) => None,
        },
        each_event: spec.each_event,
        assumed,
    })
}

/// The bars' interval `word` names.
///
/// # Errors
/// A word that names none, with the words that do.
pub fn timeframe(word: &str) -> Result<Timeframe, String> {
    Timeframe::from_word(word)
        .ok_or_else(|| format!("timeframe {word}: {}", taji_types::INTERVAL_WORDS))
}

/// `spec`'s `splits`, `only`, `near` and `bins` checked against what they read.
fn features(spec: &Spec, measure: Measure) -> Result<(), String> {
    let one_symbol = !spec.near.is_empty() || spec.bins.is_some();
    if one_symbol {
        if matches!(spec.events, Events::Rank(_)) || spec.symbols().len() != 1 {
            return Err("near and bins read one symbol's bars: name one symbol".into());
        }
        if spec.benchmark.is_some() {
            return Err(
                "near and bins count price's own moves, which a benchmark does not move".into(),
            );
        }
    }
    if spec
        .bins
        .is_some_and(|width| !(width.is_finite() && width > 0.0))
    {
        return Err("bins is a width in price units above 0".into());
    }
    if spec.reads().next().is_some() && measure == Measure::Window {
        return Err(
            "a window's move starts the bar before entry, so a feature read at the entry bar \
             would see it: splits, only and near take forward, excursion or path"
                .into(),
        );
    }
    if spec.near.iter().any(|f| f.of.column().is_some()) {
        return Err(
            "near reads its features at every bar: an event's column is read at events alone"
                .into(),
        );
    }
    if spec.reads().any(|of| matches!(of, FeatureOf::Trend(0))) {
        return Err("trend is over one bar or more".into());
    }
    for of in spec.reads() {
        if let FeatureOf::Close {
            timeframe: Some(word),
            ..
        } = of
        {
            timeframe(word)?;
        }
    }
    if spec.splits.iter().any(|s| !s.above.is_finite()) {
        return Err("a split's above is a figure".into());
    }
    if spec.only.iter().any(|o| !o.above.is_finite()) {
        return Err("only's above is a figure".into());
    }
    let compared = (spec.splits.iter().map(|s| (&s.of, s.above)))
        .chain(spec.only.iter().map(|o| (&o.of, o.above)));
    for (of, above) in compared {
        if matches!(of, FeatureOf::Trigger(_)) && !(0.0..1.0).contains(&above) {
            return Err(format!(
                "a trigger feature is 1 where it holds, else 0: an above of {above} parts nothing; \
                 compare it above a figure in [0, 1)"
            ));
        }
    }
    Ok(())
}

/// Runs `spec` on each of its symbols in turn and stores it under `cx.dir`.
/// A symbol whose bars do not read or measure is a gap on the card. A rank
/// study's symbols are those its periods pick, and each period advances
/// `done`.
///
/// # Errors
/// A spec [`plan`] refuses, a `revises` naming no study on this desk or a
/// rank naming no table it replays, nothing stored; an unread benchmark or
/// a period's table that does not compute, stored `failed`; or the store's
/// refusal.
pub fn run(spec: Spec, cx: &Context) -> Result<Study, String> {
    run_as(spec, &Carried::default(), cx)
}

/// [`run`], under `carried`'s id where it re-runs a stored study, counted
/// since its Keep, its lineage and on-focus count leaving it out.
///
/// # Errors
/// As [`run`]'s.
pub fn run_as(spec: Spec, carried: &Carried, cx: &Context) -> Result<Study, String> {
    let mut plan = plan(&spec, cx.now)?;
    for operand in spec.triggers().flat_map(Trigger::operands) {
        if let Operand::Indicator { indicator } = operand {
            crate::watches::pin(&mut indicator.clone(), cx.host, cx.desk)?;
        }
    }
    plan.assumed.splice(0..0, cx.assumed.iter().cloned());
    let ranked = match &spec.events {
        Events::Rank(ranked) => {
            let table = events::ranking(cx.dir, &ranked.rank)?;
            plan.assumed.extend(table.assumed.iter().map(|a| Assumed {
                param: format!("rank.{}", a.param),
                value: a.value.clone(),
            }));
            let periods = events::periods(ranked.each, plan.from, plan.to);
            Some((ranked, table, periods))
        }
        _ => None,
    };
    let id = (carried.id.clone()).unwrap_or_else(|| taji_types::ids::mint("study").to_string());
    let mut stored = stored(cx.dir);
    stored.retain(|study| study.id != id);
    let named = spec.symbols();
    let asks = asks(&spec);
    let (me, held) = (cx.hold)(&|held| {
        let alike = |s: &&Lineage| {
            // A re-run never revises its own revisions.
            s.id != id
                && s.root != id
                && s.asks.as_ref() == Some(&asks)
                && s.symbols.len() == named.len()
                && s.symbols.iter().all(|x| named.contains(x))
        };
        let (root, carried) = match (&spec.revises, spec.carried) {
            (None, Some(carried)) => (id.clone(), carried),
            (None, None) => (stored.iter().chain(held).filter(alike))
                .max_by_key(|s| s.at_utc)
                .map_or((id.clone(), 0), |of| (of.root.clone(), of.carried)),
            (Some(sid), _) => {
                let of = (stored.iter().chain(held).find(|s| s.id == *sid))
                    .ok_or_else(|| format!("revises {sid}: no such study on this desk"))?;
                (of.root.clone(), of.carried)
            }
        };
        Ok(Lineage {
            id: id.clone(),
            at_utc: cx.now,
            root,
            symbols: named.clone(),
            carried,
            asks: Some(asks.clone()),
        })
    })?;
    let of = ranked
        .as_ref()
        .map_or(named.len(), |(.., periods)| periods.len());
    let record = |state, done, symbols: &[Subject], card: Option<&Card>, reason: Option<&str>| {
        Record {
            run: StudyRun {
                id: id.clone(),
                spec: Some(spec.clone()),
                state,
                done,
                of,
                card: card.cloned(),
                reason: reason.map(str::to_owned),
                kept_utc: carried.kept_utc,
                due: carried.due,
                elapsed_ms: None,
                refused: None,
            },
            at_utc: cx.now,
            root: &me.root,
            carried: Some(me.carried).filter(|n| *n > 0),
            symbols,
            question: carried.question.as_deref(),
            asks: Some(&asks),
            played: cx.assumed,
            format: card::FORMAT,
            kept: card.map(Card::kept).unwrap_or_default(),
        }
        .store(cx.dir)
    };
    // Told before any read, so the answer and a cancel find the run at once.
    let mut going = (cx.progress)(&id, 0, of);
    let mut gaps = Vec::new();
    let mut read_through = 0;
    let mut not_pit = Vec::new();
    // A rank study measures the rows each period picked, as listed events.
    let (measured_spec, symbols) = match &ranked {
        None => (spec.clone(), named),
        Some((ranked, table, periods)) => {
            let mut advance = |done| {
                going = going && (cx.progress)(&id, done, of);
                going
            };
            let picked = events::picks(ranked, table, periods, cx, &mut advance);
            let events::Picks {
                listed,
                gaps: missing,
                done,
                not_pit: ranked_on,
            } = match picked {
                Ok(picked) => picked,
                Err(why) => {
                    record(RunState::Failed, 0, &[], None, Some(&why))?;
                    return Err(why);
                }
            };
            gaps = missing;
            read_through = done;
            not_pit = ranked_on;
            let mut symbols: Vec<Subject> = Vec::new();
            for one in &listed {
                if !symbols.contains(&one.symbol) {
                    symbols.push(one.symbol.clone());
                }
            }
            let events = Events::List {
                list: listed,
                timeframe: ranked.timeframe.clone(),
            };
            (
                Spec {
                    events,
                    ..spec.clone()
                },
                symbols,
            )
        }
    };
    // A run that has ended is both held and stored.
    let known = stored
        .iter()
        .chain((held.iter()).filter(|h| h.id != id && !stored.iter().any(|s| s.id == h.id)));
    let (mut variant, mut on_focus) = (1 + me.carried as usize, 0);
    for study in known {
        variant += usize::from(study.root == me.root);
        on_focus += usize::from(
            cx.now - study.at_utc <= FOCUS_SECS
                && study.symbols.iter().any(|x| symbols.contains(x)),
        );
    }
    let bench = match going.then(|| bench(&plan, cx)).flatten().transpose() {
        Ok(bench) => bench,
        Err(Unread { why, .. }) => {
            record(RunState::Failed, read_through, &[], None, Some(&why))?;
            return Err(why);
        }
    };
    let through = read_through;
    let unstopped = || (cx.progress)(&id, through, of);
    let shared = events::shared(&measured_spec, &plan, cx, &unstopped);
    going = going && unstopped();
    let needs = match &ranked {
        Some((_, table, _)) => super::ranked_needs(&measured_spec, &table.spec),
        None => super::needs(&measured_spec),
    };
    let mut measured = Vec::new();
    for (done, symbol) in symbols.iter().enumerate() {
        let read = if going {
            self::measured(
                &measured_spec,
                &plan,
                symbol,
                shared.as_ref(),
                bench.as_ref().map(|b| &b.closes),
                cx,
            )
        } else {
            Err(("bars", CANCELLED.to_owned().into()))
        };
        match read {
            Ok(one) => {
                if let Some(benchmark) = &plan.benchmark {
                    gaps.extend(unbenched_gap(symbol, benchmark, &one.unbenched, &needs, cx));
                }
                measured.push(one);
            }
            Err((product, Unread { why, tried, .. })) => {
                let class = symbol.class().map(|c| c.wire().to_owned());
                let need = (needs.iter())
                    .find(|n| n.product == product && n.class == class)
                    .cloned()
                    .expect("a symbol's needs are its spec's");
                gaps.push(Gap {
                    symbol: Some(symbol.to_string()),
                    why,
                    tried,
                    would: (cx.world.plan(&need, None).would.into_iter())
                        .map(str::to_owned)
                        .collect(),
                    need,
                });
            }
        }
        if going {
            if ranked.is_none() {
                read_through = done + 1;
            }
            going = (cx.progress)(&id, read_through, of);
        }
    }
    let variant = u32::try_from(variant).unwrap_or(u32::MAX);
    let quoted = if going {
        costed(&plan, &mut measured, cx)
    } else {
        Vec::new()
    };
    let mut card = card::card(&plan, &measured, gaps, variant, on_focus, carried.kept_utc);
    let inputs: Vec<String> = (not_pit.iter())
        .map(|p| format!("fundamentals rows from {p}"))
        .collect();
    let inputs: Vec<&str> = inputs.iter().map(String::as_str).collect();
    card.not_point_in_time = stat::not_point_in_time(&inputs);
    let served: Vec<ProviderId> = (bench.iter().filter_map(|b| b.provider))
        .chain(measured.iter().flat_map(|m| m.providers.iter().copied()))
        .chain(quoted)
        .collect();
    card.recorded_from =
        (cx.store).and_then(|store| recorded_from(&spec, &symbols, &cx.world.plugins, store));
    let held = (measured.iter().flat_map(|m| &m.events))
        .filter(|e| e.implied.is_some())
        .count();
    let reports = measured.iter().map(|m| m.reports).sum();
    card.implied_moves = implied_moves(&plan, (held, reports), &symbols, cx.store);
    card.sources = sources(&spec, served.into_iter(), cx);
    let state = if going {
        RunState::Done
    } else {
        RunState::Cancelled
    };
    // Stored as the symbols read, so a run that measured none is no variant.
    let read: Vec<Subject> = (symbols.iter())
        .filter(|s| measured.iter().any(|m| m.symbol == s.to_string()))
        .cloned()
        .collect();
    record(state, read_through, &read, Some(&card), None)?;
    Ok(Study {
        id: id.clone(),
        at_utc: cx.now,
        root: me.root.clone(),
        symbols,
        spec: spec.clone(),
        state,
        card,
    })
}

/// What `spec` read: the providers of `served` once each in the hub's
/// order, less any a tool is; each tool once, its events' product first,
/// then each trigger operand's in the spec's order.
fn sources(
    spec: &Spec,
    served: impl Iterator<Item = ProviderId>,
    cx: &Context,
) -> card::CardSources {
    enum Read<'a> {
        Product(&'a str),
        Indicator(&'a str),
    }
    let events = match &spec.events {
        Events::Product { product, .. } => Some(Read::Product(product)),
        _ => None,
    };
    let operands =
        (spec.triggers().flat_map(Trigger::operands)).filter_map(|operand| match operand {
            Operand::Product { product } => Some(Read::Product(&product.name)),
            Operand::Indicator { indicator } => Some(Read::Indicator(&indicator.name)),
            _ => None,
        });
    let (mut tools, mut plugins): (Vec<Sourced>, Vec<&str>) = (Vec::new(), Vec::new());
    for read in events.into_iter().chain(operands) {
        let tool = match read {
            Read::Product(product) => {
                let Some((id, _)) = product.split_once('.') else {
                    continue;
                };
                let written = (cx.world.written.iter()).find(|w| w.product == product);
                let tool = match written {
                    Some(w) => Some(Sourced::written(w.name.clone(), w.reach.clone())),
                    None => (cx.world.plugins.iter())
                        .find(|m| m.id == id && m.process.is_some())
                        .map(|m| Sourced::plugin(m.id.clone(), cx.world.shipped.contains(&m.id))),
                };
                plugins.extend(tool.is_some().then_some(id));
                tool
            }
            Read::Indicator(name) => match cx.host.resolve(Some(cx.desk), name) {
                Ok(Found::Script(Some(_), version)) => Some(Sourced::custom(version.definition())),
                _ => None,
            },
        };
        if let Some(tool) = tool.filter(|tool| !tools.iter().any(|t| t.name == tool.name)) {
            tools.push(tool);
        }
    }
    let order = |p: &ProviderId| (cx.world.servers.iter()).position(|s| s.id == p.wire());
    let mut providers: Vec<ProviderId> = served.filter(|p| !plugins.contains(&p.wire())).collect();
    providers.sort_by_key(|p| (order(p).is_none(), order(p), p.wire()));
    providers.dedup();
    card::CardSources {
        providers: providers.iter().map(|p| p.wire().to_owned()).collect(),
        tools,
    }
}

/// [`Card::recorded_from`]: of each product `spec` reads whose rows only
/// the recorder holds (a `store = true` product of one of `plugins`, a chain,
/// a tape column), the New York day of the first row held on its symbols,
/// `symbols` where it names none; the latest of those days, where all start.
/// `None` where it reads none or before any row.
fn recorded_from(
    spec: &Spec,
    symbols: &[Subject],
    plugins: &[Manifest],
    store: &Store,
) -> Option<String> {
    let stored = |word: &str| {
        word.split_once('.').is_some_and(|(id, name)| {
            (plugins.iter().filter(|m| m.id == id))
                .flat_map(|m| &m.products)
                .any(|p| p.name == name && p.store)
        })
    };
    let first = (spec.products())
        .filter_map(|read| {
            let on = read.on.map_or(symbols, std::slice::from_ref);
            let product = DataProduct::of_wire(read.product)?;
            if product == DataProduct::Chains {
                return chains_from(store, on);
            }
            let taped = read.words.is_some_and(crate::indicators::taped);
            (taped || stored(read.product))
                .then(|| on.iter().flat_map(|s| store.tape_holders(product, s)))?
                .map(|(_, from, _)| from)
                .min()
        })
        .max()?;
    crate::recorder::ny_date(first).map(|day| format!("Recorded history starts on {day}."))
}

/// [`Card::implied_moves`]: of `reports` looked up, `held`, and the New
/// York day `store` first holds a chain of `symbols`, for a `plan` that reads
/// implied moves ([`reads_implied`]); `None` otherwise or without a store.
fn implied_moves(
    plan: &Plan,
    (held, reports): (usize, usize),
    symbols: &[Subject],
    store: Option<&Store>,
) -> Option<String> {
    let store = store.filter(|_| reads_implied(plan))?;
    let from = chains_from(store, symbols).and_then(crate::recorder::ny_date);
    let symbols: Vec<String> = symbols.iter().map(ToString::to_string).collect();
    Some(card::implied_moves(
        held,
        reports,
        from.as_deref(),
        &symbols,
    ))
}

/// The first instant `store` holds a chain of any of `symbols`.
fn chains_from(store: &Store, symbols: &[Subject]) -> Option<i64> {
    (taji_trading::hub::held_spans(&store.root, Some(DataProduct::Chains), symbols).iter())
        .filter_map(|held| held.spans.first().map(|s| s.from))
        .min()
}

/// `plan`'s benchmark's closes by bar start and who served them, a refusal
/// naming it; `None` without one.
pub fn bench(plan: &Plan, cx: &Context) -> Option<Result<Bench, Unread>> {
    let symbol = plan.benchmark.as_ref()?;
    Some(
        match (cx.bars)(&plan.key(symbol.clone()), plan.from, plan.to) {
            Ok(bars) => Ok(Bench {
                closes: (bars.ohlcv.iter())
                    .map(|o| (o.time, taji_types::px::to_f64(o.close)))
                    .collect(),
                provider: bars.provider,
            }),
            Err(unread) => Err(Unread {
                why: format!("benchmark {symbol}: {}", unread.why),
                ..unread
            }),
        },
    )
}

/// A benchmark's closes by bar start, and the provider that served them.
#[derive(Debug, Clone)]
pub struct Bench {
    pub closes: HashMap<i64, f64>,
    pub provider: Option<ProviderId>,
}

/// `symbol`'s bars closed by `cx.now` and its event rows, read and
/// [`measure`]d; else the product whose read or measure failed, and why.
///
/// # Errors
/// That product's word and the refusal.
pub fn measured(
    spec: &Spec,
    plan: &Plan,
    symbol: &Subject,
    shared: Option<&Result<Vec<events::Row>, Unread>>,
    bench: Option<&HashMap<i64, f64>>,
    cx: &Context,
) -> Result<Measured, (&'static str, Unread)> {
    let bars = "bars";
    let key = plan.key(symbol.clone());
    let read = (cx.bars)(&key, plan.from, plan.to).map_err(|unread| (bars, unread))?;
    let rows = events::rows(spec, plan, symbol, shared, cx)
        .map_err(|unread| (plan.product.map_or(bars, DataProduct::wire), unread))?;
    let (mut classified, mut ends) = crate::indicators::classified_on(&key, &read.ohlcv);
    // A bar still forming at `now` has not closed: no event, no base bar.
    let closed = ends.partition_point(|&end| end <= cx.now);
    classified.truncate(closed);
    ends.truncate(closed);
    let mut measured = measure(spec, plan, &key, &classified, &ends, bench, &rows, cx)
        .map_err(|why| (bars, Unread::from(why)))?;
    measured.providers = (read.provider.into_iter())
        .chain(rows.iter().filter_map(|row| row.provider))
        .collect();
    measured.providers.dedup();
    Ok(measured)
}

/// Every study stored under `dir`; one that does not read is logged and skipped.
pub(crate) fn stored(dir: &Path) -> Vec<Lineage> {
    let Ok(entries) = std::fs::read_dir(dir.join(STUDIES)) else {
        return Vec::new();
    };
    (entries.filter_map(Result::ok))
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .filter_map(|path| {
            let read = std::fs::read(&path).map_err(|e| e.to_string());
            match read.and_then(|body| serde_json::from_slice(&body).map_err(|e| e.to_string())) {
                Ok(study) => Some(study),
                Err(e) => {
                    log::warn!("studies: skipping {} ({e})", path.display());
                    None
                }
            }
        })
        .collect()
}

/// The gap naming what `benchmark` left uncounted on `symbol`; `None` where
/// it left nothing.
fn unbenched_gap(
    symbol: &Subject,
    benchmark: &Subject,
    unbenched: &Unbenched,
    needs: &[Need],
    cx: &Context,
) -> Option<Gap> {
    let clause = |n: usize, what: &str, first: Option<i64>| {
        (n > 0).then(|| {
            let first =
                first.map_or_else(String::new, |at| format!(", the first {}", card::date(at)));
            format!("{n} {what} had no {benchmark} bar at the start or end of their span{first}")
        })
    };
    let clauses: Vec<String> = [
        clause(unbenched.events, "events", unbenched.first_event),
        clause(unbenched.bars, "bars of the base rate", unbenched.first_bar),
    ]
    .into_iter()
    .flatten()
    .collect();
    if clauses.is_empty() {
        return None;
    }
    let class = benchmark.class().map(|c| c.wire().to_owned());
    let need = (needs.iter())
        .find(|n| n.product == "bars" && n.class == class)
        .cloned()
        .expect("a benchmark's bars are its spec's need");
    Some(Gap {
        symbol: Some(symbol.to_string()),
        why: format!("{}: not counted", clauses.join("; ")),
        tried: Vec::new(),
        would: (cx.world.plan(&need, None).would.into_iter())
            .map(str::to_owned)
            .collect(),
        need,
    })
}

/// `hub`'s closed bars for a run, as of `to` (C4), paged on `Lane::Bulk` in
/// the hub's provider order. Blocking: call it from the study's own thread.
/// No bars is an [`Unread`] naming the providers tried.
pub fn hub_bars(
    hub: &dyn HistoryPlane,
    now: i64,
) -> impl Fn(&SubscriptionKey, i64, i64) -> Result<Bars, Unread> + '_ {
    move |key, from, to| {
        let g = Get {
            timeframe: Some(key.timeframe),
            session: Some(key.session),
            at: Some(to),
            ..Get::new(DataProduct::Bars, vec![key.symbol.clone()], to)
        };
        match crate::watches::read_span(&g, (None, ReadLane::Bulk), from, hub, now)? {
            (bars, _, tried, _) if bars.is_empty() => Err(Unread {
                why: "no bars".into(),
                tried,
                unserved: false,
            }),
            (ohlcv, _, _, provider) => Ok(Bars { ohlcv, provider }),
        }
    }
}

/// Most events a study reads a quote for: its newest.
pub const QUOTED: usize = 30;

/// Sets `cost` on the newest [`QUOTED`] events that hold an outcome, each from
/// the newest valid quote at the entry bar's end, its points on the bars'
/// split basis off the symbol's `corporate_actions`, read once (none where
/// that read is refused); the providers that served a quote. Reads none
/// where the hit has no `Edge`. A quote refusal before any quote was read
/// ends the reads, and after one skips that symbol: the hub never buys on a
/// read, so a metered provider's quote is a refusal, not a charge.
fn costed(plan: &Plan, measured: &mut [Measured], cx: &Context) -> Vec<ProviderId> {
    let benchmark = plan.benchmark.as_ref().map(ToString::to_string);
    if stat::sided(&plan.judged(), benchmark.as_deref()).is_none() {
        return Vec::new();
    }
    let mut newest: Vec<(usize, usize)> = (measured.iter().enumerate())
        .flat_map(|(m, one)| {
            (one.events.iter().enumerate())
                .filter(|(_, event)| event.outcomes.iter().any(Option::is_some))
                .map(move |(e, _)| (m, e))
        })
        .collect();
    newest.sort_by_key(|&(m, e)| std::cmp::Reverse(measured[m].events[e].at));
    newest.truncate(QUOTED);
    let (mut providers, mut refused, mut read) = (Vec::new(), Vec::new(), false);
    let mut splits: HashMap<usize, Option<Vec<(i64, f64)>>> = HashMap::new();
    for (m, e) in newest {
        if refused.contains(&m) {
            continue;
        }
        let one = &measured[m];
        let Ok(symbol) = taji_brokerage::parse_item(&one.symbol) else {
            continue;
        };
        let Ok(bar) = one.starts.binary_search(&one.events[e].at) else {
            continue;
        };
        let end = one.ends[bar];
        match (cx.rows)(&events::quote_ask(&symbol, end)) {
            Ok(parts) => {
                let Some((mut cost, provider)) = events::quoted(&parts) else {
                    continue;
                };
                read = true;
                providers.extend(provider);
                // Only an equity splits; any other class is on one basis.
                let split = splits.entry(m).or_insert_with(|| {
                    if symbol.class() != Some(taji_brokerage::InstrumentClass::Equity) {
                        return Some(Vec::new());
                    }
                    let from = one.starts.first().copied().unwrap_or(end);
                    (cx.rows)(&taji_trading::hub::reference::actions_ask(
                        &symbol, from, cx.now,
                    ))
                    .ok()
                    .map(|parts| events::splits(&parts))
                });
                cost.points = (split.as_deref())
                    .zip(cost.points)
                    .map(|(split, points)| points * events::split_basis(split, end));
                measured[m].events[e].cost = Some(cost);
            }
            Err(_) if !read => break,
            Err(_) => refused.push(m),
        }
    }
    providers.dedup();
    providers
}

/// One symbol's events and base bars.
#[derive(Debug, Clone)]
pub struct Measured {
    pub symbol: String,
    /// Each bar's start.
    pub starts: Vec<i64>,
    /// Each bar's end.
    pub ends: Vec<i64>,
    /// In entry order, one position at a time per horizon.
    pub events: Vec<Event>,
    /// Each event's `list` group.
    pub groups: Vec<Option<String>>,
    /// Per horizon, every bar whose horizon fits in the bars held; for
    /// `touches`, every session open.
    pub base: Vec<stat::Base>,
    /// Each session's first bar start.
    pub sessions: Vec<i64>,
    /// A `path` study's: each event's path where it was counted.
    pub paths: Vec<Option<path::Path>>,
    /// A `path` study's latest event whose span is still forming.
    pub today: Option<Today>,
    /// What the benchmark left uncounted.
    pub unbenched: Unbenched,
    /// Per `splits` entry, each event's side at its entry bar; `None` where
    /// the feature is unread.
    pub split_sides: Vec<Vec<Option<bool>>>,
    /// `near`: each event's features at its entry bar, NaN unread.
    pub features: Vec<Vec<f64>>,
    /// `near`: the last bar's features.
    pub latest: Vec<f64>,
    /// `near`: per bar, its close less the line's anchor, NaN unread.
    pub line: Vec<f64>,
    /// Who served its bars, then its event rows.
    pub providers: Vec<ProviderId>,
    /// Its earnings cases whose implied move was looked up, held or not.
    pub reports: usize,
}

/// The events and base bars with no benchmark bar at the start or end of
/// their span, so with no return relative to it: not counted.
#[derive(Debug, Clone, Default)]
pub struct Unbenched {
    pub events: usize,
    /// The base rate's bars.
    pub bars: usize,
    /// The first such event's entry bar start.
    pub first_event: Option<i64>,
    /// The first such base bar's start.
    pub first_bar: Option<i64>,
}

/// One event before its entry: when it was knowable, and what its row says.
struct Knowable<'r> {
    at: i64,
    /// A product event's row.
    row: Option<&'r events::Row>,
    group: Option<String>,
    /// An earnings row's report day and timing: its `window` starts there.
    report: Option<(i64, super::Timing)>,
    /// A row's threshold.
    threshold: Option<f64>,
    /// A row's `touches` level.
    level: Option<f64>,
    /// A row's `stated`.
    stated: bool,
}

impl Knowable<'_> {
    fn at(at: i64, group: Option<String>) -> Self {
        Self {
            at,
            row: None,
            group,
            report: None,
            threshold: None,
            level: None,
            stated: false,
        }
    }
}

/// `key`'s events over its closed `bars` (closing at `ends`) and an outcome
/// for every eligible bar. `bench` is the benchmark's close by bar start;
/// `rows` are its product events ([`events::rows`]).
///
/// # Errors
/// Too few bars for the longest horizon, or a trigger or its series that
/// does not replay.
#[allow(clippy::too_many_arguments)]
pub fn measure(
    spec: &Spec,
    plan: &Plan,
    key: &SubscriptionKey,
    bars: &[Bar],
    ends: &[i64],
    bench: Option<&HashMap<i64, f64>>,
    rows: &[events::Row],
    cx: &Context,
) -> Result<Measured, String> {
    let longest = (plan.horizons.iter())
        .map(|h| match h {
            Horizon::Bars(h) => *h,
            Horizon::Session => 1,
        })
        .max()
        .unwrap_or(1);
    let before = match plan.measure {
        Measure::Window => 1,
        Measure::Path { span: [before, _] } => before,
        Measure::Forward | Measure::Excursion => 0,
    };
    // At least one base bar fits every horizon, so each has a base rate.
    if bars.len() <= longest + before {
        return Err(format!(
            "{} bars: too few for a {longest}-bar horizon",
            bars.len()
        ));
    }
    let starts: Vec<i64> = bars.iter().map(|b| b.time).collect();
    let opens = opens(key, &starts);
    // A trigger's level column by bar, where the hit tests it.
    let mut levels: Option<Vec<f64>> = None;
    let knowable: Vec<Knowable> = match &spec.events {
        Events::Trigger { trigger, .. } => {
            let (fired, columns) = fires(trigger, key, bars, ends, &cx.reads())?;
            // `plan` admits a level column only where the trigger reads it.
            levels = match &plan.hit {
                Hit::Touches {
                    level: Level::Column { column },
                    ..
                } => (columns.into_iter())
                    .find(|(one, _)| reads_column(one, column))
                    .map(|(_, series)| series),
                _ => None,
            };
            (fired.into_iter())
                .map(|i| Knowable {
                    level: levels.as_ref().map(|series| series[i]),
                    ..Knowable::at(ends[i], None)
                })
                .collect()
        }
        Events::List { list, .. } => (list.iter())
            .filter(|l| l.symbol == key.symbol && l.at_utc >= opens[0])
            .map(|l| Knowable::at(l.at_utc, l.group.clone()))
            .collect(),
        Events::Product { .. } => (rows.iter())
            .filter(|row| row.knowable >= opens[0])
            .map(|row| Knowable {
                row: Some(row),
                report: row.report,
                threshold: row.threshold,
                level: row.level,
                stated: row.stated,
                ..Knowable::at(row.knowable, None)
            })
            .collect(),
        Events::Rank(_) => {
            return Err("a rank study is measured on the rows its periods picked".into());
        }
    };
    let mut entries: Vec<(usize, Knowable)> = (knowable.into_iter())
        .filter_map(|k| Some((stat::entry(&opens, k.at)?, k)))
        .collect();
    entries.sort_by_key(|(e, _)| *e);
    let close: Vec<f64> = bars.iter().map(|b| b.close).collect();
    let reads = cx.reads();
    // A column is read off each event's row: no series.
    let mut series = (spec.reads())
        .map(|of| match of.column() {
            Some(_) => Ok(None),
            None => feature::series(of, plan, key, bars, ends, &reads).map(Some),
        })
        .collect::<Result<Vec<_>, _>>()?
        .into_iter();
    // `of` at event `k` entering at `e`.
    let at = |of: &FeatureOf, series: &Option<Vec<f64>>, e: usize, k: &Knowable| match series {
        Some(series) => series[e],
        None => (k.row.zip(of.column())).map_or(f64::NAN, |(row, column)| row.figure(column)),
    };
    let split_series: Vec<Option<Vec<f64>>> = series.by_ref().take(spec.splits.len()).collect();
    for (only, series) in spec.only.iter().zip(series.by_ref()) {
        entries.retain(|(e, k)| {
            let value = at(&only.of, &series, *e, k);
            !value.is_nan() && (value > only.above) == only.holds
        });
    }
    // `plan` refuses a column in `near`.
    let near_series: Vec<Vec<f64>> = series.flatten().collect();
    let ended = ended(key, bars, ends);
    let outcome = |e: usize, from: Option<usize>, h: Horizon, row: Option<f64>| {
        from.map_or(Err(Unmeasured::Unfit), |from| {
            let to = match h {
                Horizon::Bars(h) => from + h,
                Horizon::Session => ended[e].ok_or(Unmeasured::Unfit)?,
            };
            self::outcome(plan, bars, &close, &starts, bench, from, to, row)
        })
    };
    let mut unbenched = Unbenched::default();
    let reach = |e: usize, h: Horizon| match h {
        Horizon::Bars(h) => e + h,
        Horizon::Session => path::session_end(bars, e),
    };
    let touches = matches!(plan.hit, Hit::Touches { .. });
    let judged = plan.judged();
    let row_threshold =
        judged == Hit::Exceeds && matches!(spec.threshold, Some(Threshold::Column { .. }));
    let row_level = matches!(
        plan.hit,
        Hit::Touches {
            level: Level::Column { .. },
            ..
        }
    );
    let mut base = vec![
        stat::Base {
            sizes: row_threshold.then(Vec::new),
            reaches: row_level.then(Vec::new),
            bins: plan.bins.map(|_| BTreeMap::new()),
            ..stat::Base::default()
        };
        plan.horizons.len()
    ];
    for e in (0..bars.len()).filter(|&e| !touches || path::opens(bars, e)) {
        let mut lacks = false;
        for (base, &h) in base.iter_mut().zip(&plan.horizons) {
            match outcome(e, start(plan, e, None), h, None) {
                Ok(o) => base.count(starts[e], &o, &judged, plan.bins),
                Err(Unmeasured::Unbenched) => lacks = true,
                Err(Unmeasured::Unfit) => {}
            }
        }
        if lacks {
            unbenched.bars += 1;
            unbenched.first_bar.get_or_insert(starts[e]);
        }
    }
    let implied = cx.implied.filter(|_| reads_implied(plan));
    let mut last: Vec<Option<usize>> = vec![None; plan.horizons.len()];
    // The first horizon's last counted unstated event: the count since Keep's position.
    let mut observed_last: Option<usize> = None;
    let mut measured = Measured {
        symbol: key.symbol.to_string(),
        starts: starts.clone(),
        ends: ends.to_vec(),
        events: Vec::new(),
        groups: Vec::new(),
        sessions: path::sessions(bars),
        paths: Vec::new(),
        today: None,
        base,
        unbenched: Unbenched::default(),
        split_sides: vec![Vec::new(); plan.splits.len()],
        features: Vec::new(),
        latest: near_series
            .iter()
            .map(|series| series[bars.len() - 1])
            .collect(),
        line: if plan.near.is_empty() {
            Vec::new()
        } else {
            line(plan, bars, levels.as_deref())
        },
        providers: Vec::new(),
        reports: 0,
    };
    for (e, k) in entries {
        let report = k.report.filter(|_| plan.measure == Measure::Window);
        let from = start(
            plan,
            e,
            report.map(|(day, timing)| stat::earnings_base(&starts, day, timing)),
        );
        let scored = |h: Horizon| {
            outcome(e, from, h, k.threshold).map(|o| {
                let level = k.level.unwrap_or(o.level);
                Outcome {
                    level,
                    touched: touches && stat::touched(&plan.hit, o.reach, level),
                    ..o
                }
            })
        };
        let mut outcomes: Vec<Option<Outcome>> = Vec::with_capacity(plan.horizons.len());
        let mut lacks = false;
        for (&h, last) in plan.horizons.iter().zip(&mut last) {
            // One position: an event inside the last counted one's horizon is dropped.
            if last.is_some_and(|l| e < reach(l, h)) {
                outcomes.push(None);
                continue;
            }
            let one = match scored(h) {
                Ok(o) => Some(o),
                Err(Unmeasured::Unbenched) => {
                    lacks = true;
                    None
                }
                Err(Unmeasured::Unfit) => None,
            };
            if one.is_some() {
                *last = Some(e);
            }
            outcomes.push(one);
        }
        let first = plan.horizons[0];
        let observed = if k.stated || observed_last.is_some_and(|l| e < reach(l, first)) {
            None
        } else {
            outcomes[0].or_else(|| scored(first).ok())
        };
        if observed.is_some() {
            observed_last = Some(e);
        }
        if lacks {
            unbenched.events += 1;
            unbenched.first_event.get_or_insert(starts[e]);
        }
        let implied = (implied.filter(|_| outcomes.iter().any(Option::is_some)))
            .and_then(|read| held_implied(read, key, bars, report, from));
        measured.reports += usize::from(implied.is_some());
        if let Measure::Path { span } = plan.measure {
            let down = plan.hit == Hit::Down;
            let session = plan.horizons[0] == Horizon::Session;
            // Under the session horizon a path is drawn only inside its session.
            let fits = !session || ended[e].is_some_and(|end| e + span[1] <= end);
            (measured.paths).push(
                (outcomes[0].is_some() && fits)
                    .then(|| path::path(&measured.symbol, bars, e, span, down))
                    .flatten(),
            );
            let open = if session {
                ended[e].is_none() && path::session_end(bars, e) == bars.len() - 1
            } else {
                e + span[1] >= bars.len()
            };
            measured.today = (open.then(|| path::forming(&measured.symbol, bars, e, span)))
                .flatten()
                .or(measured.today.take());
        }
        measured.events.push(Event {
            at: starts[e],
            outcomes,
            stated: k.stated,
            observed,
            cost: None,
            implied: implied.flatten(),
        });
        for ((sides, series), split) in (measured.split_sides.iter_mut())
            .zip(&split_series)
            .zip(&plan.splits)
        {
            let value = at(&split.of, series, e, &k);
            sides.push((!value.is_nan()).then_some(value > split.above));
        }
        measured.groups.push(k.group);
        if !near_series.is_empty() {
            (measured.features).push(near_series.iter().map(|series| series[e]).collect());
        }
    }
    measured.unbenched = unbenched;
    Ok(measured)
}

/// Each bar's close less its anchor: a `touches` figure, the trigger's level
/// column at that bar (`levels`), else its session's first open.
#[must_use]
pub fn line(plan: &Plan, bars: &[Bar], levels: Option<&[f64]>) -> Vec<f64> {
    let mut open = f64::NAN;
    (bars.iter().enumerate())
        .map(|(j, bar)| {
            if path::opens(bars, j) {
                open = bar.open;
            }
            let anchor = match (&plan.hit, levels) {
                (
                    Hit::Touches {
                        level: Level::Figure(level),
                        ..
                    },
                    _,
                ) => *level,
                (_, Some(levels)) => levels[j],
                _ => open,
            };
            bar.close - anchor
        })
        .collect()
}

/// Each bar's session's last held bar, where that bar ends at or after its
/// class calendar's close for the day; `None` while the session still forms.
/// A class with no calendar, or a day it does not trade, ends at its last bar.
fn ended(key: &SubscriptionKey, bars: &[Bar], ends: &[i64]) -> Vec<Option<usize>> {
    let mut out = vec![None; bars.len()];
    let mut e = 0;
    while e < bars.len() {
        let end = path::session_end(bars, e);
        let close = session_close(key, &bars[e]);
        if close.is_none_or(|close| ends[end] >= close) {
            out[e..=end].fill(Some(end));
        }
        e = end + 1;
    }
    out
}

/// The close of `bar`'s day on `key`'s class calendar, a half day's early
/// one; `None` with no calendar or on a day it does not trade.
fn session_close(key: &SubscriptionKey, bar: &Bar) -> Option<i64> {
    let calendar = (key.symbol.class()).and_then(taji_brokerage::calendar::SessionCalendar::of)?;
    let day = bar.date as i64;
    let day = jiff::civil::Date::new(
        i16::try_from(day / 10_000).ok()?,
        i8::try_from(day / 100 % 100).ok()?,
        i8::try_from(day % 100).ok()?,
    )
    .ok()?;
    Some(calendar.session(day)?.close.as_second())
}

/// Whether `plan` reads each case's implied move: an earnings `window` run
/// with `each_event`.
fn reads_implied(plan: &Plan) -> bool {
    plan.each_event
        && plan.measure == Measure::Window
        && plan.product == Some(DataProduct::Earnings)
}

/// The implied move `read` holds for an earnings case reported on `report`
/// whose window is based on bar `from`: off the chain snapped from that
/// bar's session close until [`IMPLIED_SECS`] past it. `None` where no
/// report, base or close names one to look up; `Some(None)` where none is held.
fn held_implied(
    read: &ReadImplied,
    key: &SubscriptionKey,
    bars: &[Bar],
    report: Option<(i64, super::Timing)>,
    from: Option<usize>,
) -> Option<Option<f64>> {
    let (day, _) = report?;
    let close = session_close(key, bars.get(from?)?)?;
    let day = jiff::Timestamp::from_second(day)
        .ok()?
        .in_tz("UTC")
        .ok()?
        .date();
    Some(read(&key.symbol, day, close, close + IMPLIED_SECS))
}

/// When each bar opens, for [`stat::entry`]: a daily bar's instant is its
/// date's UTC midnight, but it opens at its class calendar's session open,
/// after a row knowable at that date's New York midnight. Any other bar, or a
/// date the calendar does not trade, opens at its start.
fn opens(key: &SubscriptionKey, starts: &[i64]) -> Vec<i64> {
    let calendar = key
        .symbol
        .class()
        .and_then(taji_brokerage::calendar::SessionCalendar::of);
    let (Some(calendar), Timeframe::Daily) = (calendar, key.timeframe) else {
        return starts.to_vec();
    };
    (starts.iter())
        .map(|&start| {
            jiff::Timestamp::from_second(start)
                .ok()
                .and_then(|at| calendar.session(at.in_tz("UTC").ok()?.date()))
                .map_or(start, |session| session.open.as_second())
        })
        .collect()
}

/// The bar entry `e`'s measure starts from: `e`; for `window` the bar
/// before it, an earnings row's at `report`'s close ([`stat::earnings_base`]);
/// none for a `path` whose span reaches before the bars held.
fn start(plan: &Plan, e: usize, report: Option<Option<usize>>) -> Option<usize> {
    match (plan.measure, report) {
        (Measure::Window, Some(base)) => base,
        (Measure::Window, None) => e.checked_sub(1),
        (Measure::Path { span: [before, _] }, _) if e < before => None,
        (Measure::Forward | Measure::Excursion | Measure::Path { .. }, _) => Some(e),
    }
}

/// Why an entry has no outcome over a horizon.
enum Unmeasured {
    /// It does not fit the bars held, or spans no bar.
    Unfit,
    /// The benchmark has no bar at its start or its end.
    Unbenched,
}

/// The outcome measured from bar `from` ([`start`]) to bar `end`, a
/// benchmark's return taken between its bars at the same two starts, judged
/// at its own `row` threshold where it has one.
#[allow(clippy::too_many_arguments)]
fn outcome(
    plan: &Plan,
    bars: &[Bar],
    close: &[f64],
    starts: &[i64],
    bench: Option<&HashMap<i64, f64>>,
    from: usize,
    end: usize,
    row: Option<f64>,
) -> Result<Outcome, Unmeasured> {
    if end <= from {
        return Err(Unmeasured::Unfit);
    }
    let h = end - from;
    let mut ret = match plan.measure {
        Measure::Window => stat::window(close, from, h),
        _ => stat::forward(close, from, h),
    }
    .ok_or(Unmeasured::Unfit)?;
    if let Some(bench) = bench {
        let (Some(at_end), Some(at_from)) = (bench.get(&starts[end]), bench.get(&starts[from]))
        else {
            return Err(Unmeasured::Unbenched);
        };
        ret -= at_end / at_from - 1.0;
    }
    let (mut favour, mut against) = (0.0, 0.0);
    if plan.measure == Measure::Excursion {
        let span = &bars[from + 1..=end];
        let high = span.iter().map(|b| b.high).fold(f64::MIN, f64::max);
        let low = span.iter().map(|b| b.low).fold(f64::MAX, f64::min);
        let (up, down) = (high / close[from] - 1.0, 1.0 - low / close[from]);
        (favour, against) = if plan.hit == Hit::Down {
            (down, up)
        } else {
            (up, down)
        };
    }
    let (reach, level, touched) = match &plan.hit {
        Hit::Touches { level, closes } => {
            let reach = match closes {
                None => path::reach(bars, from, end),
                Some(_) => (close[from..=end].iter())
                    .fold([f64::MAX, f64::MIN], |[low, high], &c| {
                        [low.min(c), high.max(c)]
                    }),
            };
            let level = match level {
                Level::Figure(level) => *level,
                // Each event's own; a base bar's is judged at the events' mean.
                Level::Column { .. } => f64::NAN,
            };
            (reach, level, stat::touched(&plan.hit, reach, level))
        }
        _ => ([0.0; 2], 0.0, false),
    };
    Ok(Outcome {
        ret,
        favour,
        against,
        threshold: row.map_or(plan.threshold, |row| scaled(row, h, plan.per_year)),
        touched,
        reach,
        level,
        points: close[end] - close[from],
    })
}

/// `threshold` as given; annualised over `per_year` bars, scaled to `h` of them.
fn scaled(threshold: f64, h: usize, per_year: Option<f64>) -> f64 {
    per_year.map_or(threshold, |n| threshold * (h as f64 / n).sqrt())
}

/// The bars a trigger holds at the close of, and each operand's series by bar.
pub type Fired<'a> = (Vec<usize>, Vec<(&'a Operand, Vec<f64>)>);

/// The bars of `bars` at whose close `trigger` holds, and each operand's
/// series by bar: computed as a chart binding would on `key`, a product's
/// column read as its alert reads it at each bar's close ([`events::column`]).
///
/// # Errors
/// An operand's series that does not compute or read, or a trigger that
/// does not replay.
pub fn fires<'a>(
    trigger: &'a Trigger,
    key: &SubscriptionKey,
    bars: &[Bar],
    ends: &[i64],
    cx: &feature::Reads,
) -> Result<Fired<'a>, String> {
    let mut columns = Vec::new();
    if let Trigger::Level { condition, .. } = trigger {
        for one in condition.operands().into_iter().flatten() {
            let column = match one {
                Operand::Indicator { indicator: plot } => {
                    crate::indicators::series(
                        cx.host,
                        Some(cx.desk),
                        &plot.name,
                        &plot.params,
                        key,
                        bars,
                        ends,
                        cx.lane,
                    )?
                    .into_iter()
                    .find(|(name, _)| *name == plot.plot)
                    .ok_or_else(|| format!("{} has no plot {}", plot.name, plot.plot))?
                    .1
                }
                Operand::Product { product } => {
                    let from = bars.first().map_or(0, |bar| bar.time);
                    events::column(product, &key.symbol, from, ends, cx.rows)?
                }
                _ => continue,
            };
            columns.push((one, column));
        }
    }
    let operands: Vec<_> = (columns.iter())
        .map(|(one, column)| (*one, column.as_slice()))
        .collect();
    let fired = crate::watches::replay(trigger, &operands, bars, cx.host, cx.desk)?;
    Ok((fired, columns))
}

/// The level column a `touches` hit judges at each of `bars` (closing at
/// `ends`), read as its trigger's product operand reads it ([`fires`]);
/// `None` for a figure or another hit.
///
/// # Errors
/// The column's read.
pub fn level_column(
    plan: &Plan,
    spec: &Spec,
    key: &SubscriptionKey,
    bars: &[Bar],
    ends: &[i64],
    rows: &ReadRows,
) -> Result<Option<Vec<f64>>, String> {
    let (
        Hit::Touches {
            level: Level::Column { column },
            ..
        },
        Events::Trigger { trigger, .. },
    ) = (&plan.hit, &spec.events)
    else {
        return Ok(None);
    };
    let Trigger::Level { condition, .. } = &**trigger else {
        return Ok(None);
    };
    let Some(Operand::Product { product }) =
        (condition.operands().into_iter().flatten()).find(|one| reads_column(one, column))
    else {
        return Ok(None);
    };
    let from = bars.first().map_or(0, |bar| bar.time);
    events::column(product, &key.symbol, from, ends, rows).map(Some)
}

/// `one` is a product operand reading `column`.
fn reads_column(one: &Operand, column: &str) -> bool {
    matches!(one, Operand::Product { product } if product.column == column)
}

#[cfg(test)]
pub(crate) mod tests {
    use serde_json::json;
    use taji_indicators::defs;
    use taji_types::px;

    use super::*;
    use crate::study::near::K;
    use crate::study::stat::{Finding, Verdict};
    use crate::study::{Closes, near, runs};

    /// A Monday, midnight UTC.
    const MONDAY: i64 = 1_704_067_200;

    /// `n` weekday bars: a seeded walk of steps under 0.6%, and with a
    /// `drift`, a 5% jump every tenth bar from bar 10, then `drift` a bar for
    /// the five bars after its entry, the bar after it, the other four bars
    /// of the ten giving it all back, so drift is not trend.
    pub(crate) fn walk(n: usize, drift: Option<f64>) -> Vec<OHLCV> {
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut close = 100.0;
        (0..n)
            .map(|i| {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                let noise = ((seed >> 32) as f64 / f64::from(u32::MAX) - 0.5) * 0.012;
                let step = match (drift, i >= 10, i % 10) {
                    (Some(_), true, 0) => 0.05,
                    (Some(drift), true, 2..=6) => noise + drift,
                    (Some(drift), true, _) => noise - (0.05 + 5.0 * drift) / 4.0,
                    _ => noise,
                };
                let open = close;
                close *= 1.0 + step;
                let week = (i / 5) as i64;
                let d = |v: f64| px::from_f64(v).unwrap();
                OHLCV {
                    time: MONDAY + (week * 7 + (i % 5) as i64) * 86_400,
                    open: d(open),
                    high: d(open.max(close) * 1.002),
                    low: d(open.min(close) * 0.998),
                    close: d(close),
                    volume: d(1_000.0),
                    ..OHLCV::default()
                }
            })
            .collect()
    }

    /// An indicator condition beside a trigger's first is refused, as an
    /// alert refuses it: a replay would judge it on the first's operands.
    #[test]
    fn a_triggers_and_that_is_an_indicator_condition_is_refused() {
        let rsi = json!({"when": "above", "of": {"indicator": {"name": "rsi", "params": {}, "plot": "rsi"}}, "price": 70});
        for events in [
            json!({"trigger": {"symbol": "equity:AAPL", "when": "above", "price": 100, "session": "regular", "and": [rsi]}}),
            json!({"list": [{"symbol": "equity:AAPL", "at_utc": 1_700_000_000}]}),
            json!({"list": [{"symbol": "equity:MSFT", "at_utc": 1_700_000_000}]}),
        ] {
            let mut body = json!({"events": events, "horizons": [1]});
            let trigger = json!({"symbol": "equity:AAPL", "when": "above", "price": 100, "session": "regular", "and": [rsi]});
            match body["events"]["list"][0]["symbol"].as_str() {
                Some("equity:AAPL") => {
                    body["only"] = json!([{"of": {"trigger": trigger}, "above": 0}])
                }
                Some(_) => body["splits"] = json!([{"of": {"trigger": trigger}, "above": 0}]),
                None => {}
            }
            let spec: Spec = serde_json::from_value(body).expect("a spec");
            let why = plan(&spec, 1_765_000_000).expect_err("refused");
            assert_eq!(why, "and: an indicator condition is the first condition");
        }
    }

    fn spike() -> Spec {
        serde_json::from_value(json!({
            "events": {"trigger": {"symbol": "equity:AAPL", "when": "moving_up_pct", "value": 3, "bars": 1, "session": "regular"}},
            "horizons": [1, 5],
        }))
        .expect("a spec")
    }

    fn listed(at: &[i64]) -> Spec {
        let list: Vec<_> = at
            .iter()
            .map(|at| json!({"symbol": "equity:AAPL", "at_utc": at}))
            .collect();
        serde_json::from_value(json!({"events": {"list": list}, "horizons": [1, 5]}))
            .expect("a spec")
    }

    /// `spec` run over `bars` in `dir`, at the last bar.
    pub(crate) fn run_on(spec: Spec, bars: &[OHLCV], dir: &Path) -> Result<Study, String> {
        run_reading(spec, bars, dir, &|_: &Get| Ok(Vec::new()))
    }

    /// [`run_on`] with `rows` answering every product read.
    fn run_reading(
        spec: Spec,
        bars: &[OHLCV],
        dir: &Path,
        rows: &ReadRows,
    ) -> Result<Study, String> {
        let host = IndicatorHost::of(defs::DEFS);
        let read = |_: &SubscriptionKey, _: i64, _: i64| Ok(bars.to_vec().into());
        let cx = Context {
            desk: DeskId::new(),
            dir,
            host: &host,
            lane: Lane::shared(),
            bars: &read,
            hold: &alone,
            progress: &|_, _, _| true,
            rows,
            assumed: &[],
            world: &World::default(),
            store: None,
            implied: None,
            now: bars.last().expect("bars").time + 86_400,
        };
        run(spec, &cx)
    }

    fn quote_batch(bid: f64, ask: f64) -> Vec<events::Served> {
        use arrow::array::Float64Array;
        let column = |v: f64| std::sync::Arc::new(Float64Array::from(vec![v])) as _;
        vec![
            arrow::array::RecordBatch::try_from_iter([("bid", column(bid)), ("ask", column(ask))])
                .unwrap()
                .into(),
        ]
    }

    fn listed_up(n: usize, bars: &[OHLCV]) -> Spec {
        let list: Vec<_> = (1..=n)
            .map(|i| json!({"symbol": "equity:AAPL", "at_utc": bars[i].time}))
            .collect();
        serde_json::from_value(json!({"events": {"list": list}, "horizons": [1], "hit": "up"}))
            .expect("a spec")
    }

    #[test]
    fn a_sided_study_reads_a_quote_for_its_newest_events_and_no_more() {
        let bars = compounding(60, 1.03);
        let asks = std::cell::RefCell::new(Vec::new());
        let rows = |g: &Get| match g.product {
            DataProduct::Quotes => {
                asks.borrow_mut().push(g.to);
                Ok(quote_batch(99.0, 101.0))
            }
            _ => Ok(Vec::new()),
        };
        let dir = tempfile::tempdir().unwrap();
        let study = run_reading(listed_up(40, &bars), &bars, dir.path(), &rows).expect("runs");
        assert_eq!(asks.borrow().len(), QUOTED);
        let edge = study.card.rows[0].scored.edge.as_ref().expect("an edge");
        let net = edge.net.as_ref().expect("a net edge");
        assert_eq!(net.n, QUOTED, "{}", study.card.text());
        assert!((net.spread - 0.02).abs() < 1e-12);
        assert_eq!(study.card.costs, stat::costs(true));
    }

    #[test]
    fn each_cost_ask_is_a_tail_at_the_entry_bars_end() {
        let bars = compounding(60, 1.03);
        let spec = listed_up(3, &bars);
        let symbol = taji_brokerage::parse_item("equity:AAPL").unwrap();
        let key = plan(&spec, bars[59].time + 86_400).unwrap().key(symbol);
        let (_, ends) = crate::indicators::classified_on(&key, &bars);
        let asks = std::cell::RefCell::new(Vec::new());
        let rows = |g: &Get| match g.product {
            DataProduct::Quotes => {
                asks.borrow_mut().push((g.from, g.limit, g.to));
                Ok(quote_batch(99.0, 101.0))
            }
            _ => Ok(Vec::new()),
        };
        let dir = tempfile::tempdir().unwrap();
        run_reading(spec, &bars, dir.path(), &rows).expect("runs");
        let want: Vec<_> = (1..=3)
            .rev()
            .map(|i| (None, Some(events::QUOTE_TAIL), ends[i]))
            .collect();
        assert_eq!(*asks.borrow(), want);
    }

    /// A 1-to-`to` forward split ex on `ex`, as the hub types it.
    fn split_on(ex: chrono::NaiveDate, to: i64) -> Vec<events::Served> {
        use taji_brokerage::reference::{Caev, corporate_actions};
        let row = corporate_actions::Row {
            id: "split".into(),
            symbol: "AAPL".into(),
            knowable_utc: 1,
            caev: Some(Caev::Splf),
            ratio_from: Some(rust_decimal::Decimal::ONE),
            ratio_to: Some(rust_decimal::Decimal::from(to)),
            ex_date: Some(ex),
            ..Default::default()
        };
        vec![corporate_actions::to_batch(&[row]).unwrap().into()]
    }

    /// `rows`' study of four long events on Tuesday to Friday, quoted 99/101.
    fn quoted_week(
        actions: &dyn Fn() -> Result<Vec<events::Served>, Unread>,
    ) -> (Vec<OHLCV>, stat::Edge) {
        let bars = compounding(60, 1.03);
        let asked = std::cell::Cell::new(0);
        let rows = |g: &Get| match g.product {
            DataProduct::Quotes => Ok(quote_batch(99.0, 101.0)),
            DataProduct::CorporateActions => {
                asked.set(asked.get() + 1);
                actions()
            }
            other => panic!("asked {other:?}"),
        };
        let dir = tempfile::tempdir().unwrap();
        let study = run_reading(listed_up(4, &bars), &bars, dir.path(), &rows).expect("runs");
        assert_eq!(asked.get(), 1, "one actions read a symbol");
        let edge = study.card.rows[0].scored.edge.expect("an edge");
        (bars, edge)
    }

    #[test]
    fn a_split_after_an_event_scales_its_quoted_points_to_the_bars_basis() {
        let thursday = chrono::DateTime::from_timestamp(compounding(4, 1.03)[3].time, 0)
            .unwrap()
            .date_naive();
        let (bars, edge) = quoted_week(&|| Ok(split_on(thursday, 2)));
        let close = |i: usize| px::to_f64(bars[i].close);
        // Tuesday's and Wednesday's 2.00 spreads are 1.00 on the 2-for-1 basis.
        let gross = (1..=4).map(|i| close(i + 1) - close(i)).sum::<f64>() / 4.0;
        let net = edge.net.expect("a net edge");
        let points = net.points.expect("points");
        assert!((points - (gross - 1.5)).abs() < 1e-9, "{points} vs {gross}");
        assert!((net.spread - 0.02).abs() < 1e-12);
    }

    #[test]
    fn a_refused_actions_read_keeps_the_net_return_and_drops_its_points() {
        let (_, edge) = quoted_week(&|| Err(Unread::from("corporate_actions: no".to_owned())));
        let net = edge.net.expect("a net edge");
        assert_eq!((net.n, net.points, net.usd), (4, None, None));
        assert!((net.ret - (edge.ret - 0.02)).abs() < 1e-12, "{}", net.ret);
    }

    #[test]
    fn a_future_reads_no_corporate_actions_and_keeps_its_points() {
        let bars = compounding(60, 1.03);
        let rows = |g: &Get| match g.product {
            DataProduct::Quotes => Ok(quote_batch(99.0, 101.0)),
            other => panic!("asked {other:?}"),
        };
        let list: Vec<_> = (1..=4)
            .map(|i| json!({"symbol": "future:ESZ26", "at_utc": bars[i].time}))
            .collect();
        let spec: Spec =
            serde_json::from_value(json!({"events": {"list": list}, "horizons": [1], "hit": "up"}))
                .expect("a spec");
        let dir = tempfile::tempdir().unwrap();
        let study = run_reading(spec, &bars, dir.path(), &rows).expect("runs");
        let edge = study.card.rows[0].scored.edge.expect("an edge");
        assert!(edge.net.expect("a net edge").points.is_some());
    }

    #[test]
    fn a_study_without_an_edge_reads_no_quote() {
        let bars = compounding(60, 1.03);
        let rows = |g: &Get| panic!("asked {:?}", g.product);
        let dir = tempfile::tempdir().unwrap();
        let list: Vec<_> = (1..=10)
            .map(|i| json!({"symbol": "equity:AAPL", "at_utc": bars[i].time}))
            .collect();
        let spec: Spec = serde_json::from_value(
            json!({"events": {"list": list}, "horizons": [1], "hit": "exceeds", "threshold": 0.01}),
        )
        .expect("a spec");
        let study = run_reading(spec, &bars, dir.path(), &rows).expect("runs");
        assert_eq!(study.card.costs, stat::costs(false));
    }

    #[test]
    fn a_refused_quote_read_is_asked_once_and_the_card_stays_before_costs() {
        let bars = compounding(60, 1.03);
        let asks = std::cell::Cell::new(0);
        let rows = |_: &Get| {
            asks.set(asks.get() + 1);
            Err(Unread::from("quotes: would buy: fetch it".to_owned()))
        };
        let dir = tempfile::tempdir().unwrap();
        let study = run_reading(listed_up(40, &bars), &bars, dir.path(), &rows).expect("runs");
        assert_eq!(asks.get(), 1);
        assert_eq!(study.card.costs, stat::costs(false));
    }

    /// A study run with `each_event`, as a playbook whose card leads with it
    /// runs, lists every case over the floor too, and no mean or edge.
    #[test]
    fn each_event_lists_every_case_over_the_floor_and_no_mean() {
        let bars = compounding(50, 1.03);
        let list: Vec<_> = (1..=40)
            .map(|i| json!({"symbol": "equity:AAPL", "at_utc": bars[i].time}))
            .collect();
        let spec: Spec = serde_json::from_value(
            json!({"events": {"list": list}, "horizons": [1], "each_event": true}),
        )
        .expect("a spec");
        let dir = tempfile::tempdir().unwrap();
        let study = run_on(spec, &bars, dir.path()).expect("runs");
        let row = serde_json::to_value(&study.card.rows[0]).unwrap();
        assert_eq!(row["all"]["n"], 40, "{row}");
        assert_eq!(row["finding"]["state"], "each_event", "{row}");
        assert_eq!(row["finding"]["cases"].as_array().map(Vec::len), Some(40));
        assert!(row["finding"].get("mean").is_none(), "{row}");
        assert!(row["edge"].is_null(), "{row}");
    }

    fn verdict(row: &card::Row) -> Option<Verdict> {
        row.scored.all.test.map(|test| test.verdict)
    }

    #[test]
    fn a_planted_drift_is_recovered_and_none_is_usual() {
        let dir = tempfile::tempdir().unwrap();
        let bars = walk(500, Some(0.01));
        let study = run_on(spike(), &bars, dir.path()).expect("runs");
        let card = &study.card;
        assert_eq!(card.symbols, ["equity:AAPL"]);
        assert_eq!(card.rows.len(), 2);
        // Each jump is judged at its bar's close and enters on the next bar.
        assert_eq!(card.rows[0].scored.events, 49);
        for row in &card.rows {
            assert_eq!(row.scored.all.hits, row.scored.all.n);
            assert_eq!(verdict(row), Some(Verdict::MoreOften), "{}", card.text());
        }
        let text = card.text();
        assert!(
            text.contains("5 days: up 49 of 49 times; any five days"),
            "{text}"
        );
        assert!(text.contains("more often than usual"), "{text}");
        assert!(text.contains(stat::FIXED), "{text}");
        assert!(
            text.contains("Assumed: measure forward, hit up, timeframe D"),
            "{text}"
        );

        // The same entries on a walk with no drift after them.
        let plain = walk(500, None);
        let at: Vec<i64> = (1..50).map(|i| plain[i * 10].time).collect();
        let plain = run_on(listed(&at), &plain, dir.path()).expect("runs");
        for row in &plain.card.rows {
            assert_eq!(row.scored.all.n, 49);
            assert_eq!(verdict(row), Some(Verdict::Usual), "{}", plain.card.text());
        }
    }

    #[test]
    fn an_event_enters_on_the_bar_after_the_close_it_fired_at() {
        let bars = walk(500, Some(0.01));
        let spec = spike();
        let plan = plan(&spec, bars[499].time).expect("plans");
        let key = plan.key(crate::it("equity:AAPL"));
        let (classified, ends) = crate::indicators::classified_on(&key, &bars);
        let host = IndicatorHost::of(defs::DEFS);
        let read = |_: &SubscriptionKey, _: i64, _: i64| Ok(Vec::new().into());
        let rows = |_: &Get| Ok(Vec::new());
        let dir = tempfile::tempdir().unwrap();
        let cx = Context {
            desk: DeskId::new(),
            dir: dir.path(),
            host: &host,
            lane: Lane::shared(),
            bars: &read,
            hold: &alone,
            progress: &|_, _, _| true,
            rows: &rows,
            assumed: &[],
            world: &World::default(),
            store: None,
            implied: None,
            now: 0,
        };
        let measured =
            measure(&spec, &plan, &key, &classified, &ends, None, &[], &cx).expect("measures");
        assert_eq!(measured.events[0].at, bars[11].time);
        // Every bar but the last has one bar after it; all but the last five, five.
        let of: Vec<usize> = measured.base.iter().map(|base| base.of).collect();
        assert_eq!(of, [499, 495]);
    }

    #[test]
    fn a_studys_base_holds_one_figure_a_bar_not_its_outcomes() {
        let bars = walk(5_000, None);
        let spec = listed(&[bars[100].time]);
        let plan = plan(&spec, bars[4_999].time + 86_400).expect("plans");
        let host = IndicatorHost::of(defs::DEFS);
        let read = |_: &SubscriptionKey, _: i64, _: i64| Ok(Vec::new().into());
        let rows = |_: &Get| Ok(Vec::new());
        let dir = tempfile::tempdir().unwrap();
        let cx = Context {
            desk: DeskId::new(),
            dir: dir.path(),
            host: &host,
            lane: Lane::shared(),
            bars: &read,
            hold: &alone,
            progress: &|_, _, _| true,
            rows: &rows,
            assumed: &[],
            world: &World::default(),
            store: None,
            implied: None,
            now: 0,
        };
        for k in 0..50 {
            let key = plan.key(crate::it(&format!("equity:SIM{k:02}")));
            let (classified, ends) = crate::indicators::classified_on(&key, &bars);
            let measured =
                measure(&spec, &plan, &key, &classified, &ends, None, &[], &cx).expect("measures");
            let figures: usize = (measured.base.iter())
                .map(|base| std::mem::size_of_val(&*base.bars))
                .sum();
            let held = std::mem::size_of_val(&*measured.base) + figures;
            // A start and a figure, 16 bytes, per bar and horizon.
            assert!(held < 2 * 5_000 * 16 + 1_000, "{held} bytes for 5,000 bars");
        }
    }

    #[test]
    fn overlapping_windows_count_once() {
        let dir = tempfile::tempdir().unwrap();
        let bars = walk(300, None);
        let at: Vec<i64> = (100..104).map(|i| bars[i].time).collect();
        let study = run_on(listed(&at), &bars, dir.path()).expect("runs");
        let [one, five] = &study.card.rows[..] else {
            panic!("two horizons")
        };
        assert_eq!((one.scored.events, one.scored.all.n), (4, 4));
        // Inside the first event's five bars the other three are dropped.
        assert_eq!((five.scored.events, five.scored.all.n), (1, 1));
    }

    #[test]
    fn under_the_floor_reads_insufficient() {
        let dir = tempfile::tempdir().unwrap();
        let bars = walk(300, Some(0.01));
        let at: Vec<i64> = (0..29).map(|i| bars[10 + i * 8].time).collect();
        let study = run_on(listed(&at), &bars, dir.path()).expect("runs");
        let card = &study.card;
        for row in &card.rows {
            assert_eq!(row.scored.all.n, 29);
            assert!(matches!(row.scored.finding, Finding::Insufficient { .. }));
        }
        let text = card.text();
        assert!(
            text.contains("insufficient: 29 separate periods, under 30"),
            "{text}"
        );
        assert!(text.contains(stat::LISTED), "{text}");
    }

    #[test]
    fn a_revises_raises_the_variant_count_and_divides_the_bar() {
        let dir = tempfile::tempdir().unwrap();
        let bars = walk(500, Some(0.01));
        let bar = |study: &Study| {
            study.card.rows[0]
                .scored
                .all
                .test
                .expect("over the floor")
                .bar
        };
        let first = run_on(spike(), &bars, dir.path()).expect("runs");
        assert_eq!((first.card.variant, first.card.on_focus), (1, 0));
        assert_eq!(bar(&first), 0.05);
        let mut spec = spike();
        spec.revises = Some(first.id.clone());
        let second = run_on(spec.clone(), &bars, dir.path()).expect("runs");
        assert_eq!(second.root, first.id);
        assert_eq!((second.card.variant, second.card.variants), (2, 2));
        assert_eq!(second.card.on_focus, 1);
        assert_eq!(bar(&second), 0.025);
        spec.revises = Some(second.id.clone());
        let third = run_on(spec, &bars, dir.path()).expect("runs");
        assert_eq!(
            (third.root.as_str(), third.card.variant),
            (first.id.as_str(), 3)
        );
        assert!(
            third
                .card
                .text()
                .contains("Variant 3 of 3; 2 other studies")
        );
        // A study asking another question starts its own lineage.
        let apart = run_on(listed(&[bars[100].time]), &bars, dir.path()).expect("runs");
        assert_eq!((apart.card.variant, apart.card.on_focus), (1, 3));
        assert!(
            dir.path()
                .join(STUDIES)
                .join(format!("{}.json", first.id))
                .is_file()
        );
        let mut spec = spike();
        spec.revises = Some("nope".into());
        assert!(run_on(spec, &bars, dir.path()).is_err());
    }

    #[test]
    fn a_run_that_measured_no_symbol_is_no_variant() {
        let dir = tempfile::tempdir().unwrap();
        let bars = walk(500, Some(0.01));
        let host = IndicatorHost::of(defs::DEFS);
        let unread = |_: &SubscriptionKey, _: i64, _: i64| Err(Unread::from("no bars".to_owned()));
        let cx = Context {
            desk: DeskId::new(),
            dir: dir.path(),
            host: &host,
            lane: Lane::shared(),
            bars: &unread,
            hold: &alone,
            progress: &|_, _, _| true,
            rows: &|_: &Get| Ok(Vec::new()),
            assumed: &[],
            world: &World::default(),
            store: None,
            implied: None,
            now: bars.last().expect("bars").time + 86_400,
        };
        let empty = run(spike(), &cx).expect("a run with a gap still ends");
        assert!(empty.card.symbols.is_empty());
        let first = run_on(spike(), &bars, dir.path()).expect("runs");
        assert_eq!((first.card.variant, first.card.variants), (1, 1));
        assert_eq!(first.card.on_focus, 0);
    }

    #[test]
    fn a_carried_count_joins_the_lineage_and_divides_the_bar() {
        let dir = tempfile::tempdir().unwrap();
        let bars = walk(500, Some(0.01));
        let bar = |study: &Study| {
            study.card.rows[0]
                .scored
                .all
                .test
                .expect("over the floor")
                .bar
        };
        let mut spec = spike();
        spec.carried = Some(9);
        let first = run_on(spec.clone(), &bars, dir.path()).expect("runs");
        assert_eq!((first.card.variant, first.card.variants), (10, 10));
        assert_eq!(bar(&first), 0.005);
        let mut revision = spike();
        revision.revises = Some(first.id.clone());
        let second = run_on(revision.clone(), &bars, dir.path()).expect("runs");
        assert_eq!(
            (second.root.as_str(), second.card.variant),
            (first.id.as_str(), 11)
        );
        let kept = stored(dir.path());
        assert!(kept.iter().all(|one| one.carried == 9));

        revision.carried = Some(1);
        let why = run_on(revision, &bars, dir.path()).expect_err("refused");
        assert_eq!(
            why,
            "carried and revises together: a revision takes its root's carried"
        );
    }

    #[test]
    fn a_stored_study_without_carried_or_as_loads_as_carrying_none() {
        let dir = tempfile::tempdir().unwrap();
        let bars = walk(500, Some(0.01));
        let first = run_on(spike(), &bars, dir.path()).expect("runs");
        let path = dir.path().join(STUDIES).join(format!("{}.json", first.id));
        let file: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert!(file.get("carried").is_none());
        assert!(file["spec"].get("carried").is_none() && file["spec"].get("as").is_none());
        let kept = stored(dir.path());
        assert_eq!((kept.len(), kept[0].carried), (1, 0));
        let mut spec = spike();
        spec.revises = Some(first.id);
        let second = run_on(spec, &bars, dir.path()).expect("runs");
        assert_eq!(second.card.variant, 2);
    }

    #[test]
    fn as_round_trips() {
        let spec: Spec = serde_json::from_value(json!({
            "events": {"list": [{"symbol": "equity:AAPL", "at_utc": 1}]},
            "as": "gap-fade",
        }))
        .expect("a spec");
        assert_eq!(spec.name.as_deref(), Some("gap-fade"));
        let back = serde_json::to_value(&spec).unwrap();
        assert_eq!(back["as"], "gap-fade");
        assert_eq!(serde_json::from_value::<Spec>(back).unwrap(), spec);
        let bare = serde_json::to_value(spike()).unwrap();
        assert!(bare.get("as").is_none() && bare.get("carried").is_none());
    }

    /// `n` weekday bars from [`MONDAY`], each close `step` times the last.
    fn compounding(n: usize, step: f64) -> Vec<OHLCV> {
        let d = |v: f64| px::from_f64(v).unwrap();
        (0..n)
            .map(|i| {
                let close = 100.0 * step.powi(i as i32);
                OHLCV {
                    time: MONDAY + ((i / 5) * 7 + i % 5) as i64 * 86_400,
                    open: d(close),
                    high: d(close),
                    low: d(close),
                    close: d(close),
                    volume: d(1_000.0),
                    ..OHLCV::default()
                }
            })
            .collect()
    }

    /// `spec` run over `bars_of` each symbol, at the day after `last`.
    fn run_each(
        spec: Spec,
        bars_of: &dyn Fn(&Subject) -> Vec<OHLCV>,
        last: i64,
        dir: &Path,
    ) -> Result<Study, String> {
        let host = IndicatorHost::of(defs::DEFS);
        let read = |key: &SubscriptionKey, _: i64, _: i64| Ok(bars_of(&key.symbol).into());
        let rows = |_: &Get| Ok(Vec::new());
        let cx = Context {
            desk: DeskId::new(),
            dir,
            host: &host,
            lane: Lane::shared(),
            bars: &read,
            hold: &alone,
            progress: &|_, _, _| true,
            rows: &rows,
            assumed: &[],
            world: &World::default(),
            store: None,
            implied: None,
            now: last + 86_400,
        };
        run(spec, &cx)
    }

    #[test]
    fn a_close_past_the_level_hits_where_a_trade_through_it_does_not() {
        // Flat at 100; 30 events wick to 94 and close at 100 two bars on, 10 close at 96.
        let entries: Vec<usize> = (0..40).map(|i| 10 + 20 * i).collect();
        let len = 10 + 20 * 40;
        let (mut lows, mut closes) = (vec![99.5; len], vec![100.0; len]);
        for (i, &e) in entries.iter().enumerate() {
            if i < 30 {
                lows[e + 2] = 94.0;
            } else {
                (lows[e + 2], closes[e + 2]) = (95.5, 96.0);
            }
        }
        let d = |v: f64| px::from_f64(v).unwrap();
        let bars: Vec<OHLCV> = (0..len)
            .map(|i| OHLCV {
                time: MONDAY + ((i / 5) * 7 + i % 5) as i64 * 86_400,
                open: d(100.0),
                high: d(100.5),
                low: d(lows[i]),
                close: d(closes[i]),
                volume: d(1_000.0),
                ..OHLCV::default()
            })
            .collect();
        let at: Vec<i64> = entries.iter().map(|&e| bars[e].time).collect();
        let scored = |closes: Option<Closes>| {
            let mut spec = listed(&at);
            spec.horizons = Some(Horizons::Bars(vec![5]));
            spec.hit = Some(Hit::Touches {
                level: Level::Figure(97.0),
                closes,
            });
            let dir = tempfile::tempdir().unwrap();
            let study = run_on(spec, &bars, dir.path()).expect("runs");
            let scored = study.card.rows[0].scored.clone();
            let Finding::Rate { base, .. } = scored.finding else {
                panic!("over the floor")
            };
            (scored.all.n, scored.all.hits, base, scored.lead)
        };
        // Each base bar, every session open, judged over the same five bars.
        let base = |hit: &dyn Fn(usize) -> bool| {
            (0..len - 5).filter(|&e| hit(e)).count() as f64 / (len - 5) as f64
        };
        // The reach runs from the base bar's own close.
        let traded = base(&|e| closes[e] <= 97.0 || (e + 1..=e + 5).any(|i| lows[i] <= 97.0));
        let closed = base(&|e| (e..=e + 5).any(|i| closes[i] < 97.0));
        let (n, hits, rate, lead) = scored(None);
        assert_eq!((n, hits, rate), (40, 40, traded));
        assert!(lead.starts_with("traded through 97 40 of 40"), "{lead}");
        let (n, hits, rate, lead) = scored(Some(Closes::Below));
        assert_eq!((n, hits, rate), (40, 10, closed));
        assert!(lead.starts_with("closed below 97 10 of 40"), "{lead}");
        assert!(closed < traded);
    }

    #[test]
    fn each_split_scores_its_sides_apart_under_a_bar_divided_by_every_side() {
        // Flat at 100; 40 events close up a point on their entry bar, 20 down.
        let entries: Vec<usize> = (0..60).map(|i| 10 + 5 * i).collect();
        let len = 10 + 5 * 60;
        let mut closes = vec![100.0_f64; len];
        for (i, &e) in entries.iter().enumerate() {
            closes[e] = if i < 40 { 101.0 } else { 99.0 };
        }
        let d = |v: f64| px::from_f64(v).unwrap();
        let bars: Vec<OHLCV> = (0..len)
            .map(|i| OHLCV {
                time: MONDAY + ((i / 5) * 7 + i % 5) as i64 * 86_400,
                open: d(100.0),
                high: d(closes[i].max(100.0)),
                low: d(closes[i].min(100.0)),
                close: d(closes[i]),
                volume: d(1_000.0),
                ..OHLCV::default()
            })
            .collect();
        let mut spec = listed(&entries.iter().map(|&e| bars[e].time).collect::<Vec<_>>());
        spec.horizons = Some(Horizons::Bars(vec![1]));
        spec.splits = serde_json::from_value(json!([
            {"of": {"trend": 1}, "above": 0},
            {"of": "time", "above": -1, "as": ["Any time", "None"]},
        ]))
        .expect("splits");
        let dir = tempfile::tempdir().unwrap();
        let card = run_on(spec, &bars, dir.path()).expect("runs").card;
        assert_eq!(card.rows.len(), 1);
        assert_eq!(card.rows[0].scored.all.n, 60);
        let counts = |k: usize| -> Vec<(bool, usize)> {
            (card.splits[k].rows.iter())
                .map(|row| (row.above, row.scored.all.n))
                .collect()
        };
        assert_eq!(counts(0), [(true, 40), (false, 20)]);
        // Every daily bar is minute 0 of its session: the side at or below is empty.
        assert_eq!(counts(1), [(true, 60), (false, 0)]);
        assert!(card.splits[1].rows[1].scored.all.test.is_none());
        let test = card.splits[0].rows[0]
            .scored
            .all
            .test
            .expect("over the floor");
        assert_eq!(test.bar, stat::ALPHA / 4.0);
        assert!(card.splits[0].rows[1].scored.all.test.is_none());
        let text = card.text();
        assert!(
            text.contains("1 day, trend over 1 bars above 0: "),
            "{text}"
        );
        assert!(text.contains("1 day, None: "), "{text}");
    }

    /// `walk(500)` with an event every tenth bar, `[1, 5]` apart, so none
    /// falls inside another's horizon, narrowed by `only` where given.
    fn narrowed(only: Option<serde_json::Value>) -> card::Card {
        let bars = walk(500, None);
        let at: Vec<i64> = (1..49).map(|i| bars[10 * i].time).collect();
        let mut body = serde_json::to_value(listed(&at)).expect("serializes");
        body["splits"] = json!([{"of": {"trend": 1}, "above": 0}]);
        if let Some(only) = only {
            body["only"] = only;
        }
        let spec: Spec = serde_json::from_value(body).expect("a spec");
        let dir = tempfile::tempdir().unwrap();
        run_on(spec, &bars, dir.path()).expect("runs").card
    }

    #[test]
    fn a_narrowed_run_counts_what_the_matching_split_side_does() {
        let whole = narrowed(None);
        for holds in [true, false] {
            let only = narrowed(Some(
                json!([{"of": {"trend": 1}, "above": 0, "holds": holds}]),
            ));
            let side: Vec<&stat::Scored> = (whole.splits[0].rows.iter())
                .filter(|row| row.above == holds)
                .map(|row| &row.scored)
                .collect();
            assert_eq!(only.rows.len(), side.len());
            for (row, side) in only.rows.iter().zip(side) {
                assert!(row.scored.all.n < whole.rows[0].scored.all.n);
                assert!(row.scored.all.hits > 0);
                assert_eq!(row.scored.all.n, side.all.n, "holds {holds}");
                assert_eq!(row.scored.all.hits, side.all.hits, "holds {holds}");
                let test = |s: &stat::Scored| s.all.test.map(|t| (t.base_hits, t.p));
                assert_eq!(test(&row.scored), test(side), "holds {holds}");
            }
        }
    }

    #[test]
    fn a_narrowed_run_says_so_in_the_cards_words() {
        assert_eq!(narrowed(None).narrowed, None);
        let one = narrowed(Some(json!([{"of": {"trend": 1}, "above": 0}])));
        assert_eq!(
            one.narrowed.as_deref(),
            Some("Only where trend over 1 bars is above 0")
        );
        assert!(
            one.text()
                .contains("Only where trend over 1 bars is above 0.")
        );
        let two = narrowed(Some(json!([
            {"of": {"trend": 1}, "above": 0, "holds": false},
            {"of": "gap", "above": -1.5},
        ])));
        assert_eq!(
            two.narrowed.as_deref(),
            Some("Only where trend over 1 bars is at or below 0 and gap is above -1.5")
        );
    }

    /// A trigger feature is 1 where it holds, else 0: its split's sides and
    /// its `only` read where it holds or does not, and an above outside
    /// [0, 1) parts nothing, so it is refused.
    #[test]
    fn a_trigger_feature_reads_as_where_it_holds_or_does_not() {
        let bars = walk(500, None);
        let at: Vec<i64> = (1..49).map(|i| bars[10 * i].time).collect();
        let trigger =
            json!({"symbol": "equity:AAPL", "when": "above", "price": 100, "session": "regular"});
        let Trigger::Level { condition, .. } =
            serde_json::from_value(trigger.clone()).expect("a trigger")
        else {
            unreachable!("a level trigger");
        };
        let words = condition.words();
        let mut body = serde_json::to_value(listed(&at)).expect("serializes");
        body["splits"] = json!([{"of": {"trigger": trigger}, "above": 0}]);
        body["only"] = json!([{"of": {"trigger": trigger}, "above": 0, "holds": false}]);
        let spec: Spec = serde_json::from_value(body).expect("a spec");
        let dir = tempfile::tempdir().unwrap();
        let card = run_on(spec.clone(), &bars, dir.path()).expect("runs").card;
        assert_eq!(
            card.splits[0].sides,
            [
                format!("where {words} holds"),
                format!("where {words} does not hold")
            ]
        );
        assert_eq!(
            card.narrowed,
            Some(format!("Only where {words} does not hold"))
        );
        for above in [-0.5, 1.0, 2.0] {
            let mut split = spec.clone();
            split.splits[0].above = above;
            let mut only = spec.clone();
            only.only[0].above = above;
            for one in [split, only] {
                let why = plan(&one, MONDAY).unwrap_err();
                assert!(
                    why.starts_with("a trigger feature is 1 where it holds, else 0"),
                    "{above}: {why}"
                );
            }
        }
    }

    /// A trigger feature is replayed on each event's own bars: one naming a
    /// symbol the study does not read is refused, not judged on another's.
    #[test]
    fn a_trigger_feature_on_a_symbol_the_study_does_not_read_is_refused() {
        let mut body = serde_json::to_value(listed(&[MONDAY])).expect("serializes");
        let on = |symbol: &str| json!([{"of": {"trigger": {"symbol": symbol, "when": "above", "price": 20, "session": "regular"}}, "above": 0}]);
        body["only"] = on("equity:AAPL");
        let spec: Spec = serde_json::from_value(body.clone()).expect("a spec");
        assert!(plan(&spec, MONDAY + 86_400).is_ok());
        body["only"] = on("index:$VIX");
        let spec: Spec = serde_json::from_value(body).expect("a spec");
        let why = plan(&spec, MONDAY + 86_400).unwrap_err();
        assert!(
            why.starts_with(
                "a trigger feature is replayed on the study's symbols: index:$VIX is not one"
            ),
            "{why}"
        );
    }

    #[test]
    fn an_event_whose_narrowing_feature_is_unread_is_dropped() {
        let bars = walk(100, None);
        // The first bar's gap has no prior close: unread.
        let at = [bars[0].time, bars[20].time, bars[40].time];
        let card = |holds: bool| {
            let mut body = serde_json::to_value(listed(&at)).expect("serializes");
            body["horizons"] = json!([1]);
            body["only"] = json!([{"of": "gap", "above": -1, "holds": holds}]);
            let spec: Spec = serde_json::from_value(body).expect("a spec");
            let dir = tempfile::tempdir().unwrap();
            run_on(spec, &bars, dir.path()).expect("runs").card
        };
        assert_eq!(card(true).rows[0].scored.events, 2);
        assert_eq!(card(false).rows[0].scored.events, 0);
    }

    #[test]
    fn only_is_refused_where_it_cannot_read() {
        let mut body = serde_json::to_value(spike()).expect("serializes");
        body["only"] = json!([{"of": "time", "above": 0}]);
        let spec: Spec = serde_json::from_value(body).expect("a spec");
        assert!(plan(&spec, MONDAY).is_ok());
        let refused = |change: fn(&mut Spec)| {
            let mut one = spec.clone();
            change(&mut one);
            plan(&one, MONDAY).unwrap_err()
        };
        let why = refused(|s| s.measure = Some(Measure::Window));
        assert!(
            why.starts_with("a window's move starts the bar before entry") && why.contains("only"),
            "{why}"
        );
        let why = refused(|s| s.only[0].above = f64::NAN);
        assert!(why.starts_with("only's above is a figure"), "{why}");
        let why = refused(|s| s.only[0].of = FeatureOf::Trend(0));
        assert!(why.starts_with("trend is over one bar or more"), "{why}");
    }

    #[test]
    fn each_unsplit_row_draws_its_moves_in_bins_beside_the_base() {
        let bars = walk(500, None);
        let at: Vec<i64> = (1..49).map(|i| bars[10 * i].time).collect();
        let run = |width: f64| {
            let mut spec = listed(&at);
            spec.bins = Some(width);
            let dir = tempfile::tempdir().unwrap();
            run_on(spec, &bars, dir.path()).expect("runs").card
        };
        let card = run(0.5);
        assert_eq!(card.rows.len(), 2);
        for row in &card.rows {
            let d = row.distribution.as_ref().expect("over the floor");
            assert_eq!(d.counts.iter().sum::<usize>(), row.scored.all.n);
            assert_eq!(d.base.len(), d.counts.len());
            assert_eq!(row.too_narrow, None);
        }
        assert_ne!(card.rows[0].distribution, card.rows[1].distribution);
        let text = card.text();
        assert!(text.contains("5 days: moves in 0.5 bins from "), "{text}");
        let narrow = run(1e-9);
        assert!(narrow.rows.iter().all(|row| row.distribution.is_none()));
        assert_eq!(narrow.rows[0].too_narrow, Some(1e-9));
        let text = narrow.text();
        assert!(
            text.contains("1 day: moves would need over 1000 bins of 0.000000001; widen bins."),
            "{text}"
        );
    }

    /// 40 whole 12-bar 5m sessions and a forming 10th-bar one from the first
    /// US-equity opens of 2024, each wandering about 100 its own way; an event
    /// at each session's third bar, a second on session 5's tenth.
    pub(crate) fn sessions_5m() -> (Vec<OHLCV>, Vec<i64>) {
        use taji_brokerage::calendar::{SessionCalendar, sessions};
        let opens: Vec<i64> = sessions(
            SessionCalendar::UsEquities,
            jiff::civil::date(2024, 1, 2),
            jiff::civil::date(2024, 4, 30),
        )
        .into_iter()
        .take(41)
        .map(|s| s.open.as_second())
        .collect();
        let d = |v: f64| px::from_f64(v).unwrap();
        let mut bars = Vec::new();
        let mut at = Vec::new();
        for (s, &open) in opens.iter().enumerate() {
            let held = if s == 40 { 10 } else { 12 };
            let tilt = ((s * 7) % 5) as f64 - 2.0;
            for k in 0..held {
                let close = 100.0 + 0.1 * tilt * k as f64 + 0.05 * ((s + k) % 3) as f64;
                bars.push(OHLCV {
                    time: open + 300 * k as i64,
                    open: d(close - 0.02),
                    high: d(close + 0.05),
                    low: d(close - 0.05),
                    close: d(close),
                    volume: d(1_000.0),
                    ..OHLCV::default()
                });
                if k == 2 || (s == 5 && k == 9) {
                    at.push(open + 300 * k as i64);
                }
            }
        }
        (bars, at)
    }

    /// [`sessions_5m`]'s whole sessions, a path study split on time above 5
    /// minutes with an event on one symbol at each first bar and on another
    /// at each third: the whole's periods keep each first-bar one and drop
    /// the third, 2 bars on, while the side above has only the third-bar
    /// ones. With those third-bar entries.
    pub(crate) fn split_paths() -> (Vec<OHLCV>, Spec, Vec<i64>) {
        let (bars, _) = sessions_5m();
        let opens: Vec<i64> = (0..40).map(|s| bars[s * 12].time).collect();
        let thirds: Vec<i64> = opens.iter().map(|open| open + 600).collect();
        let on = |symbol: &str, at: &[i64]| -> Vec<serde_json::Value> {
            (at.iter())
                .map(|at| json!({"symbol": symbol, "at_utc": at}))
                .collect()
        };
        let list = [on("equity:AAPL", &opens), on("equity:MSFT", &thirds)].concat();
        let spec = serde_json::from_value(json!({
            "events": {"list": list, "timeframe": "5m"},
            "measure": {"path": {"span": [0, 6]}},
            "splits": [{"of": "time", "above": 5}],
            "from_utc": bars[0].time,
            "to_utc": bars[bars.len() - 1].time + 300,
        }))
        .expect("a spec");
        (bars, spec, thirds)
    }

    #[test]
    fn a_split_sides_lines_are_its_own_events() {
        let (bars, spec, thirds) = split_paths();
        let dir = tempfile::tempdir().unwrap();
        let card = run_on(spec, &bars, dir.path()).expect("runs").card;
        let whole: Vec<i64> = (card.rows[0].paths.as_ref().expect("a path study").lines)
            .iter()
            .map(|line| line.at)
            .collect();
        assert!(whole.iter().all(|at| !thirds.contains(at)), "{whole:?}");
        let [above, below] = card.splits[0].lines.as_ref().expect("a side's lines");
        let at = |lines: &[path::PathLine]| lines.iter().map(|line| line.at).collect::<Vec<_>>();
        assert_eq!(at(above), thirds);
        assert_eq!(at(below), whole);
        assert!(above.iter().all(|line| line.reach.highs.len() == 7));
    }

    /// [`sessions_5m`]'s whole sessions, session `s` with an event at bar
    /// `s % 12`, a path study ranking days on time alone, stored in `dir`;
    /// and the bars with today's session grown by two bars.
    fn timed(dir: &Path) -> (StudyRun, Vec<OHLCV>) {
        let (mut bars, _) = sessions_5m();
        let list: Vec<_> = (0..40)
            .map(|s| json!({"symbol": "equity:AAPL", "at_utc": bars[s * 12 + s % 12].time}))
            .collect();
        let spec = serde_json::from_value(json!({
            "events": {"list": list, "timeframe": "5m"},
            "measure": {"path": {"span": [0, 6]}},
            "near": [{"of": "time"}],
        }))
        .expect("a spec");
        let id = run_on(spec, &bars, dir).expect("runs").id;
        let stored = runs::study(dir, id.parse().unwrap()).expect("stored");
        let last = bars[bars.len() - 1];
        for k in 1..=2 {
            bars.push(OHLCV {
                time: last.time + 300 * k,
                ..last
            });
        }
        (stored, bars)
    }

    /// `run` read with `bars` held, as of the last one's close.
    fn read_with(run: &mut StudyRun, bars: &[OHLCV]) {
        let held = |_: &SubscriptionKey, from: i64, _: i64| {
            Ok(bars
                .iter()
                .filter(|b| b.time >= from)
                .cloned()
                .collect::<Vec<_>>()
                .into())
        };
        let rows = |_: &Get| Ok(Vec::new());
        runs::today(
            run,
            &feature::Reads {
                bars: &held,
                rows: &rows,
                host: &IndicatorHost::default(),
                desk: DeskId::new(),
                lane: Lane::shared(),
                now: bars[bars.len() - 1].time + 300,
            },
        );
    }

    fn nearest(run: &StudyRun) -> &near::NearDay {
        &run.card.as_ref().unwrap().near.as_ref().unwrap().days[0]
    }

    #[test]
    fn a_read_after_todays_features_change_ranks_another_day_first() {
        let dir = tempfile::tempdir().unwrap();
        let (mut stored, bars) = timed(dir.path());
        // Today's tenth bar is minute 45: the days entering at minute 45 lead.
        assert_eq!(nearest(&stored).features, [Some(45.0)]);
        assert!(runs::forming(&stored));
        read_with(&mut stored, &bars);
        let near = stored.card.as_ref().unwrap().near.as_ref().unwrap();
        assert_eq!(
            (near.today.through_utc, &near.today.features[..]),
            (bars[bars.len() - 1].time, &[Some(55.0)][..])
        );
        assert_eq!(nearest(&stored).features, [Some(55.0)]);
        assert_eq!(near.today.line.len(), 12);
        // A day new to the five is drawn again off its bars: its whole session.
        let line = &nearest(&stored).line;
        assert_eq!((line.len(), line[0][0], line[11][0]), (12, 0.0, 55.0));
    }

    /// The study `id` stored in `dir` stamped `format`; unstamped with none.
    pub(crate) fn restamp(dir: &Path, id: &str, format: Option<u32>) {
        let path = dir
            .join(crate::desks_dir::STUDIES)
            .join(format!("{id}.json"));
        let mut body: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let fields = body.as_object_mut().unwrap();
        match format {
            Some(format) => fields.insert("format".into(), format.into()),
            None => fields.remove("format"),
        };
        std::fs::write(&path, serde_json::to_vec(&body).unwrap()).unwrap();
    }

    /// `reply` is the one refusal of a study an older Taji stored.
    pub(crate) fn is_older(reply: &crate::wire::Reply) {
        let body: serde_json::Value = serde_json::from_slice(&reply.body).unwrap();
        assert_eq!(
            (reply.status, &body["error"], &body["reason"]),
            (409, &json!("stored_older"), &json!(runs::OLDER))
        );
    }

    #[test]
    fn a_near_study_an_older_taji_stored_is_refused_its_rank_again() {
        let dir = tempfile::tempdir().unwrap();
        let (stored, _) = timed(dir.path());
        assert_eq!(stored.refused, None);
        for format in [None, Some(card::FORMAT - 1)] {
            restamp(dir.path(), &stored.id, format);
            let older = runs::study(dir.path(), stored.id.parse().unwrap()).unwrap();
            assert!(!runs::forming(&older));
            assert_eq!(older.card.as_ref().unwrap().near, None);
            is_older(&older.refused.unwrap().into());
        }
    }

    #[test]
    fn a_list_serves_a_current_study_whole_and_an_older_near_one_with_its_refusal() {
        let dir = tempfile::tempdir().unwrap();
        let (current, _) = timed(dir.path());
        let (older, _) = timed(dir.path());
        restamp(dir.path(), &older.id, None);
        let listed = runs::Runs::default().list(DeskId(uuid::Uuid::nil()), Some(dir.path()));
        let of = |id: &str| listed.0.iter().find(|run| run.id == id).expect("listed");
        assert_eq!(of(&current.id), &current);
        let served = of(&older.id);
        assert_eq!(served.refused, Some(runs::older()));
        let card = served.card.as_ref().expect("its card");
        let rows = |card: &card::Card| serde_json::to_value(&card.rows).unwrap();
        assert_eq!(card.near, None);
        assert_eq!(rows(card), rows(older.card.as_ref().unwrap()));
        let body = serde_json::to_value(served).unwrap();
        assert_eq!(
            (&body["refused"]["error"], &body["refused"]["reason"]),
            (&json!("stored_older"), &json!(runs::OLDER))
        );
    }

    /// A stored study whose spec or card no longer reads is listed refused,
    /// that member `null`, never skipped.
    #[test]
    fn a_stored_study_that_no_longer_reads_is_listed_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (spec_gone, _) = timed(dir.path());
        let (card_gone, _) = timed(dir.path());
        let edit = |id: &str, change: fn(&mut serde_json::Value)| {
            let path = (dir.path().join(crate::desks_dir::STUDIES)).join(format!("{id}.json"));
            let mut body: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            change(&mut body);
            std::fs::write(&path, serde_json::to_vec(&body).unwrap()).unwrap();
        };
        edit(&spec_gone.id, |body| {
            body["spec"]["split"] = json!({"column": "iv", "above": 0});
        });
        edit(&card_gone.id, |body| {
            let distribution = &mut body["card"]["rows"][0]["distribution"];
            distribution.as_object_mut().unwrap().remove("unit");
        });
        let listed = runs::Runs::default().list(DeskId(uuid::Uuid::nil()), Some(dir.path()));
        for (id, gone, reason) in [
            (&spec_gone.id, "spec", runs::UNREAD),
            (&card_gone.id, "card", runs::OLDER),
        ] {
            let served = listed.0.iter().find(|run| &run.id == id).expect("listed");
            let body = serde_json::to_value(served).unwrap();
            assert_eq!(
                (
                    &body["refused"]["error"],
                    &body["refused"]["reason"],
                    &body[gone]
                ),
                (&json!("stored_older"), &json!(reason), &json!(null)),
                "{gone}"
            );
            let one = runs::study(dir.path(), id.parse().unwrap()).expect("read");
            assert_eq!(&one, served);
        }
    }

    pub(crate) fn near_spec(at: &[i64], bars: &[OHLCV]) -> Spec {
        let list: Vec<_> = (at.iter())
            .map(|at| json!({"symbol": "equity:AAPL", "at_utc": at}))
            .collect();
        serde_json::from_value(json!({
            "events": {"list": list, "timeframe": "5m"},
            "measure": {"path": {"span": [0, 6]}},
            "hit": {"touches": {"level": 100, "closes": "below"}},
            "splits": [{"of": "time", "above": 5}],
            "near": [{"of": "time"}, {"of": "gap"}, {"as": "trend", "of": {"trend": 3}}],
            "bins": 0.1,
            "from_utc": bars[0].time,
            "to_utc": bars[bars.len() - 1].time + 300,
        }))
        .expect("a spec")
    }

    #[test]
    fn the_days_most_like_today_are_counted_ones_from_other_sessions() {
        let (bars, at) = sessions_5m();
        let dir = tempfile::tempdir().unwrap();
        let card = run_on(near_spec(&at, &bars), &bars, dir.path())
            .expect("runs")
            .card;
        let near = card.near.as_ref().expect("near");
        assert_eq!(near.on, ["time", "gap", "trend"]);
        let paths = card.rows[0].paths.as_ref().expect("a path study");
        let lined: Vec<i64> = paths.lines.iter().map(|line| line.at).collect();
        // The forming session's event has a path too: it is still no day.
        assert!(lined.contains(&at[at.len() - 1]), "{lined:?}");
        let today_open = bars[40 * 12].time;
        assert_eq!(near.days.len(), K);
        let mut opens: Vec<i64> = near.days.iter().map(|day| day.open_utc).collect();
        opens.sort_unstable();
        opens.dedup();
        assert_eq!(opens.len(), K);
        for day in &near.days {
            assert_ne!(day.open_utc, today_open);
            assert!(lined.contains(&day.at), "{}", day.at);
            assert_eq!(day.line[0][0], 0.0);
            assert_eq!(day.line.len(), 12);
            assert_eq!(day.features.len(), 3);
        }
        assert!(near.days.windows(2).all(|w| w[0].matched >= w[1].matched));
        assert_eq!(near.today.open_utc, today_open);
        assert_eq!(near.today.through_utc, bars[bars.len() - 1].time);
        assert_eq!(near.today.line.len(), 10);
        assert_eq!(
            near.today.line[9],
            [45.0, bars_close(&bars[bars.len() - 1]) - 100.0]
        );
        assert_eq!(near.today.features[0], Some(45.0));
        let text = card.text();
        assert!(
            text.contains("Most like today on time, gap, trend: "),
            "{text}"
        );
    }

    fn bars_close(bar: &OHLCV) -> f64 {
        px::to_f64(bar.close)
    }

    #[test]
    fn two_runs_of_one_spec_agree() {
        let (bars, at) = sessions_5m();
        let run = || {
            let dir = tempfile::tempdir().unwrap();
            run_on(near_spec(&at, &bars), &bars, dir.path())
                .expect("runs")
                .card
        };
        let (one, two) = (run(), run());
        assert!(one.near.is_some() && !one.splits.is_empty());
        assert!(one.rows[0].distribution.is_some());
        assert_eq!(one, two);
        assert_eq!(
            serde_json::to_string(&one).unwrap(),
            serde_json::to_string(&two).unwrap()
        );
    }

    #[test]
    fn the_base_rate_judges_each_bar_on_its_own_symbol() {
        // A rises 3% every bar and B falls 3%: every bar of each exceeds 2%,
        // though the two pooled on one bar would move nothing.
        let (a, b) = (compounding(50, 1.03), compounding(50, 0.97));
        let mut list: Vec<_> = (1..=40)
            .map(|i| json!({"symbol": "equity:SIMA", "at_utc": a[i].time}))
            .collect();
        list.push(json!({"symbol": "equity:SIMB", "at_utc": b[45].time}));
        let spec = serde_json::from_value(json!({
            "events": {"list": list},
            "horizons": [1], "hit": "exceeds", "threshold": 0.02,
        }))
        .unwrap();
        let bars_of = |symbol: &Subject| {
            if *symbol == crate::it("equity:SIMA") {
                a.clone()
            } else {
                b.clone()
            }
        };
        let dir = tempfile::tempdir().unwrap();
        let study = run_each(spec, &bars_of, a[49].time, dir.path()).expect("runs");
        let row = &study.card.rows[0];
        let Finding::Rate { base, .. } = row.scored.finding else {
            panic!("over the floor: {}", study.card.text())
        };
        assert_eq!(base, 1.0, "{}", study.card.text());
        assert_eq!(verdict(row), Some(Verdict::Usual));
    }

    /// `spec` planned and measured over each symbol's bars.
    fn measured_each(spec: &Spec, each: &[(String, Vec<OHLCV>)]) -> (Plan, Vec<Measured>) {
        let last = each[0].1.last().expect("bars").time;
        let plan = plan(spec, last + 86_400).expect("plans");
        let host = IndicatorHost::of(defs::DEFS);
        let read = |_: &SubscriptionKey, _: i64, _: i64| Ok(Vec::new().into());
        let rows = |_: &Get| Ok(Vec::new());
        let dir = tempfile::tempdir().unwrap();
        let cx = Context {
            desk: DeskId::new(),
            dir: dir.path(),
            host: &host,
            lane: Lane::shared(),
            bars: &read,
            hold: &alone,
            progress: &|_, _, _| true,
            rows: &rows,
            assumed: &[],
            world: &World::default(),
            store: None,
            implied: None,
            now: 0,
        };
        let measured = (each.iter())
            .map(|(symbol, bars)| {
                let key = plan.key(crate::it(symbol));
                let (classified, ends) = crate::indicators::classified_on(&key, bars);
                measure(spec, &plan, &key, &classified, &ends, None, &[], &cx).expect("measures")
            })
            .collect();
        (plan, measured)
    }

    /// 400 seeded days of four quiet names, which never move 2%, and four wild
    /// ones on one market. An idea that fires on days picked at random is worth
    /// nothing, so "moves over 2%" is called different at most one time in
    /// twenty, whether every name fires at once or each on its own days. The
    /// first kind is what each name's days counted one at a time gets wrong:
    /// eight names' mean moves less than a name. The seed is fixed and the
    /// draws are integers, so the counts are the same on every machine.
    #[test]
    fn a_basket_is_judged_against_its_own_names() {
        const NAMES: usize = 8;
        const DAYS: usize = 400;
        const IDEAS: usize = 100;
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        // In [0, 1].
        let mut next = || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 32) as f64 / f64::from(u32::MAX)
        };
        let market: Vec<f64> = (0..=DAYS).map(|_| 2.0 * next() - 1.0).collect();
        let d = |v: f64| px::from_f64(v).unwrap();
        let each: Vec<(String, Vec<OHLCV>)> = (0..NAMES)
            .map(|k| {
                let most = if k < NAMES / 2 { 0.01 } else { 0.1 };
                let mut close = 100.0;
                let bars = (market.iter().enumerate())
                    .map(|(i, market)| {
                        close *= 1.0 + most * (market + 2.0 * (2.0 * next() - 1.0)) / 3.0;
                        OHLCV {
                            time: MONDAY + ((i / 5) * 7 + i % 5) as i64 * 86_400,
                            open: d(close),
                            high: d(close),
                            low: d(close),
                            close: d(close),
                            volume: d(1_000.0),
                            ..OHLCV::default()
                        }
                    })
                    .collect();
                (format!("equity:SIM{k}"), bars)
            })
            .collect();
        // An event on every day of every name, from which each idea takes its own.
        let list: Vec<_> = (each.iter())
            .flat_map(|(symbol, bars)| {
                (bars[..DAYS].iter()).map(move |bar| json!({"symbol": symbol, "at_utc": bar.time}))
            })
            .collect();
        let spec: Spec = serde_json::from_value(json!({
            "events": {"list": list},
            "horizons": [1], "hit": "exceeds", "threshold": 0.02,
        }))
        .unwrap();
        let (plan, measured) = measured_each(&spec, &each);
        assert!(measured.iter().all(|m| m.events.len() == DAYS));
        let base: Vec<&[stat::Base]> = measured.iter().map(|m| m.base.as_slice()).collect();
        let frame = stat::Frame {
            hit: plan.judged(),
            benchmark: None,
            bar: "day",
            horizons: &plan.horizons,
            calendar: &measured[0].starts,
            sessions: &measured[0].sessions,
            variants: 1,
            multiplier: None,
        };
        let one_at_a_time = {
            let hits: usize = base.iter().map(|base| base[0].hits).sum();
            hits as f64 / (NAMES * DAYS) as f64
        };
        // Of the ideas, how many the study calls different, and how many the
        // names' days counted one at a time would.
        let called = |fires: &mut dyn FnMut() -> [bool; NAMES]| {
            let (mut own, mut old) = (0, 0);
            for _ in 0..IDEAS {
                let days: Vec<[bool; NAMES]> = (0..DAYS).map(|_| fires()).collect();
                let (mut events, mut symbols) = (Vec::new(), Vec::new());
                for (k, m) in measured.iter().enumerate() {
                    for (day, event) in days.iter().zip(&m.events) {
                        if day[k] {
                            events.push(event.clone());
                            symbols.push(k);
                        }
                    }
                }
                let all = stat::score(&events, &symbols, &base, &frame)[0].all;
                let test = all.test.expect("over the floor");
                own += usize::from(test.verdict != Verdict::Usual);
                old += usize::from(stat::binomial(all.hits, all.n, one_at_a_time) < stat::ALPHA);
            }
            (own, old)
        };
        let (together, old) = called(&mut || [next() < 0.5; NAMES]);
        assert!(old >= 95, "the old rate errs on these prices: {old}");
        assert!(together <= IDEAS / 20, "every name at once: {together}");
        let (apart, _) = called(&mut || std::array::from_fn(|_| next() < 1.0 / 16.0));
        assert!(apart <= IDEAS / 20, "each name on its own days: {apart}");
    }

    /// The whole card: two names that fire together are set against the two on
    /// any day, in those words; each split side and each symbol's own rows are
    /// set against the names they hold.
    #[test]
    fn a_basket_card_says_the_same_names_and_counts_them_together() {
        // A moves 3% every bar and B 1%: their mean never passes 2%.
        let (a, b) = (compounding(50, 1.03), compounding(50, 0.99));
        let list: Vec<_> = (1..=40)
            .flat_map(|i| {
                ["equity:SIMA", "equity:SIMB"]
                    .map(|symbol| json!({"symbol": symbol, "at_utc": a[i].time}))
            })
            .collect();
        let spec = serde_json::from_value(json!({
            "events": {"list": list},
            "horizons": [1], "hit": "exceeds", "threshold": 0.02,
            "splits": [{"of": {"trend": 1}, "above": 0}],
        }))
        .unwrap();
        let bars_of = |symbol: &Subject| {
            if *symbol == crate::it("equity:SIMA") {
                a.clone()
            } else {
                b.clone()
            }
        };
        let dir = tempfile::tempdir().unwrap();
        let card = run_each(spec, &bars_of, a[49].time, dir.path())
            .expect("runs")
            .card;
        let words = |scored: &stat::Scored| (scored.lead.clone(), scored.verdict.clone());
        let said = |lead: &str| (lead.to_owned(), "no different from usual".to_owned());
        assert_eq!(
            words(&card.rows[0].scored),
            said("beyond the threshold 0 of 40 times; the same names on any day, 0 of 40")
        );
        // A alone is above, B alone below.
        assert_eq!(
            card.splits[0]
                .rows
                .iter()
                .map(|row| words(&row.scored))
                .collect::<Vec<_>>(),
            [
                said("beyond the threshold 40 of 40 times; the same names on any day, 40 of 40"),
                said("beyond the threshold 0 of 40 times; the same names on any day, 0 of 40"),
            ]
        );
        assert_eq!(
            (card.by_symbol.iter())
                .map(|one| words(&one.rows[0].scored))
                .collect::<Vec<_>>(),
            [
                said("beyond the threshold 40 of 40 times; any day, 40 of 40"),
                said("beyond the threshold 0 of 40 times; any day, 0 of 40"),
            ]
        );
    }

    /// One symbol's usual rate is its bars that hit of its bars counted, to
    /// the last digit, in every tally and in the words it always had; and the
    /// wire fixture's card reads as it was stored.
    #[test]
    fn one_symbols_usual_rate_and_words_stay_as_they_were() {
        let drifting = walk(500, Some(0.01));
        for change in [
            json!({}),
            json!({"measure": "excursion"}),
            json!({"hit": "exceeds", "threshold": 0.01}),
        ] {
            let mut body = serde_json::to_value(spike()).expect("serializes");
            (body.as_object_mut().unwrap()).extend(change.as_object().unwrap().clone());
            let spec: Spec = serde_json::from_value(body).expect("a spec");
            let each = [("equity:AAPL".to_owned(), drifting.clone())];
            let (plan, measured) = measured_each(&spec, &each);
            let card = card::card(&plan, &measured, Vec::new(), 1, 0, None);
            for ((row, base), span) in
                (card.rows.iter().zip(&measured[0].base)).zip(["day", "five days"])
            {
                let scored = &row.scored;
                let rate = base.hits as f64 / base.of as f64;
                let Finding::Rate { base, .. } = scored.finding else {
                    panic!("over the floor: {change}")
                };
                assert_eq!(base, rate, "{change}");
                for tally in [&scored.all, &scored.rest] {
                    let test = tally.test.expect("over the floor");
                    assert_eq!(test.base_hits, (rate * tally.n as f64).round() as usize);
                    assert_eq!(test.p, stat::binomial(tally.hits, tally.n, rate));
                }
                let (n, usual) = (scored.all.n, scored.all.test.unwrap().base_hits);
                let want = format!(" of {n} times; any {span}, {usual} of {n}");
                assert!(scored.lead.ends_with(&want), "{}", scored.lead);
            }
        }
        let (bars, at) = sessions_5m();
        let dir = tempfile::tempdir().unwrap();
        let card = run_on(near_spec(&at, &bars), &bars, dir.path())
            .expect("runs")
            .card;
        let run: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/fixtures/wire/desk-study.json"))
                .unwrap();
        let stored: card::Card = serde_json::from_value(run["card"].clone()).unwrap();
        let read = |card: &card::Card| -> Vec<_> {
            (card.rows.iter().map(|row| &row.scored))
                .chain(card.splits[0].rows.iter().map(|row| &row.scored))
                .map(|s| {
                    let counts = [&s.all, &s.recent, &s.rest]
                        .map(|t| (t.n, t.hits, t.test.map(|test| test.base_hits)));
                    (s.lead.clone(), s.verdict.clone(), counts)
                })
                .collect()
        };
        assert_eq!(read(&card), read(&stored));
    }

    /// A many-symbol card carries each symbol's rows as the study of that
    /// symbol alone reads them, so a card linked to a chart re-filters by its
    /// symbol; a one-symbol card carries none.
    #[test]
    fn a_many_symbol_card_carries_each_symbols_rows_as_its_own_study() {
        let (a, b) = (compounding(50, 1.03), compounding(50, 0.97));
        let events = |symbol: &str, bars: &[OHLCV], at: &[usize]| -> Vec<serde_json::Value> {
            (at.iter())
                .map(|&i| json!({"symbol": symbol, "at_utc": bars[i].time}))
                .collect()
        };
        let (on_a, on_b) = (
            events("equity:SIMA", &a, &(1..=30).collect::<Vec<_>>()),
            events("equity:SIMB", &b, &[40, 45]),
        );
        let spec = |list: Vec<serde_json::Value>| -> Spec {
            serde_json::from_value(json!({
                "events": {"list": list},
                "horizons": [1], "hit": "exceeds", "threshold": 0.02,
            }))
            .unwrap()
        };
        let bars_of = |symbol: &Subject| {
            if *symbol == crate::it("equity:SIMA") {
                a.clone()
            } else {
                b.clone()
            }
        };
        let run = |list: Vec<serde_json::Value>| {
            let dir = tempfile::tempdir().unwrap();
            run_each(spec(list), &bars_of, a[49].time, dir.path()).expect("runs")
        };
        let both = run([on_a.clone(), on_b.clone()].concat()).card;
        let symbols: Vec<&str> = both.by_symbol.iter().map(|s| s.symbol.as_str()).collect();
        assert_eq!(symbols, ["equity:SIMA", "equity:SIMB"], "{}", both.text());
        for (one, list) in both.by_symbol.iter().zip([on_a, on_b]) {
            let alone = run(list).card;
            assert_eq!(one.rows, alone.rows, "{}", one.symbol);
            assert!(alone.by_symbol.is_empty(), "one symbol carries none");
        }
        assert_ne!(both.by_symbol[0].rows, both.rows, "pooled apart");
    }

    #[test]
    fn a_stored_study_with_a_member_this_taji_does_not_know_still_counts() {
        let dir = tempfile::tempdir().unwrap();
        let bars = walk(500, Some(0.01));
        let first = run_on(spike(), &bars, dir.path()).expect("runs");
        let path = dir.path().join(STUDIES).join(format!("{}.json", first.id));
        let mut stored: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        stored["spec"]["later"] = json!(true);
        std::fs::write(&path, serde_json::to_vec(&stored).unwrap()).unwrap();
        let mut spec = spike();
        spec.revises = Some(first.id.clone());
        let second = run_on(spec, &bars, dir.path()).expect("runs");
        assert_eq!((second.card.variant, second.card.on_focus), (2, 1));
    }

    #[test]
    fn a_benchmark_missing_a_bar_leaves_only_the_spans_it_misses_uncounted() {
        // Every calendar day for the symbol; weekdays alone for the benchmark.
        let week = |i: usize| MONDAY + i as i64 * 86_400;
        let d = |v: f64| px::from_f64(v).unwrap();
        let bar = |time: i64, close: f64| OHLCV {
            time,
            open: d(close),
            high: d(close),
            low: d(close),
            close: d(close),
            volume: d(1_000.0),
            ..OHLCV::default()
        };
        let coin: Vec<OHLCV> = (0..70)
            .map(|i| bar(week(i), 100.0 + (i % 3) as f64))
            .collect();
        let spy: Vec<OHLCV> = (0..70)
            .filter(|i| i % 7 < 5)
            .map(|i| bar(week(i), 400.0))
            .collect();
        let list: Vec<_> = (1..=49)
            .map(|i| json!({"symbol": "crypto:BTC/USD", "at_utc": week(i)}))
            .collect();
        let spec = serde_json::from_value(json!({
            "events": {"list": list}, "horizons": [1], "benchmark": "equity:SPY",
        }))
        .unwrap();
        let bars_of = |symbol: &Subject| {
            if *symbol == crate::it("equity:SPY") {
                spy.clone()
            } else {
                coin.clone()
            }
        };
        let dir = tempfile::tempdir().unwrap();
        let study = run_each(spec, &bars_of, week(69), dir.path()).expect("runs");
        let card = &study.card;
        assert_eq!(card.symbols, ["crypto:BTC/USD"], "{}", card.text());
        // Monday to Thursday entries end on a weekday; Friday to Sunday ones do not.
        assert_eq!(card.rows[0].scored.events, 28, "{}", card.text());
        let [gap] = &card.gaps[..] else {
            panic!("one gap: {}", card.text())
        };
        assert_eq!(gap.symbol.as_deref(), Some("crypto:BTC/USD"));
        assert_eq!(gap.need.class.as_deref(), Some("equity"));
        assert_eq!(
            gap.why,
            "21 events had no equity:SPY bar at the start or end of their span, the first 2024-01-05; \
             29 bars of the base rate had no equity:SPY bar at the start or end of their span, the first 2024-01-05: not counted"
        );
    }

    #[test]
    fn the_bar_still_forming_is_no_event_and_no_base_bar() {
        let bars = walk(300, None);
        let mut spec = listed(&[bars[150].time, bars[299].time]);
        spec.measure = Some(Measure::Window);
        spec.horizons = Some(Horizons::Bars(vec![1]));
        let dir = tempfile::tempdir().unwrap();
        // An hour into the last bar's day: it has not closed.
        let study = run_each(
            spec,
            &|_| bars.clone(),
            bars[299].time - 86_400 + 3_600,
            dir.path(),
        )
        .expect("runs");
        assert_eq!(study.card.to_utc, Some(bars[298].time));
        assert_eq!(study.card.rows[0].scored.events, 1, "{}", study.card.text());
    }

    #[test]
    fn a_split_on_a_figure_read_now_is_refused_by_c4() {
        let mut spec = spike();
        spec.splits = vec![SplitBy {
            of: FeatureOf::Column {
                column: "iv_rank".into(),
            },
            above: 50.0,
            sides: None,
        }];
        let why = plan(&spec, MONDAY).unwrap_err();
        assert!(why.starts_with("C4: "), "{why}");
    }

    /// A trigger or an event's column is judged at the entry bar: a window's
    /// move starts the bar before. `near` reads every bar: a trigger is a
    /// series there, an event's column is none.
    #[test]
    fn trigger_and_column_features_are_refused_beside_a_window_and_a_column_in_near() {
        let trigger = json!({"trigger": {"symbol": "equity:AAPL", "when": "moving_up_pct", "value": 1, "bars": 1, "session": "regular"}});
        let column = json!({"column": "eps_surprise_pct"});
        let earnings = json!({"product": "earnings", "symbols": ["equity:AAPL"]});
        for (body, refusal) in [
            (json!({"splits": [{"of": trigger, "above": 0}]}), None),
            (json!({"splits": [{"of": column, "above": 0}]}), None),
            (
                json!({"splits": [{"of": trigger, "above": 0}], "measure": "window"}),
                Some("a window's move starts the bar before entry"),
            ),
            (
                json!({"only": [{"of": column, "above": 0}], "measure": "window"}),
                Some("a window's move starts the bar before entry"),
            ),
            (json!({"near": [{"of": trigger}]}), None),
            (
                json!({"near": [{"of": column}]}),
                Some("near reads its features at every bar"),
            ),
        ] {
            let mut body = body;
            body["events"] = earnings.clone();
            body["horizons"] = json!([1]);
            let spec: Spec = serde_json::from_value(body.clone()).expect("a spec");
            match (plan(&spec, MONDAY), refusal) {
                (Ok(_), None) => {}
                (Err(why), Some(refusal)) => assert!(why.starts_with(refusal), "{body}: {why}"),
                (got, _) => panic!("{body}: {got:?}"),
            }
        }
    }

    #[test]
    fn splits_near_and_bins_are_refused_where_they_cannot_read() {
        let time = || SplitBy {
            of: FeatureOf::Time,
            above: 0.0,
            sides: None,
        };
        let near = || Feature {
            of: FeatureOf::Gap,
            name: None,
        };
        let mut spec = spike();
        spec.splits = vec![time()];
        spec.near = vec![near()];
        spec.bins = Some(0.25);
        assert!(plan(&spec, MONDAY).is_ok());
        type Change = fn(&mut Spec);
        let cases: [(&str, Change); 10] = [
            ("near and bins read one symbol's bars", |s| {
                s.events = serde_json::from_value(json!({"trigger": {"symbol": "equity:AAPL", "when": "moving_up_pct", "value": 3, "bars": 1, "session": "regular"}, "symbols": ["equity:AAPL", "equity:MSFT"]})).expect("events");
            }),
            ("near and bins read one symbol's bars", |s| {
                s.events = serde_json::from_value(json!({"rank": "t", "top": 3, "each": "week"}))
                    .expect("events");
                s.from_utc = Some(0);
            }),
            ("near and bins count price's own moves", |s| {
                s.benchmark = Some(crate::it("equity:SPY"));
            }),
            ("bins is a width in price units above 0", |s| {
                s.bins = Some(0.0)
            }),
            ("bins is a width in price units above 0", |s| {
                s.bins = Some(f64::NAN);
            }),
            ("a window's move starts the bar before entry", |s| {
                s.measure = Some(Measure::Window);
            }),
            ("trend is over one bar or more", |s| {
                s.near[0].of = FeatureOf::Trend(0);
            }),
            ("trend is over one bar or more", |s| {
                s.splits[0].of = FeatureOf::Trend(0);
            }),
            ("a split's above is a figure", |s| {
                s.splits[0].above = f64::INFINITY;
            }),
            ("timeframe weekly: ", |s| {
                s.splits[0].of = FeatureOf::Close {
                    symbol: crate::it("index:$VIX"),
                    timeframe: Some("weekly".into()),
                };
            }),
        ];
        for (refusal, change) in cases {
            let mut one = spec.clone();
            change(&mut one);
            let why = plan(&one, MONDAY).unwrap_err();
            assert!(why.starts_with(refusal), "{refusal}: {why}");
        }
    }

    #[test]
    fn excursion_and_path_with_a_benchmark_are_refused() {
        let mut spec = spike();
        spec.benchmark = Some(crate::it("equity:SPY"));
        assert!(plan(&spec, MONDAY).is_ok());
        spec.measure = Some(Measure::Excursion);
        let why = plan(&spec, MONDAY).unwrap_err();
        assert!(
            why.starts_with("an excursion measures price's own runs"),
            "{why}"
        );
        spec.measure = Some(Measure::Path { span: [5, 10] });
        spec.horizons = None;
        let why = plan(&spec, MONDAY).unwrap_err();
        assert!(why.starts_with("a path draws price's own returns"), "{why}");
    }

    #[test]
    fn touches_with_a_benchmark_is_refused() {
        let mut spec = spike();
        spec.hit = Some(Hit::Touches {
            level: crate::study::Level::Figure(104.0),
            closes: None,
        });
        assert!(plan(&spec, MONDAY).is_ok());
        spec.benchmark = Some(crate::it("equity:SPY"));
        let why = plan(&spec, MONDAY).unwrap_err();
        assert!(why.starts_with("touches tests a price level"), "{why}");
    }

    /// A study whose bars the hub served names that provider on its card,
    /// and the study stored reads it back; a card stored before `sources`
    /// reads them empty.
    #[test]
    fn a_cards_sources_name_the_provider_that_served_its_bars() {
        use taji_trading::hub::fake::{D0, DAY, seed_aapl_on, store, stored_hub};
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (_tmp, store) = store();
        seed_aapl_on(&store, taji_types::Adjustment::SplitSpinoff, 10.0, 60);
        let hub = stored_hub(&runtime, &store);
        let now = D0 + 60 * DAY;
        let read = hub_bars(hub.as_ref(), now);
        let rows = |_: &Get| Ok(Vec::new());
        let host = IndicatorHost::of(defs::DEFS);
        let dir = tempfile::tempdir().unwrap();
        let cx = Context {
            desk: DeskId::new(),
            dir: dir.path(),
            host: &host,
            lane: Lane::shared(),
            bars: &read,
            hold: &alone,
            progress: &|_, _, _| true,
            rows: &rows,
            assumed: &[],
            world: &World::default(),
            store: None,
            implied: None,
            now,
        };
        let at: Vec<i64> = (1..8).map(|i| D0 + i * 7 * DAY).collect();
        let mut spec = listed(&at);
        spec.from_utc = Some(D0);
        spec.to_utc = Some(now - 1);
        let study = run(spec, &cx).expect("runs");
        assert_eq!(
            study.card.sources.providers,
            ["alpaca"],
            "{}",
            study.card.text()
        );
        assert_eq!(study.card.sources.tools, []);
        let stored = runs::studies(dir.path());
        let card = stored[0].1.card.as_ref().expect("its card");
        assert_eq!(card.sources, study.card.sources);
        let mut older = serde_json::to_value(card).unwrap();
        older.as_object_mut().unwrap().remove("sources");
        let older: Card = serde_json::from_value(older).expect("reads");
        assert_eq!(older.sources, card::CardSources::default());
    }

    /// An earnings study run with `each_event` says for how many reports a
    /// chain was held, and from which day chains are recorded, only beside a
    /// store; any other study says nothing.
    #[test]
    fn an_earnings_card_names_its_held_implied_moves_only_beside_a_store() {
        let aapl = crate::it("equity:AAPL");
        let earnings = |each_event: bool| {
            let spec: Spec = serde_json::from_value(json!({
                "events": {"product": "earnings", "symbols": ["equity:AAPL"]},
                "measure": "window", "horizons": [1], "each_event": each_event,
            }))
            .expect("a spec");
            plan(&spec, MONDAY).expect("plans")
        };
        let store = Store::temp();
        let symbols = std::slice::from_ref(&aapl);
        assert_eq!(implied_moves(&earnings(true), (0, 2), symbols, None), None);
        assert_eq!(
            implied_moves(&earnings(false), (0, 2), symbols, Some(&store)),
            None
        );
        assert_eq!(
            implied_moves(&earnings(true), (0, 2), symbols, Some(&store)).as_deref(),
            Some(
                "Implied moves: no option chain of AAPL is recorded yet. Taji records one at each \
                 close while it runs and the symbol is watchlisted or held."
            )
        );
        // 2026-11-14 03:00Z: still the 13th in New York.
        let chain = taji_brokerage::chain::Chain {
            underlying: "AAPL".into(),
            provider: taji_alpaca::provider(),
            spot: None,
            ts: jiff::Timestamp::from_second(1_794_625_200).expect("an instant"),
            expiries: Vec::new(),
            rows: Vec::new(),
            warnings: Vec::new(),
            feed: None,
        };
        store.put_chain(&chain, &aapl).expect("held");
        store.settled().expect("settled");
        assert_eq!(
            implied_moves(&earnings(true), (1, 2), symbols, Some(&store)).as_deref(),
            Some(
                "Implied moves: held for 1 of 2 reports. Option chains are recorded from 2026-11-13."
            )
        );
    }

    /// A study reading products the recorder keeps names the New York day its
    /// recorded inputs all start, the latest of their first held days, read
    /// anywhere in its spec; one reading none names none.
    #[test]
    fn a_recorded_products_card_names_its_first_held_day() {
        use arrow::datatypes::{DataType, Field, Schema};
        use taji_trading::hub::store::ProductKey;
        let manifest = Manifest::parse(
            r#"
id = "toy-v7"
name = "Toy"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["bin"]

[[sources]]
id = "toy-v7"
reads = [
    { class = "equity", product = "toy-v7.levels", span = "live", delay_s = 0 },
    { class = "equity", product = "toy-v7.marks", span = "live", delay_s = 0 },
    { class = "equity", product = "toy-v7.flows", span = "live", delay_s = 0 },
]

[[products]]
name = "levels"
description = "Levels."
shape = "values"
store = true
columns = [{ name = "ts_utc", type = "int" }, { name = "v", type = "float" }]

[[products]]
name = "marks"
description = "Marks."
shape = "values"
store = true
columns = [{ name = "ts_utc", type = "int" }, { name = "v", type = "float" }]

[[products]]
name = "flows"
description = "Flows."
shape = "values"
columns = [{ name = "ts_utc", type = "int" }, { name = "v", type = "float" }]
"#,
        );
        let product = |name: &str| {
            let schema = std::sync::Arc::new(Schema::new(vec![
                Field::new("ts_utc", DataType::Int64, false),
                Field::new("v", DataType::Float64, true),
            ]));
            DataProduct::register(&format!("toy-v7.{name}"), "Toy.", &[], schema)
                .expect("registers")
        };
        let provider = ProviderId::register("toy-v7").expect("a provider id");
        let store = Store::temp();
        // 2026-11-14 03:00Z: still the 13th in New York.
        let first = 1_794_625_200;
        for (name, from) in [
            ("levels", first),
            ("marks", first + 86_400),
            ("flows", first),
        ] {
            let key = ProductKey::own(
                provider,
                product(name),
                taji_brokerage::InstrumentClass::Equity,
                Some("AAPL".into()),
                &BTreeMap::new(),
            );
            let rows: Vec<(i64, String)> = [from, from + 86_400]
                .iter()
                .map(|&t| (t, format!(r#"{{"ts_utc":{t},"v":1.0}}"#)))
                .collect();
            store
                .write(&key, &rows, (from, from + 86_401), from + 86_401)
                .expect("written");
        }
        store.settled().expect("settled");
        let symbols = [crate::it("equity:AAPL")];
        let plugins = [manifest];
        let spec =
            |spec: serde_json::Value| -> Spec { serde_json::from_value(spec).expect("a spec") };
        let events = |name: &str| {
            spec(
                serde_json::json!({"events": {"product": format!("toy-v7.{name}"), "symbols": ["equity:AAPL"]}}),
            )
        };
        let on = |name: &str| {
            serde_json::json!({
                "symbol": "equity:AAPL", "when": "above", "session": "regular", "price": 1.0,
                "of": {"product": {"name": format!("toy-v7.{name}"), "column": "v"}},
            })
        };
        let day = |spec: &Spec| recorded_from(spec, &symbols, &plugins, &store);
        assert_eq!(
            day(&events("levels")).as_deref(),
            Some("Recorded history starts on 2026-11-13.")
        );
        assert_eq!(
            day(&spec(
                serde_json::json!({"events": {"trigger": on("levels")}})
            ))
            .as_deref(),
            Some("Recorded history starts on 2026-11-13.")
        );
        assert_eq!(
            day(&spec(serde_json::json!({
                "events": {"trigger": on("levels")},
                "splits": [{"of": {"product": {"name": "toy-v7.marks", "column": "v"}}, "above": 0}],
            })))
            .as_deref(),
            Some("Recorded history starts on 2026-11-14.")
        );
        assert_eq!(day(&events("flows")), None);
        assert_eq!(
            day(&spec(
                serde_json::json!({"events": {"trigger": on("flows")}})
            )),
            None
        );
    }
}
