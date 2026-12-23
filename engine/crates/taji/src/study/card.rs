//! A study's card: its measured symbols pooled and scored by [`stat::score`],
//! with the lines every result carries, and its text form. The kernel words
//! all of it; the agent quotes it (Guide8).

use std::collections::HashMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use taji_brokerage::Tried;
use taji_plugin::Need;
use taji_types::{Timeframe, px};

use super::feature;
use super::near;
use super::path::{self, KeptLine, Path, PathLine, Paths, Reach};
use super::run::{Measured, Plan};
use super::stat::{self, Assumed, Frame, Scored, SinceKept, Tally};
use super::{Event, Events, Horizon, Measure, Spec};
use crate::badge::Sourced;

/// What a study answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Card {
    /// The symbols measured; each of the rest is one of `gaps`.
    pub symbols: Vec<String>,
    /// The bars' interval word.
    pub timeframe: String,
    /// One bar of it, singular: `day`, `hour`.
    pub bar: String,
    /// The first bar measured, UTC seconds; `null` with none.
    pub from_utc: Option<i64>,
    /// The last bar measured.
    pub to_utc: Option<i64>,
    /// This study's place in its lineage: variant k of n.
    pub variant: u32,
    /// Studies in its lineage when it ran, this one included.
    pub variants: u32,
    /// Other studies on these symbols on this desk in the last 90 days.
    pub on_focus: usize,
    /// A kept study's periods entering since Keep; `null` unkept.
    #[serde(default)]
    pub since_kept: Option<SinceKept>,
    /// One per horizon in the spec's order.
    pub rows: Vec<Row>,
    /// Where it measured more than one symbol, each one's rows in `symbols`'
    /// order, as a study of that symbol alone reads them; empty otherwise. A
    /// card linked to a chart draws its symbol's.
    #[serde(default)]
    pub by_symbol: Vec<SymbolRows>,
    /// Each of the spec's `splits`, its events scored apart by side.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub splits: Vec<SplitCard>,
    /// With `near`, the counted days most like today; `null` otherwise or
    /// with nothing measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub near: Option<near::Near>,
    /// Each symbol not measured, and why; and each measured one whose events
    /// or base bars had no benchmark bar at the start or end of their span,
    /// those not counted.
    pub gaps: Vec<Gap>,
    /// Every parameter Taji defaulted (Guide11).
    pub assumed: Vec<Assumed>,
    /// `Events chosen by your agent.` where the agent chose the events;
    /// `null` otherwise.
    pub listed: Option<String>,
    /// The spec's `only` in words, "Only where gap is above 0"; `null` unnarrowed.
    #[serde(default)]
    pub narrowed: Option<String>,
    /// A rank study's: the ranking's inputs that were not point-in-time,
    /// named; `null` with none.
    #[serde(default)]
    pub not_point_in_time: Option<String>,
    /// `On the source's own times, which Taji cannot check.` where an event
    /// came from a row its source stated the time of; `null` otherwise.
    #[serde(default)]
    pub stated: Option<String>,
    /// Where it reads products only the recorder holds (a stored plugin
    /// product, a chain, a tape column), "Recorded history starts on
    /// YYYY-MM-DD.", the latest New York day of their first held rows;
    /// absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recorded_from: Option<String>,
    /// An earnings study run with `each_event` beside a store: for how many
    /// of its reports the options' implied move was recorded, and since when;
    /// absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub implied_moves: Option<String>,
    /// Whether returns are net of costs.
    pub costs: String,
    /// Whether delisted symbols are in the sample.
    pub survivorship: String,
    /// The line every card carries: what it reports is the past, not
    /// advice, each event judged at its bar's close.
    pub fixed: String,
    /// What it read; empty on a card stored before cards carried it.
    #[serde(default)]
    pub sources: CardSources,
}

/// What a study read: one set for all its rows.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CardSources {
    /// The provider ids whose bars or events it measured, in the hub's order.
    pub providers: Vec<String>,
    /// Each Desk custom, written plugin version or process plugin whose output
    /// it read (a trigger operand, its events' product), `badge` `null`.
    pub tools: Vec<Sourced>,
}

/// One horizon, scored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Row {
    #[serde(flatten)]
    pub scored: Scored,
    /// A `path` study's summary; `null` otherwise.
    pub paths: Option<Paths>,
    /// With `bins`, the periods' moves in price-unit bins beside the base's;
    /// a `path` without them, its returns at the row's horizon in percent bins; `null` otherwise,
    /// under the floor, or where `too_narrow` is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distribution: Option<stat::Distribution>,
    /// The spec's `bins` where the moves would need over 1000 bins of it,
    /// so none is drawn; `null` otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub too_narrow: Option<f64>,
}

/// The format of a stored study, stamped on it: bumped whenever what it
/// keeps beside its card ([`Kept`]) changes, or what its spec and card hold.
pub const FORMAT: u32 = 2;

/// What a stored study keeps beside its card, which is not served.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Kept {
    /// Each row's path lines' [`Reach`], by row, each on its line's `at`.
    reach: Vec<Vec<LineReach>>,
    /// Each split's [`SplitCard::lines`].
    split_lines: Vec<Option<[Vec<KeptLine>; 2]>>,
    /// `near`'s [`near::Pool`].
    near_pool: Option<near::Pool>,
}

/// A path line's [`Reach`], on the line's entry bar.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct LineReach {
    at: i64,
    #[serde(flatten)]
    reach: Reach,
}

/// One of the spec's `splits`, scored apart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SplitCard {
    /// The side above, then at or below: the spec's `as`, else the kernel's words.
    pub sides: [String; 2],
    /// Per horizon in the spec's order where it is above; then each where it is not.
    pub rows: Vec<SplitRow>,
    /// A path study's mean paths of each side's own periods at its first
    /// horizon, above then not: not served, kept in the stored study for
    /// `instruments/compare`; `None` for any other measure.
    #[serde(skip)]
    pub lines: Option<[Vec<PathLine>; 2]>,
}

/// One horizon of one side, scored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SplitRow {
    /// The side: the feature above the split's figure, or not.
    pub above: bool,
    #[serde(flatten)]
    pub scored: Scored,
}

/// One measured symbol's rows of a many-symbol card.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SymbolRows {
    /// The item, `kind:key`.
    pub symbol: String,
    /// As the card's `rows`, of this symbol's events and bars alone.
    pub rows: Vec<Row>,
    /// As the card's `since_kept`, of this symbol's periods alone.
    pub since_kept: Option<SinceKept>,
    /// As the card's `splits`, of this symbol's events alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub splits: Vec<SplitCard>,
}

/// A symbol the study could not measure.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Gap {
    /// The item, `kind:key`; `null` for a playbook's read that names none.
    pub symbol: Option<String>,
    /// Why it was not measured: the read's refusal, too few bars, a trigger
    /// that does not replay, or `cancelled before it was read`; or what a
    /// benchmark without a bar left uncounted.
    pub why: String,
    /// Each provider the read tried, and why it answered no bars.
    pub tried: Vec<Tried>,
    /// What was not served.
    pub need: Need,
    /// The providers that would serve it, unlinked or linked with their data
    /// off; empty where a linked one does or none would.
    pub would: Vec<String>,
}

/// `measured` pooled and scored under `plan`, counted since `kept` where
/// the study is kept.
#[must_use]
pub fn card(
    plan: &Plan,
    measured: &[Measured],
    gaps: Vec<Gap>,
    variant: u32,
    on_focus: usize,
    kept: Option<i64>,
) -> Card {
    let mut calendar: Vec<i64> = (measured.iter())
        .flat_map(|m| m.starts.iter().copied())
        .collect();
    calendar.sort_unstable();
    calendar.dedup();
    // A group enters as one period, on its earliest entry bar.
    let mut first: HashMap<&str, i64> = HashMap::new();
    for m in measured {
        for (event, group) in m.events.iter().zip(&m.groups) {
            if let Some(group) = group {
                let at = first.entry(group).or_insert(event.at);
                *at = (*at).min(event.at);
            }
        }
    }
    let events: Vec<(Event, Option<&Path>)> = (measured.iter())
        .flat_map(|m| {
            let first = &first;
            (m.events.iter().zip(&m.groups).enumerate()).map(move |(i, (event, group))| {
                let at = group.as_deref().map_or(event.at, |group| first[group]);
                (
                    Event {
                        at,
                        ..event.clone()
                    },
                    m.paths.get(i).and_then(Option::as_ref),
                )
            })
        })
        .collect();
    // Each event's place in `measured`, in `events`' order.
    let symbols: Vec<usize> = (measured.iter().enumerate())
        .flat_map(|(k, m)| std::iter::repeat_n(k, m.events.len()))
        .collect();
    // Per split, each event's side, in `events`' order.
    let split_sides: Vec<Vec<Option<bool>>> = (0..plan.splits.len())
        .map(|k| {
            (measured.iter())
                .flat_map(|m| m.split_sides[k].iter().copied())
                .collect()
        })
        .collect();
    let mut sessions: Vec<i64> = (measured.iter())
        .flat_map(|m| m.sessions.iter().copied())
        .collect();
    sessions.sort_unstable();
    sessions.dedup();
    let today = (measured.iter())
        .filter_map(|m| m.today.as_ref())
        .max_by_key(|today| today.at);
    let horizons = &plan.horizons;
    let base: Vec<&[stat::Base]> = measured.iter().map(|m| m.base.as_slice()).collect();
    let bar = bar(plan.timeframe);
    let benchmark = plan.benchmark.as_ref().map(ToString::to_string);
    let frame = Frame {
        hit: plan.judged(),
        benchmark: benchmark.as_deref(),
        bar: &bar,
        horizons,
        calendar: &calendar,
        sessions: &sessions,
        variants: variant,
        multiplier: match measured {
            [m] => (m.symbol.parse::<taji_brokerage::Subject>().ok())
                .and_then(|item| taji_trading::instrument::of_item(&item))
                .and_then(|spec| spec.facts.multiplier)
                .map(px::to_f64),
            _ => None,
        },
    };
    let scored = || {
        let only: Vec<Event> = events.iter().map(|(event, _)| event.clone()).collect();
        let paths = match plan.measure {
            Measure::Path { span } => {
                let pathed: Vec<(Event, Path)> = (events.iter())
                    .filter_map(|(event, path)| Some((event.clone(), (*path)?.clone())))
                    .collect();
                Some(path::summarise(&pathed, &frame, span, today))
            }
            _ => None,
        };
        let scored = stat::score(&only, &symbols, &base, &frame);
        (scored.into_iter().enumerate())
            .map(|(at, mut scored)| {
                if plan.each_event {
                    each_event(&mut scored, &only, at, &frame);
                }
                let usual = match base.as_slice() {
                    [one] => Some(&one[at]),
                    _ => None,
                };
                let distribution =
                    (plan.bins).and_then(|bins| stat::distribution(&only, at, usual, &frame, bins));
                let too_narrow = (plan.bins)
                    .filter(|&(unit, _)| unit == stat::Unit::Price)
                    .filter(|_| distribution.is_none() && scored.all.n >= stat::FLOOR)
                    .map(|(_, width)| width);
                Row {
                    scored,
                    paths: paths.clone(),
                    distribution,
                    too_narrow,
                }
            })
            .collect::<Vec<_>>()
    };
    let since_kept = kept.filter(|_| !measured.is_empty()).map(|kept| {
        let all: Vec<Event> = events.iter().map(|(event, ..)| event.clone()).collect();
        stat::since_kept(&all, kept, &frame)
    });
    // Each split's two sides are tests beside the whole's: they divide the bar.
    let split_frame = Frame {
        variants: variant * 2 * u32::try_from(plan.splits.len()).unwrap_or(u32::MAX),
        ..frame.clone()
    };
    let splits = (plan.splits.iter().zip(&split_sides))
        .filter(|_| !measured.is_empty())
        .map(|(split, sides)| {
            let rows = [true, false].into_iter().flat_map(|above| {
                let (only, symbols): (Vec<Event>, Vec<usize>) =
                    (events.iter().zip(&symbols).zip(sides))
                        .filter(|(_, side)| **side == Some(above))
                        .map(|(((event, ..), &symbol), _)| (event.clone(), symbol))
                        .unzip();
                let split_frame = &split_frame;
                (stat::score(&only, &symbols, &base, split_frame)
                    .into_iter()
                    .enumerate())
                .map(move |(at, mut scored)| {
                    if plan.each_event {
                        each_event(&mut scored, &only, at, split_frame);
                    }
                    SplitRow { above, scored }
                })
            });
            // Each side's own periods: thinned on its events, not a subset of the whole's.
            let lines = |above: bool| {
                let Measure::Path { span } = plan.measure else {
                    return None;
                };
                let pathed: Vec<(Event, Path)> = (events.iter().zip(sides))
                    .filter(|(_, side)| **side == Some(above))
                    .filter_map(|((event, path), _)| Some((event.clone(), (*path)?.clone())))
                    .collect();
                Some(path::summarise(&pathed, &split_frame, span, None).lines)
            };
            SplitCard {
                sides: feature::sides(split),
                rows: rows.collect(),
                lines: lines(true)
                    .zip(lines(false))
                    .map(<[Vec<PathLine>; 2]>::from),
            }
        })
        .collect();
    let rows = if measured.is_empty() {
        Vec::new()
    } else {
        scored()
    };
    let near = match measured {
        [m] if !plan.near.is_empty() => {
            let all: Vec<Event> = events.iter().map(|(event, ..)| event.clone()).collect();
            let periods = stat::thin(stat::periods(&all, 0, &frame.hit), horizons[0], &frame);
            // With a path, only days the fan draws a line for.
            let lined: Option<Vec<i64>> = matches!(plan.measure, Measure::Path { .. }).then(|| {
                (rows.iter().filter_map(|row| row.paths.as_ref()))
                    .flat_map(|paths| paths.lines.iter().map(|line| line.at))
                    .collect()
            });
            let on = plan.near.iter().map(feature::name).collect();
            Some(near::near(
                on,
                m,
                &all,
                &periods,
                lined.as_deref(),
                feature::back(&plan.near),
            ))
        }
        _ => None,
    };
    let by_symbol = match measured {
        [] | [_] => Vec::new(),
        _ => (measured.iter())
            .map(|m| {
                let one = card(
                    plan,
                    std::slice::from_ref(m),
                    Vec::new(),
                    variant,
                    on_focus,
                    kept,
                );
                SymbolRows {
                    symbol: m.symbol.clone(),
                    rows: one.rows,
                    since_kept: one.since_kept,
                    splits: one.splits,
                }
            })
            .collect(),
    };
    let net = rows
        .iter()
        .any(|row| row.scored.edge.is_some_and(|e| e.net.is_some()));
    Card {
        symbols: measured.iter().map(|m| m.symbol.clone()).collect(),
        timeframe: plan.timeframe.to_string(),
        bar,
        from_utc: calendar.first().copied(),
        to_utc: calendar.last().copied(),
        variant,
        variants: variant,
        on_focus,
        since_kept,
        rows,
        by_symbol,
        splits,
        near,
        gaps,
        assumed: plan.assumed.clone(),
        listed: plan.listed.then(|| stat::LISTED.to_owned()),
        narrowed: feature::narrowed(&plan.only),
        not_point_in_time: None,
        stated: (events.iter())
            .any(|(event, ..)| event.stated)
            .then(|| stat::STATED.to_owned()),
        recorded_from: None,
        implied_moves: None,
        costs: stat::costs(net).to_owned(),
        survivorship: stat::SURVIVORSHIP.to_owned(),
        fixed: stat::FIXED.to_owned(),
        sources: CardSources::default(),
    }
}

impl Card {
    /// What the stored study keeps beside the card, which it does not serve.
    #[must_use]
    pub fn kept(&self) -> Kept {
        Kept {
            reach: (self.rows.iter())
                .map(|row| {
                    (row.paths.iter().flat_map(|paths| &paths.lines))
                        .map(|line| LineReach {
                            at: line.at,
                            reach: line.reach.clone(),
                        })
                        .collect()
                })
                .collect(),
            split_lines: (self.splits.iter())
                .map(|split| {
                    (split.lines.as_ref()).map(|sides| {
                        sides
                            .each_ref()
                            .map(|lines| lines.iter().map(KeptLine::from).collect())
                    })
                })
                .collect(),
            near_pool: self.near.as_ref().map(|near| near.pool.clone()),
        }
    }

    /// [`Self::kept`] put back where it was read off, each line's reach on
    /// its own `at`.
    ///
    /// # Errors
    /// A line with no reach kept on its `at`: the file was damaged.
    pub fn restore(&mut self, kept: Kept) -> Result<(), String> {
        let mut kept_reach = kept.reach.into_iter();
        for row in &mut self.rows {
            let mut reaches = kept_reach.next().unwrap_or_default();
            for line in row.paths.iter_mut().flat_map(|paths| &mut paths.lines) {
                let k = (reaches.iter().position(|kept| kept.at == line.at))
                    .ok_or_else(|| format!("no reach kept for the line at {}", line.at))?;
                line.reach = reaches.swap_remove(k).reach;
            }
        }
        for (split, lines) in self.splits.iter_mut().zip(kept.split_lines) {
            split.lines = lines
                .map(|sides| sides.map(|lines| lines.into_iter().map(PathLine::from).collect()));
        }
        if let (Some(near), Some(pool)) = (&mut self.near, kept.near_pool) {
            near.pool = pool;
        }
        Ok(())
    }

    /// The card as the kernel words it, a line each: the stated label, the
    /// count since Keep, the span and lineage, the label, each row's lead and
    /// verdict with its recent fifth against the rest and, where its finding
    /// lists its cases, each case's day and return; the gaps, what was
    /// assumed, what was not point-in-time, costs, survivorship, the fixed line.
    #[must_use]
    pub fn text(&self) -> String {
        let mut lines: Vec<String> = self.stated.clone().into_iter().collect();
        lines
            .extend((self.since_kept.iter()).map(|since| format!("{}.", capitalised(&since.lead))));
        let span = match (self.from_utc, self.to_utc) {
            (Some(from), Some(to)) => format!(", {} to {}", date(from), date(to)),
            _ => String::new(),
        };
        let symbols = if self.symbols.is_empty() {
            "No symbol measured".to_owned()
        } else {
            self.symbols.join(", ")
        };
        lines.push(format!(
            "{symbols}, {} bars{span}. Variant {} of {}; {} on these symbols on this desk in the last 90 days.",
            self.timeframe,
            self.variant,
            self.variants,
            match self.on_focus {
                1 => "1 other study".to_owned(),
                n => format!("{n} other studies"),
            }
        ));
        lines.extend(self.listed.clone());
        lines.extend(self.narrowed.iter().map(|only| format!("{only}.")));
        for Row {
            scored,
            paths,
            distribution,
            too_narrow,
            ..
        } in &self.rows
        {
            let horizon = self.horizon(scored.horizon);
            lines.push(format!(
                "{horizon}: {}: {}. Recent fifth: {}; before it: {}.",
                scored.lead,
                scored.verdict,
                said(&scored.recent),
                said(&scored.rest)
            ));
            lines.push(format!("{horizon}: {}", counted(scored)));
            if let Some(stat::Edge {
                side,
                net: Some(net),
                ..
            }) = scored.edge
            {
                lines.push(stat::net_line(&horizon, side, &net));
            }
            if let Some(paths) = paths {
                lines.extend(path::text(paths));
            }
            if let stat::Finding::Insufficient { cases } | stat::Finding::EachEvent { cases } =
                &scored.finding
            {
                lines.extend(cases.iter().map(|case| self.case(&horizon, case)));
            }
            let joined = |counts: &[usize]| {
                (counts.iter().map(ToString::to_string))
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            if let Some(d) = distribution {
                let (what, bins, from, median) = match d.unit {
                    stat::Unit::Price => (
                        "moves".to_owned(),
                        format!("{}", d.width),
                        format!("{}", d.from),
                        format!("{:.2}", d.quantiles[2]),
                    ),
                    stat::Unit::Percent => (
                        match scored.horizon {
                            Horizon::Session => "returns at the session's end".to_owned(),
                            _ => format!("returns at {horizon}"),
                        },
                        format!("{}%", d.width),
                        format!("{}%", d.from),
                        format!("{:.1}%", d.quantiles[2]),
                    ),
                };
                let base = match d.base.as_slice() {
                    [] => String::new(),
                    base => format!(
                        "; the base's on the same {}: {}",
                        scored.all.n,
                        joined(base)
                    ),
                };
                lines.push(format!(
                    "{horizon}: {what} in {bins} bins from {from}: {}{base}. Median {median}.",
                    joined(&d.counts),
                ));
            }
            if let Some(width) = too_narrow {
                lines.push(format!(
                    "{horizon}: moves would need over {} bins of {width}; widen bins.",
                    stat::MAX_BINS
                ));
            }
        }
        for split in &self.splits {
            for SplitRow { above, scored } in &split.rows {
                lines.push(format!(
                    "{}, {}: {}: {}. {}",
                    self.horizon(scored.horizon),
                    split.sides[usize::from(!above)],
                    scored.lead,
                    scored.verdict,
                    counted(scored)
                ));
            }
        }
        lines.extend(self.near.as_ref().map(near::text));
        lines.extend(self.gaps.iter().map(Gap::text));
        lines.extend(stat::assumed(&self.assumed));
        lines.extend(self.not_point_in_time.clone());
        lines.extend(self.recorded_from.clone());
        lines.extend(self.implied_moves.clone());
        lines.push(format!("{} {}", self.costs, self.survivorship));
        lines.push(self.fixed.clone());
        lines.join("\n")
    }

    /// One case's line: its entry's day (and minute, on bars under a day),
    /// its return and, where several events entered on it, their count; where
    /// its options' implied move was held, that.
    fn case(&self, horizon: &str, case: &stat::Period) -> String {
        let at = jiff::Timestamp::from_second(case.at).map_or_else(
            |_| case.at.to_string(),
            |at| match self.bar.as_str() {
                "day" | "week" => at.strftime("%Y-%m-%d").to_string(),
                _ => at.strftime("%Y-%m-%d %H:%M UTC").to_string(),
            },
        );
        let events = match case.events {
            1 => String::new(),
            n => format!(", the mean of {n} events"),
        };
        let implied = (case.implied).map_or_else(String::new, |implied| {
            format!(" Options implied ±{:.1}% at that close.", implied * 100.0)
        });
        format!(
            "{horizon}, {at}: {:+.1}%{events}.{implied}",
            case.ret * 100.0
        )
    }

    /// A row's horizon as its line opens: "1 day", "5 days", "Session".
    fn horizon(&self, horizon: Horizon) -> String {
        match horizon {
            Horizon::Bars(1) => format!("1 {}", self.bar),
            Horizon::Bars(h) => format!("{h} {}s", self.bar),
            Horizon::Session => "Session".to_owned(),
        }
    }
}

impl Gap {
    /// Its line in a text form: the symbol, why, who was tried and who would serve it.
    #[must_use]
    pub fn text(&self) -> String {
        let tried: Vec<String> = (self.tried.iter())
            .map(|t| format!("{} {}", t.provider.wire(), t.why))
            .collect();
        let mut line = match &self.symbol {
            Some(symbol) => format!("Gap: {symbol}: {}", self.why),
            None => format!("Gap: {}", self.why),
        };
        if !tried.is_empty() {
            line += &format!("; tried {}", tried.join(", "));
        }
        if !self.would.is_empty() {
            line += &format!("; {} would serve it", self.would.join(", "));
        }
        line + "."
    }
}

/// A study card's title run from no playbook: its `symbols`, what `spec`
/// measures, and over which of the card's `horizons` of `bar`s, "SPY · Path
/// over the session".
#[must_use]
pub fn title(spec: &Spec, symbols: &[String], bar: &str, horizons: &[Horizon]) -> String {
    let who = match &spec.events {
        Events::Rank(ranked) => format!("Top {}", ranked.top),
        _ => keys(symbols),
    };
    let what = match spec.measure.unwrap_or(Measure::Forward) {
        Measure::Forward => "Return",
        Measure::Window => "Reaction",
        Measure::Excursion => "Excursion",
        Measure::Path { .. } => "Path",
    };
    let mut bars: Vec<usize> = Vec::new();
    let mut session = false;
    for horizon in horizons {
        match *horizon {
            Horizon::Bars(h) if !bars.contains(&h) => bars.push(h),
            Horizon::Bars(_) => {}
            Horizon::Session => session = true,
        }
    }
    let over = match (bars.as_slice(), session) {
        (_, true) => "the session".to_owned(),
        ([], false) => return format!("{who} · {what}"),
        ([1], false) => format!("1 {bar}"),
        ([one], false) => format!("{one} {bar}s"),
        ([init @ .., last], false) => {
            let init: Vec<String> = init.iter().map(ToString::to_string).collect();
            format!("{} and {last} {bar}s", init.join(", "))
        }
    };
    format!("{who} · {what} over {over}")
}

/// The title of a study card whose spec no longer reads: its `symbols`,
/// "SPY · stored by an older Taji".
#[must_use]
pub fn unread_title(symbols: &[String]) -> String {
    format!("{} · stored by an older Taji", keys(symbols))
}

/// [`Card::implied_moves`]: for `held` of `of` reports an implied move was
/// recorded, option chains of `symbols` recorded from the New York day
/// `from`, `None` where none is.
#[must_use]
pub fn implied_moves(held: usize, of: usize, from: Option<&str>, symbols: &[String]) -> String {
    match (from, held) {
        (None, _) => format!(
            "Implied moves: no option chain of {} is recorded yet. Taji records one at each close \
             while it runs and the symbol is watchlisted or held.",
            keys(symbols)
        ),
        (Some(day), 0) => format!(
            "Implied moves: none held for these reports. Option chains are recorded from {day}."
        ),
        (Some(day), held) => format!(
            "Implied moves: held for {held} of {of} reports. Option chains are recorded from {day}."
        ),
    }
}

/// `symbols` by key, "SPY, QQQ"; past three, "SPY, QQQ, IWM +2".
fn keys(symbols: &[String]) -> String {
    let keys: Vec<&str> = (symbols.iter())
        .map(|s| s.split_once(':').map_or(s.as_str(), |(_, key)| key))
        .collect();
    match keys.as_slice() {
        [] => "No symbol".to_owned(),
        keys if keys.len() <= 3 => keys.join(", "),
        keys => format!("{} +{}", keys[..3].join(", "), keys.len() - 3),
    }
}

/// `words` with its first letter a capital.
fn capitalised(words: &str) -> String {
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// `scored` at `frame`'s horizon `at` as a study run with `each_event`
/// reads it: every period of `events` over the floor, as under it, and no
/// mean, quantiles or edge.
fn each_event(scored: &mut Scored, events: &[Event], at: usize, frame: &Frame) {
    scored.edge = None;
    if let stat::Finding::Rate { .. } = scored.finding {
        let periods = stat::periods(events, at, &frame.hit);
        scored.finding = stat::Finding::EachEvent {
            cases: stat::thin(periods, frame.horizons[at], frame),
        };
    }
}

/// "12 events across 9 days (7 separate periods)."
fn counted(scored: &Scored) -> String {
    format!(
        "{} events across {} days ({} separate periods).",
        scored.events, scored.days, scored.all.n
    )
}

/// "9 of 30, more often than usual"; under the floor, "insufficient".
fn said(tally: &Tally) -> String {
    let verdict = tally
        .test
        .map_or("insufficient", |test| test.verdict.words());
    format!("{} of {}, {verdict}", tally.hits, tally.n)
}

/// `utc`'s UTC date, `YYYY-MM-DD`.
pub fn date(utc: i64) -> String {
    jiff::Timestamp::from_second(utc).map_or_else(
        |_| utc.to_string(),
        |at| at.strftime("%Y-%m-%d").to_string(),
    )
}

/// One bar of `timeframe`, singular.
fn bar(timeframe: Timeframe) -> String {
    match timeframe.seconds() {
        60 => "minute".to_owned(),
        3_600 => "hour".to_owned(),
        86_400 => "day".to_owned(),
        604_800 => "week".to_owned(),
        _ => format!("{timeframe} bar"),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn spec(body: serde_json::Value) -> Spec {
        serde_json::from_value(body).expect("a spec")
    }

    #[test]
    fn the_card_sentence_says_one_other_study_in_the_singular() {
        let run: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/fixtures/wire/desk-study.json"))
                .unwrap();
        let mut card: Card = serde_json::from_value(run["card"].clone()).unwrap();
        for (n, said) in [
            (0, "0 other studies on these"),
            (1, "1 other study on these"),
            (2, "2 other studies on these"),
        ] {
            card.on_focus = n;
            assert!(card.text().contains(said), "{n}: {}", card.text());
        }
    }

    #[test]
    fn the_text_counts_each_rows_events_and_their_distinct_days() {
        let run: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/fixtures/wire/desk-study.json"))
                .unwrap();
        let mut card: Card = serde_json::from_value(run["card"].clone()).unwrap();
        card.rows[0].scored.events = 12;
        card.rows[0].scored.days = 9;
        card.rows[0].scored.all.n = 7;
        let text = card.text();
        assert!(
            text.contains("12 events across 9 days (7 separate periods)."),
            "{text}"
        );
    }

    #[test]
    fn the_text_counts_each_split_rows_events_and_their_distinct_days() {
        let run: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/fixtures/wire/desk-study.json"))
                .unwrap();
        let mut card: Card = serde_json::from_value(run["card"].clone()).unwrap();
        let split = &mut card.splits[0];
        let row = &mut split.rows[0];
        (row.scored.events, row.scored.days, row.scored.all.n) = (12, 9, 7);
        let side = format!(", {}: ", split.sides[usize::from(!row.above)]);
        let text = card.text();
        let line = (text.lines()).find(|line| line.contains(&side)).unwrap();
        assert!(
            line.ends_with(" 12 events across 9 days (7 separate periods)."),
            "{line}"
        );
    }

    #[test]
    fn the_costs_sentence_and_net_lines_follow_the_rows() {
        let run: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/fixtures/wire/desk-study.json"))
                .unwrap();
        let mut card: Card = serde_json::from_value(run["card"].clone()).unwrap();
        assert!(
            !card.text().contains("net of the spread"),
            "{}",
            card.text()
        );
        let net = stat::Net {
            n: 4,
            wins: 3,
            points: Some(1.0),
            usd: None,
            ret: 0.004,
            spread: 0.0002,
        };
        let edge = stat::Edge {
            side: stat::Side::Long,
            wins: 4,
            points: 2.0,
            usd: None,
            ret: 0.006,
            net: Some(net),
        };
        card.rows[0].scored.edge = Some(edge);
        let text = card.text();
        assert!(
            text.contains("net of the spread quoted at entry: 3 of 4 periods ahead"),
            "{text}"
        );
    }

    #[test]
    fn a_card_built_over_costed_events_says_net_and_over_none_says_before_costs() {
        let sided = |cost: Option<super::super::QuotedSpread>| {
            let spec = spec(
                json!({"events": {"list": [{"symbol": "equity:SPY", "at_utc": 0}]}, "hit": "up"}),
            );
            let plan = super::super::run::plan(&spec, 100 * 86_400).expect("plans");
            let outcome = crate::study::Outcome {
                ret: 0.01,
                favour: 0.0,
                against: 0.0,
                threshold: 0.0,
                touched: false,
                reach: [0.0; 2],
                level: 0.0,
                points: 1.0,
            };
            let events = (0..3)
                .map(|i| super::super::Event {
                    at: i * 86_400,
                    outcomes: vec![Some(outcome); plan.horizons.len()],
                    stated: false,
                    observed: None,
                    cost,
                    implied: None,
                })
                .collect();
            let measured = Measured {
                symbol: "equity:SPY".into(),
                starts: (0..30).map(|i| i * 86_400).collect(),
                ends: Vec::new(),
                events,
                groups: vec![None; 3],
                base: vec![stat::Base::default(); plan.horizons.len()],
                sessions: Vec::new(),
                paths: vec![None; 3],
                today: None,
                unbenched: Default::default(),
                split_sides: Vec::new(),
                features: Vec::new(),
                latest: Vec::new(),
                line: Vec::new(),
                providers: Vec::new(),
                reports: 0,
            };
            card(&plan, &[measured], Vec::new(), 1, 0, None)
        };
        let some = Some(super::super::QuotedSpread {
            points: Some(0.1),
            ret: 0.001,
        });
        assert_eq!(sided(some).costs, stat::costs(true));
        assert_eq!(sided(None).costs, stat::costs(false));
    }

    #[test]
    fn the_text_says_where_recorded_history_starts() {
        let run: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/fixtures/wire/desk-study.json"))
                .unwrap();
        let mut card: Card = serde_json::from_value(run["card"].clone()).unwrap();
        assert!(!card.text().contains("Recorded history"), "{}", card.text());
        card.recorded_from = Some("Recorded history starts on 2026-11-13.".into());
        let text = card.text();
        assert!(
            text.contains("\nRecorded history starts on 2026-11-13.\n"),
            "{text}"
        );
    }

    /// A case whose implied move was held quotes it after its return; one
    /// without reads as before; the coverage line follows `recorded_from`.
    #[test]
    fn a_case_quotes_its_implied_move_and_the_card_its_coverage() {
        let run: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/fixtures/wire/desk-study.json"))
                .unwrap();
        let mut card: Card = serde_json::from_value(run["card"].clone()).unwrap();
        let case = |at, ret, implied| stat::Period {
            at,
            events: 1,
            ret,
            points: 1.0,
            hit: ret > 0.0,
            cost: None,
            implied,
        };
        card.bar = "day".into();
        card.rows.truncate(1);
        card.rows[0].scored.horizon = Horizon::Bars(1);
        card.rows[0].scored.finding = stat::Finding::EachEvent {
            cases: vec![
                case(1_793_232_000, 0.032, Some(0.041)),
                case(1_793_836_800, -0.01, None),
            ],
        };
        card.recorded_from = None;
        card.implied_moves = Some(implied_moves(
            1,
            8,
            Some("2026-10-28"),
            &["equity:AAPL".into()],
        ));
        let text = card.text();
        assert!(
            text.contains(
                "\n1 day, 2026-10-29: +3.2%. Options implied ±4.1% at that close.\n1 day, 2026-11-05: -1.0%.\n"
            ),
            "{text}"
        );
        assert!(
            text.contains("\nImplied moves: held for 1 of 8 reports. Option chains are recorded from 2026-10-28.\n"),
            "{text}"
        );
    }

    /// Some reports held, none of them, or no chain recorded at all.
    #[test]
    fn the_implied_moves_line_says_for_how_many_reports_and_since_when() {
        let aapl = ["equity:AAPL".to_owned()];
        assert_eq!(
            implied_moves(1, 8, Some("2026-10-28"), &aapl),
            "Implied moves: held for 1 of 8 reports. Option chains are recorded from 2026-10-28."
        );
        assert_eq!(
            implied_moves(0, 8, Some("2026-11-13"), &aapl),
            "Implied moves: none held for these reports. Option chains are recorded from 2026-11-13."
        );
        assert_eq!(
            implied_moves(0, 8, None, &aapl),
            "Implied moves: no option chain of AAPL is recorded yet. Taji records one at each close \
             while it runs and the symbol is watchlisted or held."
        );
    }

    #[test]
    fn a_title_names_the_symbols_the_measure_and_the_horizons_never_the_lead() {
        let listed = |symbols: &[&str]| -> Vec<serde_json::Value> {
            (symbols.iter())
                .map(|s| json!({"symbol": s, "at_utc": 0}))
                .collect()
        };
        let symbols =
            |symbols: &[&str]| -> Vec<String> { symbols.iter().map(ToString::to_string).collect() };
        let one = ["equity:SPY"];
        let forward = spec(json!({"events": {"list": listed(&one)}}));
        let days = [Horizon::Bars(1), Horizon::Bars(5), Horizon::Bars(20)];
        assert_eq!(
            title(&forward, &symbols(&one), "day", &days),
            "SPY · Return over 1, 5 and 20 days"
        );
        let five = [
            "equity:AAPL",
            "equity:MSFT",
            "equity:NVDA",
            "equity:AMD",
            "equity:INTC",
        ];
        let path = spec(json!({
            "events": {"list": listed(&five)},
            "measure": {"path": {"span": [0, 388]}},
            "horizons": "session",
        }));
        assert_eq!(
            title(&path, &symbols(&five), "minute", &[Horizon::Session]),
            "AAPL, MSFT, NVDA +2 · Path over the session"
        );
        // A split scores each horizon twice; the title names it once.
        let split = [Horizon::Bars(1), Horizon::Bars(1)];
        let window = spec(json!({"events": {"list": listed(&one)}, "measure": "window"}));
        assert_eq!(
            title(&window, &symbols(&one), "day", &split),
            "SPY · Reaction over 1 day"
        );
    }
}
