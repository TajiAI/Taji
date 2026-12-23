//! What each of an agent's requests changed on the desks, so that one press
//! takes it back. Values are compared and nothing is replayed: the kernel takes
//! a [`Snapshot`] of a desk before a write and one after, [`Requests::file`]
//! keeps the difference as parts, each with its value before the request's
//! first touch and after its last, and a part goes back only while it still
//! holds the latter. A view's props go back by the parts the request changed
//! ([`crate::stock_panes::made`]), and what a hand sets in one, a slider or a
//! sort, keeps none from it. The last [`KEPT`] requests are held, in memory
//! alone.
//!
//! Pure: the desks are read by reference, and [`Requests::plan`] answers what
//! Undo or Redo does as data the kernel applies.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde_json::Value;
use taji_brokerage::Subject;
use taji_chart_objects::{
    Anchor, Annotation, AnnotationAnchors, AnnotationPatch, AnnotationPrimitive, AnnotationScope,
    AnnotationStore, ChartCommand, ChartObjectSource, ClearableLabel, ObjectId, ObjectOwner,
};
use taji_pane_layout::persist::capture_panes;
use taji_pane_layout::{
    Desk, IndicatorRecord, Lease, PaneKindRecord, PaneLayout, PaneRecord, PaneView,
    State as AlertState, Tree, Watch, annotation_shows_on_pane, price_words,
};
use taji_types::{DeskId, Timeframe};
use uuid::Uuid;

/// The most requests kept.
pub const KEPT: usize = 20;

/// One thing on a desk a request can change and Undo put back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Drawing {
        symbol: Subject,
        id: ObjectId,
    },
    /// On a pane the request did not add.
    Indicator {
        pane: u32,
        id: ObjectId,
    },
    /// Of a pane or an answer the request did not add.
    Props {
        pane: u32,
    },
    /// The symbol and interval of a chart the request did not add.
    Chart {
        pane: u32,
    },
    /// A pane the request added, whole.
    Pane {
        pane: u32,
    },
}

impl Key {
    /// The pane it is, or is on; `None` for a drawing, which is the desk's.
    fn pane(&self) -> Option<u32> {
        match self {
            Self::Drawing { .. } => None,
            Self::Indicator { pane, .. }
            | Self::Props { pane }
            | Self::Chart { pane }
            | Self::Pane { pane } => Some(*pane),
        }
    }
}

/// What a [`Key`] held at one moment.
#[derive(Clone, Debug, PartialEq)]
enum Held {
    Drawing(Box<Annotation>),
    Indicator(IndicatorRecord),
    Props(PaneKindRecord, Value),
    Chart(Chart),
    Pane(Box<Pane>),
}

/// What a chart is on, and the picks of its view a turn to another symbol or
/// interval clears ([`PaneView::switched`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    pub symbol: Subject,
    pub timeframe: Timeframe,
    pub box_size: Option<f64>,
    pub legs: bool,
}

impl Chart {
    /// Whether it is on `other`'s symbol and interval.
    fn on(&self, other: &Self) -> bool {
        self.symbol == other.symbol && self.timeframe == other.timeframe
    }

    /// Whether it is back on `was`: with its picks, or with them cleared, as a
    /// hand's own turn leaves them.
    fn back_on(&self, was: &Self) -> bool {
        self.on(was)
            && (self.box_size.is_none() || self.box_size == was.box_size)
            && (!self.legs || was.legs)
    }
}

/// A pane as a request left it, enough to build it again.
#[derive(Clone, Debug, PartialEq)]
pub struct Pane {
    /// `visible_range` is always `None`: a frozen chart's moves as it loads.
    pub record: PaneRecord,
    /// `bars` is always 0: the window sets it by itself.
    pub view: PaneView,
    pub seat: Seat,
}

/// Where a pane is.
#[derive(Clone, Debug, PartialEq)]
pub enum Seat {
    Docked,
    Popup,
    /// An answer, without its focus times.
    Answer {
        chat: Option<String>,
        at_utc: i64,
        lease: Option<Lease>,
        redrawn: u32,
    },
}

/// Pane `id`'s view, its default where `views` holds none.
fn view(views: &BTreeMap<u32, PaneView>, id: u32) -> PaneView {
    PaneView {
        bars: 0,
        ..views.get(&id).cloned().unwrap_or_default()
    }
}

/// `record`'s pane, by id; `popup` and `views` are its layout's.
fn seated(record: PaneRecord, popup: Option<u32>, views: &BTreeMap<u32, PaneView>) -> (u32, Pane) {
    let id = record.pane_id;
    let pane = Pane {
        record: PaneRecord {
            visible_range: None,
            ..record
        },
        view: view(views, id),
        seat: match popup == Some(id) {
            true => Seat::Popup,
            false => Seat::Docked,
        },
    };
    (id, pane)
}

/// `desk`'s panes, its popup's and its answers', by id.
fn panes(desk: &Desk) -> BTreeMap<u32, Pane> {
    let popup = desk.layout.as_grid().and_then(PaneLayout::popup);
    let placed = capture_panes(desk).into_iter();
    let placed = placed.map(|record| seated(record, popup, &desk.pane_views));
    let answers = desk.answers.iter().map(|answer| {
        let pane = Pane {
            record: PaneRecord {
                props: answer.props.clone(),
                ..PaneRecord::of_kind(answer.pane_id, answer.kind.clone())
            },
            view: view(&desk.pane_views, answer.pane_id),
            seat: Seat::Answer {
                chat: answer.chat.clone(),
                at_utc: answer.at_utc,
                lease: answer.lease.clone(),
                redrawn: answer.redrawn,
            },
        };
        (answer.pane_id, pane)
    });
    placed.chain(answers).collect()
}

/// Whether a layout of `desk`, shown or not, holds `pane`.
pub(crate) fn docked(desk: &Desk, pane: u32) -> bool {
    let shown = desk.layout.as_grid();
    shown.is_some_and(|grid| grid.pane(pane).is_some()) || shelved(desk).contains(&pane)
}

/// The panes in `desk`'s layouts not shown.
fn shelved(desk: &Desk) -> BTreeSet<u32> {
    (desk.layouts.iter())
        .filter_map(|slot| slot.shelved.as_ref())
        .flat_map(|shelf| shelf.pane_ids())
        .collect()
}

/// [`shelved`]'s panes, whole.
fn away(desk: &Desk) -> impl Iterator<Item = (u32, Pane)> {
    let shelves = desk.layouts.iter().filter_map(|slot| slot.shelved.as_ref());
    shelves.flat_map(|shelf| {
        let records = shelf.panes.iter().cloned();
        records.map(move |record| seated(record, shelf.popup, &shelf.pane_views))
    })
}

/// Each alert of `desk` that can still fire and reads a drawing: the drawing's
/// id and its own.
fn alerts(desk: &Desk) -> impl Iterator<Item = (Uuid, Uuid)> {
    let live = |watch: &&Watch| matches!(watch.state, AlertState::Active | AlertState::Paused);
    (desk.watches.iter().filter(live))
        .filter_map(|watch| Some((crate::watches::drawing_of(watch)?.0, watch.id)))
}

/// The split tree `desk` shows.
#[must_use]
pub fn tree(desk: &Desk) -> Option<&Tree> {
    desk.layout.as_grid().and_then(PaneLayout::tree)
}

fn chart(pane: &Pane) -> Option<Held> {
    Some(Held::Chart(Chart {
        symbol: pane.record.symbol.clone()?,
        timeframe: pane.record.timeframe?,
        box_size: pane.view.box_size,
        legs: pane.view.legs,
    }))
}

fn props(record: &PaneRecord) -> Held {
    Held::Props(record.kind.clone(), record.props.clone())
}

fn indicator(record: &PaneRecord, id: ObjectId) -> Option<Held> {
    let found = record.indicators.iter().find(|one| one.id == id)?;
    Some(Held::Indicator(found.clone()))
}

/// Whether two drawings are the same but for who drew them.
fn same_drawing(a: &Annotation, b: &Annotation) -> bool {
    let Annotation {
        id,
        primitive,
        label,
        style,
        scope,
        visible,
        locked,
        z_index,
        group,
        source: _,
    } = a;
    *id == b.id
        && *primitive == b.primitive
        && *label == b.label
        && *style == b.style
        && *scope == b.scope
        && *visible == b.visible
        && *locked == b.locked
        && *z_index == b.z_index
        && *group == b.group
}

/// Whether pane `now` is as it was `left`, but for what a hand sets in a view.
fn same_pane(now: &Pane, left: &Pane) -> bool {
    let (mut now, was) = (now.clone(), &left.record.props);
    if crate::stock_panes::as_left(&now.record.kind, &now.record.props, was) {
        now.record.props.clone_from(was);
    }
    now == *left
}

fn same(a: Option<&Held>, b: Option<&Held>) -> bool {
    match (a, b) {
        (Some(Held::Drawing(a)), Some(Held::Drawing(b))) => same_drawing(a, b),
        (Some(Held::Pane(a)), Some(Held::Pane(b))) => same_pane(a, b),
        _ => a == b,
    }
}

/// One desk's parts at one moment: what a write is compared across.
#[derive(Clone, Debug)]
pub struct Snapshot {
    desk: DeskId,
    /// The layout shown.
    layout: Option<u32>,
    shelved: BTreeSet<u32>,
    drawings: BTreeMap<(Subject, ObjectId), Annotation>,
    /// As [`alerts`] has them.
    alerts: Vec<(Uuid, Uuid)>,
    /// The shelved ones too: a linked chart's turn moves its group there.
    panes: BTreeMap<u32, Pane>,
}

impl Snapshot {
    #[must_use]
    pub fn of(desk: &Desk) -> Self {
        let mut drawings = BTreeMap::new();
        for (symbol, set) in &desk.annotations {
            for one in AnnotationStore::new(set).annotations() {
                drawings.insert((symbol.clone(), one.id), one.clone());
            }
        }
        Self {
            desk: desk.id,
            layout: desk.active_layout(),
            shelved: shelved(desk),
            drawings,
            alerts: alerts(desk).collect(),
            panes: panes(desk).into_iter().chain(away(desk)).collect(),
        }
    }
}

/// A desk as it stands, its panes captured only once a part asks for one.
struct Now<'a> {
    desk: &'a Desk,
    panes: OnceCell<BTreeMap<u32, Pane>>,
}

impl<'a> Now<'a> {
    fn of(desks: &'a [Desk]) -> Vec<Self> {
        (desks.iter())
            .map(|desk| Self {
                desk,
                panes: OnceCell::new(),
            })
            .collect()
    }

    fn pane(&self, id: u32) -> Option<&Pane> {
        self.panes.get_or_init(|| panes(self.desk)).get(&id)
    }

    fn held(&self, key: &Key) -> Option<Held> {
        match key {
            Key::Drawing { symbol, id } => {
                let store = AnnotationStore::new(self.desk.annotations.get(symbol)?);
                let found = store.get(*id)?.clone();
                Some(Held::Drawing(Box::new(found)))
            }
            Key::Indicator { pane, id } => indicator(&self.pane(*pane)?.record, *id),
            Key::Props { pane } => Some(props(&self.pane(*pane)?.record)),
            Key::Chart { pane } => chart(self.pane(*pane)?),
            Key::Pane { pane } => Some(Held::Pane(Box::new(self.pane(*pane)?.clone()))),
        }
    }

    /// Whether `id` is a pane of the layout shown, or an answer.
    fn shows(&self, id: u32) -> bool {
        (self.desk.layout.as_grid()).is_some_and(|grid| grid.pane(id).is_some())
            || self.desk.answers.iter().any(|answer| answer.pane_id == id)
    }

    /// Whether chart `pane` shows a drawing of the trader's that is not in
    /// `seen`.
    fn drawn_on(&self, pane: &Pane, seen: &BTreeSet<Uuid>) -> bool {
        (pane.record.symbol.as_ref())
            .and_then(|symbol| self.desk.annotations.get(symbol))
            .is_some_and(|set| {
                (AnnotationStore::new(set).annotations().iter()).any(|one| {
                    one.source.owner == ObjectOwner::User
                        && !seen.contains(&one.id.0)
                        && annotation_shows_on_pane(one, pane.record.pane_id)
                })
            })
    }

    /// The chart a drawing on `symbol` shows on, the desk's own first.
    fn charting(&self, symbol: &Subject, scope: AnnotationScope) -> Option<u32> {
        let grid = self.desk.layout.as_grid()?;
        grid.panes_iter()
            .map(|(id, _)| id)
            .filter(|id| {
                (grid.chart_pane(*id)).is_some_and(|chart| chart.binding().symbol == *symbol)
            })
            .filter(|id| !matches!(scope, AnnotationScope::Pane { pane_id } if pane_id != *id))
            .min_by_key(|id| (Some(*id) != self.desk.primary_chart_pane_id, *id))
    }
}

/// The titles only the kernel knows, `None` where it knows none.
pub struct Titles<'a> {
    /// An indicator's or a layer's, by its definition.
    pub indicator: &'a dyn Fn(&str) -> Option<String>,
    /// A pane's, by its kind and props.
    pub pane: &'a dyn Fn(&PaneKindRecord, &Value) -> Option<String>,
}

/// A drawing's price, for a level; `None` for any other shape.
fn level(drawing: &Annotation) -> Option<f64> {
    match &drawing.primitive {
        AnnotationPrimitive::Horizontal(line) => match line.anchor {
            Anchor::PriceOnly { price } => Some(price),
            _ => None,
        },
        _ => None,
    }
}

fn capital(words: &str) -> String {
    let mut chars = words.chars();
    (chars.next()).map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// `5m`, or `QQQ, 5m` where the symbol is not `from`.
fn chart_words(from: Option<&Subject>, symbol: &Subject, interval: Timeframe) -> String {
    match from == Some(symbol) {
        true => interval.to_string(),
        false => format!("{}, {interval}", symbol.key()),
    }
}

/// A pane named mid-sentence: `the chart of QQQ, 5m`, `the option chain`,
/// `“Earnings: NVDA” view`.
fn pane_words(kind: &PaneKindRecord, props: &Value, titles: &Titles<'_>) -> String {
    if let Some(core) = crate::catalog::core_pane(kind) {
        return format!("the {}", core.title.to_lowercase());
    }
    let title = (titles.pane)(kind, props).unwrap_or_else(|| {
        let word = crate::stock_panes::word(kind);
        word.split_once('.')
            .map_or(word.clone(), |(_, bare)| bare.to_string())
    });
    format!("“{title}” view")
}

fn record_words(record: &PaneRecord, titles: &Titles<'_>) -> String {
    match (&record.symbol, record.timeframe) {
        (Some(symbol), Some(interval)) => {
            format!("the chart of {}", chart_words(None, symbol, interval))
        }
        _ => pane_words(&record.kind, &record.props, titles),
    }
}

/// A thing on its own: `Level at 151.00`, `Option chain`.
fn alone(words: &str) -> String {
    capital(words.strip_prefix("the ").unwrap_or(words))
}

/// What the request did to a part, and the part named alone, which reads
/// before "stays": `Drew a level at 151.00`, `Level at 151.00`. `None` for a
/// part held neither before nor after.
fn words(
    before: Option<&Held>,
    after: Option<&Held>,
    titles: &Titles<'_>,
) -> Option<(String, String)> {
    let (added, removed) = (before.is_none(), after.is_none());
    Some(match after.or(before)? {
        Held::Drawing(drawing) => {
            let moved = matches!(
                (before, after),
                (Some(Held::Drawing(was)), Some(_)) if was.primitive != drawing.primitive
            );
            let verb = match (added, removed) {
                (true, _) => "Drew",
                (_, true) => "Deleted",
                _ if moved => "Moved",
                _ => "Edited",
            };
            if let Some(price) = level(drawing).map(price_words) {
                let to = if moved { "to" } else { "at" };
                (
                    format!("{verb} a level {to} {price}"),
                    format!("Level at {price}"),
                )
            } else {
                let name = drawing.kind().replace('_', " ");
                let article = match name.starts_with(['a', 'e', 'i', 'o', 'u']) {
                    true => "an",
                    false => "a",
                };
                (format!("{verb} {article} {name}"), capital(&name))
            }
        }
        Held::Indicator(one) => {
            let definition = &one.snapshot.definition;
            let name = (titles.indicator)(definition).unwrap_or_else(|| {
                let bare = definition.split_once('@').map(|(name, _)| name);
                bare.unwrap_or(definition).to_string()
            });
            let did = match (added, removed) {
                (true, _) => format!("Added {name} to the chart"),
                (_, true) => format!("Removed {name} from the chart"),
                _ => format!("Edited {name}"),
            };
            (did, name)
        }
        Held::Props(kind, props) => {
            let name = pane_words(kind, props, titles);
            (format!("Edited {name}"), alone(&name))
        }
        Held::Chart(chart) => {
            let from = match before {
                Some(Held::Chart(from)) if !chart.on(from) => Some(&from.symbol),
                _ => None,
            };
            let to = chart_words(from, &chart.symbol, chart.timeframe);
            let did = format!("Chart to {to}");
            (did.clone(), did)
        }
        Held::Pane(pane) => {
            let name = record_words(&pane.record, titles);
            (format!("Added {name}"), alone(&name))
        }
    })
}

/// A level's price or a chart's symbol and interval now, where it is not what
/// the request left.
fn now_words(after: Option<&Held>, now: Option<&Held>) -> Option<String> {
    match (after?, now?) {
        (Held::Drawing(after), Held::Drawing(now)) => level(now)
            .filter(|price| Some(*price) != level(after))
            .map(price_words),
        (Held::Chart(after), Held::Chart(now)) => {
            (!now.on(after)).then(|| chart_words(Some(&after.symbol), &now.symbol, now.timeframe))
        }
        _ => None,
    }
}

/// The split tree on either side of an Undo's step, which tells its Redo where
/// the pane was.
#[derive(Clone, Debug)]
pub struct Place {
    was: Option<Tree>,
    left: Option<Tree>,
}

impl Place {
    /// The tree that holds the pane where it was, while `desk`'s layout is
    /// still as Undo left it, whichever pane has focus.
    #[must_use]
    pub fn fits(&self, desk: &Desk) -> Option<&Tree> {
        let root = |tree: Option<&Tree>| tree.map(|tree| tree.root.clone());
        (root(tree(desk)) == root(self.left.as_ref()))
            .then_some(self.was.as_ref())
            .flatten()
    }
}

struct Part {
    desk: DeskId,
    key: Key,
    /// Before the request's first touch.
    before: Option<Held>,
    /// After its last.
    after: Option<Held>,
    /// Another hand came between two touches: it stays for good.
    mixed: bool,
    /// Set while an Undo of this request is what put `before` back.
    taken: Option<Place>,
    /// When the request first touched it: an added pane's, the desk's drawings;
    /// a drawing's, the alerts that read it.
    seen: BTreeSet<Uuid>,
    did: String,
    alone: String,
}

/// Where a part stands now.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stand {
    Ours,
    Back { redo: bool },
    Stays(Why),
}

impl Part {
    /// Props `held` with the request's change to them taken back, or with
    /// `redo` made again; `None` where that cannot be, or `held` is no props.
    fn turned(&self, held: Option<&Held>, redo: bool) -> Option<Held> {
        let (from, to) = match redo {
            true => (&self.before, &self.after),
            false => (&self.after, &self.before),
        };
        match (held, from, to) {
            (
                Some(Held::Props(kind, now)),
                Some(Held::Props(was, from)),
                Some(Held::Props(_, to)),
            ) if kind == was => {
                let made = crate::stock_panes::made(kind, now, from, to)?;
                Some(Held::Props(kind.clone(), made))
            }
            _ => None,
        }
    }

    /// Whether `held` is what the request left.
    fn ours(&self, held: Option<&Held>) -> bool {
        match held {
            Some(Held::Props(..)) => (self.turned(held, false)).is_some_and(|to| held != Some(&to)),
            _ => same(held, self.after.as_ref()),
        }
    }

    /// Whether `held` is what the part held before the request.
    fn back(&self, held: Option<&Held>) -> bool {
        match (held, &self.before) {
            (Some(Held::Chart(held)), Some(Held::Chart(before))) => held.back_on(before),
            (Some(Held::Props(..)), _) => {
                (self.turned(held, true)).is_some_and(|to| held != Some(&to))
            }
            (_, before) => same(held, before.as_ref()),
        }
    }

    /// Whether an alert set since the request reads the drawing at a price its
    /// other value has not.
    fn alerted(&self, now: &Now<'_>) -> bool {
        let Key::Drawing { id, .. } = &self.key else {
            return false;
        };
        let elsewhere = match (&self.before, &self.after) {
            (Some(Held::Drawing(before)), Some(Held::Drawing(after))) => {
                before.primitive != after.primitive
            }
            _ => true,
        };
        elsewhere
            && alerts(now.desk).any(|(read, alert)| read == id.0 && !self.seen.contains(&alert))
    }

    /// `now` is `None` once the desk is deleted.
    fn stand(&self, now: Option<&Now<'_>>) -> Stand {
        if self.mixed {
            return Stand::Stays(Why::Changed);
        }
        let on = self.key.pane();
        if let (Some(now), Some(pane)) = (now, on)
            && shelved(now.desk).contains(&pane)
        {
            return Stand::Stays(Why::Layout);
        }
        // An indicator, props or a chart whose pane is closed has nowhere to go back to.
        let homeless = match (now, &self.key, on) {
            (None, ..) => true,
            (Some(_), Key::Pane { .. }, _) | (Some(_), _, None) => false,
            (Some(now), _, Some(pane)) => !now.shows(pane),
        };
        let held = now.and_then(|now| now.held(&self.key));
        // First: a chart the request turned away and back is `back` as well.
        let ours = self.ours(held.as_ref());
        let alerted = now.is_some_and(|now| self.alerted(now));
        if !ours && self.back(held.as_ref()) {
            return Stand::Back {
                redo: self.taken.is_some()
                    && !homeless
                    && !alerted
                    && (matches!(self.key, Key::Props { .. })
                        || same(held.as_ref(), self.before.as_ref())),
            };
        }
        if homeless || !ours {
            return Stand::Stays(Why::Changed);
        }
        if alerted {
            return Stand::Stays(Why::Alert);
        }
        match (now, &self.before, &held) {
            (Some(now), None, Some(Held::Pane(pane))) if now.drawn_on(pane, &self.seen) => {
                Stand::Stays(Why::Drawn)
            }
            _ => Stand::Ours,
        }
    }

    fn row(&self, stand: Stand, now: Option<&Now<'_>>) -> RequestPart {
        let (state, why) = match stand {
            Stand::Ours => (PartState::Ours, None),
            Stand::Back { .. } => (PartState::Back, None),
            Stand::Stays(why) => (PartState::Stays, Some(why)),
        };
        let stays = state == PartState::Stays;
        let held = (now.filter(|_| stays)).and_then(|now| now.held(&self.key));
        RequestPart {
            text: if stays { &self.alone } else { &self.did }.clone(),
            state,
            why,
            now: now_words(self.after.as_ref(), held.as_ref()),
            desk: self.desk,
            pane: now.and_then(|now| match (&self.key, self.key.pane()) {
                (_, Some(pane)) => Some(pane).filter(|pane| now.shows(*pane)),
                (Key::Drawing { symbol, .. }, _) => {
                    let Some(Held::Drawing(one)) = self.after.as_ref().or(self.before.as_ref())
                    else {
                        return None;
                    };
                    now.charting(symbol, one.scope)
                }
                _ => None,
            }),
        }
    }

    /// The act that takes the part from what it holds, `held`, to its other value.
    fn act(&self, held: Option<&Held>, redo: bool) -> Act {
        let (from, to) = match redo {
            true => (&self.before, &self.after),
            false => (&self.after, &self.before),
        };
        let turned = self.turned(held, redo);
        match (&self.key, turned.as_ref().or(to.as_ref())) {
            (Key::Drawing { symbol, id }, _) => Act::Drawing {
                symbol: symbol.clone(),
                commands: redraw(*id, from.as_ref(), to.as_ref()),
            },
            (Key::Indicator { pane, id }, _) => Act::Indicator {
                pane: *pane,
                commands: vec![rebind(self.desk, *id, from.is_some(), to.as_ref())],
            },
            (Key::Props { pane }, Some(Held::Props(_, props))) => Act::Props {
                pane: *pane,
                props: props.clone(),
            },
            (Key::Chart { pane }, Some(Held::Chart(to))) => Act::Chart {
                pane: *pane,
                to: to.clone(),
            },
            (Key::Pane { .. }, Some(Held::Pane(pane))) => Act::Open {
                pane: pane.clone(),
                place: self.taken.clone(),
            },
            (Key::Pane { pane }, _) => Act::Close { pane: *pane },
            _ => unreachable!("a part of a pane that was there holds a value on both sides"),
        }
    }
}

/// The recorded edits that make drawing `id` go from `from` to `to`. Anchors
/// go through `SetAnchors`, which a locked drawing refuses: no agent locks one,
/// and one the trader locked since is no longer the request's.
fn redraw(id: ObjectId, from: Option<&Held>, to: Option<&Held>) -> Vec<ChartCommand> {
    let (from, to) = match (from, to) {
        (Some(Held::Drawing(from)), Some(Held::Drawing(to))) => (from, to),
        (_, Some(Held::Drawing(to))) => {
            return vec![ChartCommand::AddAnnotation {
                annotation: (**to).clone(),
            }];
        }
        _ => return vec![ChartCommand::Delete { id }],
    };
    let named = |name: &Option<String>| match name {
        Some(name) => ClearableLabel::Set(name.clone()),
        None => ClearableLabel::Clear,
    };
    let patch = AnnotationPatch {
        style: (from.style != to.style).then(|| to.style.clone()),
        label: (from.label != to.label).then(|| named(&to.label)),
        visible: (from.visible != to.visible).then_some(to.visible),
        locked: (from.locked != to.locked).then_some(to.locked),
        z_index: (from.z_index != to.z_index).then_some(to.z_index),
        group: (from.group != to.group).then(|| named(&to.group)),
    };
    let anchors = (from.primitive != to.primitive).then(|| ChartCommand::SetAnchors {
        id,
        anchors: AnnotationAnchors::of(&to.primitive),
    });
    let patch = (patch != AnnotationPatch::default())
        .then_some(ChartCommand::UpdateAnnotation { id, patch });
    anchors.into_iter().chain(patch).collect()
}

/// The recorded edit that leaves indicator `id` as `to`, one put back stamped
/// the user's, as a restored one is.
fn rebind(desk: DeskId, id: ObjectId, bound: bool, to: Option<&Held>) -> ChartCommand {
    let Some(Held::Indicator(to)) = to else {
        return ChartCommand::RemoveIndicator { id };
    };
    let params = to.snapshot.params.clone();
    if bound {
        return ChartCommand::UpdateIndicator {
            id,
            new_params: Some(params),
        };
    }
    ChartCommand::AddIndicator {
        id,
        definition: to.snapshot.definition.clone(),
        params,
        source: ChartObjectSource {
            owner: ObjectOwner::User,
            desk_id: desk,
            model: None,
            turn_id: None,
        },
    }
}

/// One step of an Undo or a Redo: a part put to its other value.
#[derive(Clone, Debug)]
pub struct Step {
    pub desk: DeskId,
    pub key: Key,
    pub act: Act,
    /// What the part holds as the step finds it.
    held: Option<Held>,
}

#[derive(Clone, Debug)]
pub enum Act {
    /// Each recorded on `symbol`'s drawings, in order.
    Drawing {
        symbol: Subject,
        commands: Vec<ChartCommand>,
    },
    /// Each recorded on chart `pane`'s own objects.
    Indicator {
        pane: u32,
        commands: Vec<ChartCommand>,
    },
    /// A pane's or an answer's props, replaced whole.
    Props { pane: u32, props: Value },
    /// The chart turned alone, none linked or synced with it.
    Chart { pane: u32, to: Chart },
    /// The pane closed, or the answer ended.
    Close { pane: u32 },
    /// The pane built again under its id: at [`Place::fits`]'s tree, asked at
    /// this step, else at the default place.
    Open {
        pane: Box<Pane>,
        place: Option<Place>,
    },
}

/// What one request changed and what of it stands.
#[derive(Clone, Debug, PartialEq, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "AgentRequest")]
pub struct Request {
    /// The request's id, a UUID, as its `prompt` frame carries it.
    #[schemars(with = "String")]
    pub id: Uuid,
    /// The chat that asked.
    pub session: String,
    /// How many of `changed` an Undo takes back now.
    pub undo: usize,
    /// How many of `changed` a Redo puts back now.
    pub redo: usize,
    /// The changes Undo can take back, in the order first made.
    pub changed: Vec<RequestPart>,
    /// The changes it cannot, in the order made.
    pub stays: Vec<RequestStay>,
}

/// One change of a request that Undo can take back.
#[derive(Clone, Debug, PartialEq, serde::Serialize, schemars::JsonSchema)]
pub struct RequestPart {
    /// The change in words, `Drew a level at 142.30`; the thing alone while it
    /// stays, `Level at 142.30`.
    pub text: String,
    pub state: PartState,
    /// Why it stays; `null` unless `state` is `stays`.
    pub why: Option<Why>,
    /// A level's price, or a chart's symbol and interval, now; `null` unless
    /// it stays and that is what changed.
    pub now: Option<String>,
    /// The desk it is on.
    #[schemars(with = "String")]
    pub desk: DeskId,
    /// The pane it is on, or shows on; `null` while none shows it.
    pub pane: Option<u32>,
}

/// Where a change stands now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "RequestPartState")]
pub enum PartState {
    /// As the request left it, whatever a view's controls and sorts were set
    /// to since: Undo takes it back.
    Ours,
    /// As it was before the request.
    Back,
    /// Neither, or `why` holds.
    Stays,
}

/// Why a change stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "RequestPartWhy")]
pub enum Why {
    /// It changed since.
    Changed,
    /// The chart carries a drawing of the trader's made since.
    Drawn,
    /// An alert reads the drawing.
    Alert,
    /// Its pane is in a layout not shown.
    Layout,
}

/// One change of a request that Undo leaves alone.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
pub struct RequestStay {
    /// The change in words: `Alert at 142.30`.
    pub text: String,
}

struct Entry {
    id: Uuid,
    session: String,
    parts: Vec<Part>,
    stays: Vec<String>,
}

impl Entry {
    fn at(&self, desk: DeskId, key: &Key) -> Option<usize> {
        (self.parts.iter()).position(|part| part.desk == desk && part.key == *key)
    }

    /// `key` went from `found` to `left` by this request's hand.
    fn touch(
        &mut self,
        after: &Snapshot,
        key: Key,
        found: Option<Held>,
        left: Option<Held>,
        titles: &Titles<'_>,
    ) {
        let Some(at) = self.at(after.desk, &key) else {
            let Some((did, alone)) = words(found.as_ref(), left.as_ref(), titles) else {
                return;
            };
            let seen = match key {
                Key::Pane { .. } => after.drawings.keys().map(|(_, id)| id.0).collect(),
                Key::Drawing { id, .. } => (after.alerts.iter())
                    .filter(|(read, _)| *read == id.0)
                    .map(|(_, alert)| *alert)
                    .collect(),
                _ => BTreeSet::new(),
            };
            self.parts.push(Part {
                desk: after.desk,
                key,
                before: found,
                after: left,
                mixed: false,
                taken: None,
                seen,
                did,
                alone,
            });
            return;
        };
        let part = &mut self.parts[at];
        let back = part.back(found.as_ref());
        // Of a view: what another hand changed elsewhere in it since is none of this request's.
        let base = match part.key {
            Key::Props { .. } if back => found.clone(),
            _ => part.turned(found.as_ref(), false),
        };
        part.mixed |= base.is_none() && !back && !same(found.as_ref(), part.after.as_ref());
        part.before = base.or(part.before.take());
        part.after = left;
        part.taken = None;
        if let Some(said) = words(part.before.as_ref(), part.after.as_ref(), titles) {
            (part.did, part.alone) = said;
        }
        if !part.mixed && same(part.before.as_ref(), part.after.as_ref()) {
            self.parts.remove(at);
        }
    }

    /// [`Requests::file`] on the request's own entry.
    fn file(&mut self, before: &Snapshot, after: &Snapshot, titles: &Titles<'_>) -> bool {
        let mut filed = false;
        let ids = |shot: &Snapshot| shot.panes.keys().copied().collect::<BTreeSet<_>>();
        for pane in &ids(before) | &ids(after) {
            let (was, is) = (before.panes.get(&pane), after.panes.get(&pane));
            // A pane of a layout put away or brought out neither came nor went.
            if was == is || before.shelved.contains(&pane) != after.shelved.contains(&pane) {
                continue;
            }
            let key = Key::Pane { pane };
            let whole = |one: Option<&Pane>| one.map(|one| Held::Pane(Box::new(one.clone())));
            let placed = |one: &Pane| {
                before.layout == after.layout || matches!(one.seat, Seat::Answer { .. })
            };
            match (was, is) {
                _ if self.at(after.desk, &key).is_some() => {
                    self.touch(after, key, whole(was), whole(is), titles);
                }
                (None, Some(new)) if placed(new) => {
                    self.touch(after, key, None, whole(is), titles);
                }
                (Some(old), None) if placed(old) => {
                    (self.stays).push(format!("Closed {}", record_words(&old.record, titles)));
                }
                (Some(old), Some(new)) if old.record.kind != new.record.kind => {
                    self.stays.push(format!(
                        "Changed {} to {}",
                        record_words(&old.record, titles),
                        record_words(&new.record, titles)
                    ));
                }
                (Some(old), Some(new)) => {
                    for (key, found, left) in edits(pane, old, new) {
                        // A chart's picks alone make no part, but go with one the request turned.
                        let picks = matches!((&found, &left),
                            (Some(Held::Chart(a)), Some(Held::Chart(b))) if a.on(b));
                        filed |= !picks;
                        if !picks || self.at(after.desk, &key).is_some() {
                            self.touch(after, key, found, left, titles);
                        }
                    }
                    continue;
                }
                _ => continue,
            }
            filed = true;
        }
        let drawn = |shot: &Snapshot| shot.drawings.keys().cloned().collect::<BTreeSet<_>>();
        for at in &drawn(before) | &drawn(after) {
            let held = |shot: &Snapshot| {
                (shot.drawings.get(&at)).map(|one| Held::Drawing(Box::new(one.clone())))
            };
            let (found, left) = (held(before), held(after));
            if !same(found.as_ref(), left.as_ref()) {
                let (symbol, id) = at;
                self.touch(after, Key::Drawing { symbol, id }, found, left, titles);
                filed = true;
            }
        }
        filed
    }

    fn row(&self, desks: &[Now<'_>]) -> Request {
        let stands: Vec<(Stand, RequestPart)> = (self.parts.iter())
            .map(|part| {
                let now = on(desks, part.desk);
                let stand = part.stand(now);
                (stand, part.row(stand, now))
            })
            .collect();
        let count = |wanted: Stand| stands.iter().filter(|(stand, _)| *stand == wanted).count();
        Request {
            id: self.id,
            session: self.session.clone(),
            undo: count(Stand::Ours),
            redo: count(Stand::Back { redo: true }),
            stays: (self.stays.iter().cloned())
                .map(|text| RequestStay { text })
                .collect(),
            changed: stands.into_iter().map(|(_, row)| row).collect(),
        }
    }
}

fn on<'a, 'b>(desks: &'a [Now<'b>], desk: DeskId) -> Option<&'a Now<'b>> {
    desks.iter().find(|now| now.desk.id == desk)
}

/// What differs on a pane that was there before: its chart, its props, its
/// indicators.
fn edits(pane: u32, old: &Pane, new: &Pane) -> Vec<(Key, Option<Held>, Option<Held>)> {
    let charts = (chart(old), chart(new));
    let (old, new) = (&old.record, &new.record);
    let bound = old.indicators.iter().chain(&new.indicators);
    let ids: BTreeSet<ObjectId> = bound.map(|one| one.id).collect();
    let ends = [
        (Key::Chart { pane }, charts.0, charts.1),
        (Key::Props { pane }, Some(props(old)), Some(props(new))),
    ];
    (ends.into_iter())
        .chain(ids.into_iter().map(|id| {
            let key = Key::Indicator { pane, id };
            (key, indicator(old, id), indicator(new, id))
        }))
        .filter(|(_, found, left)| found != left)
        .collect()
}

/// The last [`KEPT`] requests that changed something.
#[derive(Default)]
pub struct Requests {
    /// Newest last.
    entries: VecDeque<Entry>,
    /// The rows [`Self::moved`] last answered on.
    framed: Vec<Request>,
}

impl Requests {
    fn entry(&self, id: Uuid) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    /// `edit` on request `id`'s entry, new where it has none and dropped where
    /// it is left naming nothing.
    fn edit<R>(&mut self, session: &str, id: Uuid, edit: impl FnOnce(&mut Entry) -> R) -> R {
        let held = self.entries.iter().position(|entry| entry.id == id);
        let at = held.unwrap_or_else(|| {
            self.entries.push_back(Entry {
                id,
                session: session.to_string(),
                parts: Vec::new(),
                stays: Vec::new(),
            });
            self.entries.len() - 1
        });
        let edited = edit(&mut self.entries[at]);
        if self.entries[at].parts.is_empty() && self.entries[at].stays.is_empty() {
            self.entries.remove(at);
        }
        if self.entries.len() > KEPT {
            self.entries.pop_front();
        }
        edited
    }

    /// File what request `id` of chat `session` changed in one write, one desk
    /// `before` it and `after`. `false` where the write moved nothing kept
    /// here, whose line under Stays is then the caller's ([`Self::stay`]).
    pub fn file(
        &mut self,
        session: &str,
        id: Uuid,
        before: &Snapshot,
        after: &Snapshot,
        titles: &Titles<'_>,
    ) -> bool {
        self.edit(session, id, |entry| entry.file(before, after, titles))
    }

    /// File a change of request `id` that Undo leaves alone, in words.
    pub fn stay(&mut self, session: &str, id: Uuid, text: String) {
        self.edit(session, id, |entry| entry.stays.push(text));
    }

    /// Every request kept, newest last, against the desks as they stand.
    #[must_use]
    pub fn rows(&self, desks: &[Desk]) -> Vec<Request> {
        let now = Now::of(desks);
        self.entries.iter().map(|entry| entry.row(&now)).collect()
    }

    /// Request `id`'s row; `None` once dropped.
    #[must_use]
    pub fn row(&self, id: Uuid, desks: &[Desk]) -> Option<Request> {
        Some(self.entry(id)?.row(&Now::of(desks)))
    }

    /// Whether a row differs from the one last answered on here, now kept as
    /// answered. Asked after every change to a desk: it is also what sees a
    /// part Undo took back move again by another hand, which ends its Redo.
    pub fn moved(&mut self, desks: &[Desk]) -> bool {
        let now = Now::of(desks);
        for part in self.entries.iter_mut().flat_map(|entry| &mut entry.parts) {
            // A layout put away hides its parts and moves none of them.
            if part.taken.is_some()
                && !matches!(
                    part.stand(on(&now, part.desk)),
                    Stand::Back { .. } | Stand::Stays(Why::Layout)
                )
            {
                part.taken = None;
            }
        }
        let rows = self.entries.iter().map(|entry| entry.row(&now)).collect();
        let was = std::mem::replace(&mut self.framed, rows);
        was != self.framed
    }

    /// What an Undo of request `id` does now, newest part first and charts'
    /// symbols and intervals last; or, with `redo`, what a Redo does, in the
    /// opposite order. Empty with nothing left to do; `None` once dropped.
    #[must_use]
    pub fn plan(&self, id: Uuid, redo: bool, desks: &[Desk]) -> Option<Vec<Step>> {
        let now = Now::of(desks);
        let wanted = match redo {
            true => Stand::Back { redo: true },
            false => Stand::Ours,
        };
        let mut parts: Vec<&Part> = (self.entry(id)?.parts.iter())
            .filter(|part| part.stand(on(&now, part.desk)) == wanted)
            .collect();
        parts.sort_by_key(|part| !matches!(part.key, Key::Chart { .. }));
        if !redo {
            parts.reverse();
        }
        let steps = parts.into_iter().map(|part| {
            let held = on(&now, part.desk).and_then(|now| now.held(&part.key));
            Step {
                desk: part.desk,
                key: part.key.clone(),
                act: part.act(held.as_ref(), redo),
                held,
            }
        });
        Some(steps.collect())
    }

    /// `step` of request `id`'s Undo is done and a Redo may put it back: `was`
    /// is [`tree`] before the step, `desk` as the step left it. Not called for
    /// a step no Redo can follow.
    pub fn took(&mut self, id: Uuid, step: &Step, was: Option<Tree>, desk: &Desk) {
        let entry = self.entries.iter_mut().find(|entry| entry.id == id);
        let part = entry.and_then(|entry| {
            (entry.parts.iter_mut()).find(|part| part.desk == step.desk && part.key == step.key)
        });
        if let Some(part) = part {
            // Its Redo puts back what this took, a slider the trader moved included.
            part.before = part
                .turned(step.held.as_ref(), false)
                .or(part.before.take());
            part.after.clone_from(&step.held);
            part.taken = Some(Place {
                was,
                left: tree(desk).cloned(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use taji_chart_objects::{
        AnnotationSet, AnnotationStyle, ChartObject, IndicatorRegistry, LineStyle, RegistryError,
        record_and_apply,
    };
    use taji_indicators_host::IndicatorBinding;
    use taji_pane_layout::{Answer, DeskLayout, Desks, KindPane, Position};

    use super::*;

    const SYMBOL: &str = "equity:AAPL";

    fn view() -> PaneKindRecord {
        PaneKindRecord::Plugin("demo.view".into())
    }

    fn indicator_title(definition: &str) -> Option<String> {
        (definition == "gex@1").then(|| "GEX levels".to_string())
    }

    fn pane_title(_: &PaneKindRecord, props: &Value) -> Option<String> {
        props["title"].as_str().map(str::to_string)
    }

    fn source(owner: ObjectOwner) -> ChartObjectSource {
        ChartObjectSource {
            owner,
            desk_id: DeskId::new(),
            model: None,
            turn_id: None,
        }
    }

    fn line(price: f64, owner: ObjectOwner) -> Annotation {
        let style = AnnotationStyle {
            color: 0xFF_FF_FF_FF,
            width: 1.0,
            line_style: LineStyle::Solid,
            opacity: 1.0,
            text: None,
        };
        Annotation::horizontal(price, style, AnnotationScope::Desk, source(owner))
    }

    /// Builds the host's own binding, with no catalog to look it up in.
    struct Registry;

    impl IndicatorRegistry for Registry {
        fn get_or_build(
            &self,
            definition: &str,
            params: Value,
            id: ObjectId,
            source: ChartObjectSource,
        ) -> Result<Box<dyn ChartObject>, RegistryError> {
            let binding = IndicatorBinding::new(id, source, definition.to_string(), params);
            Ok(Box::new(binding))
        }

        fn apply_update_params(
            &self,
            obj: &mut dyn ChartObject,
            new_params: Value,
        ) -> Result<(), RegistryError> {
            let binding = obj.as_any_mut().downcast_mut::<IndicatorBinding>();
            binding.expect("a binding").params = new_params;
            Ok(())
        }
    }

    /// One desk showing one 5m chart of [`SYMBOL`], and its requests.
    struct Rig {
        desks: Desks,
        chart: u32,
        log: Requests,
    }

    impl Rig {
        fn new() -> Self {
            let (desks, chart) = crate::fake::stack_with_pane(SYMBOL);
            Self {
                desks,
                chart,
                log: Requests::default(),
            }
        }

        fn desk(&mut self) -> &mut Desk {
            self.desks.active_mut().expect("the desk")
        }

        /// `write` as one write of request `id`; whether it was filed.
        fn asks<R>(&mut self, id: Uuid, write: impl FnOnce(&mut Self) -> R) -> (R, bool) {
            let before = Snapshot::of(self.desk());
            let wrote = write(self);
            let after = Snapshot::of(self.desk());
            let titles = Titles {
                indicator: &indicator_title,
                pane: &pane_title,
            };
            let filed = self.log.file("chat", id, &before, &after, &titles);
            (wrote, filed)
        }

        fn row(&self, id: Uuid) -> Request {
            self.log.row(id, self.desks.all()).expect("a request kept")
        }

        /// `(undo, redo)` of request `id`.
        fn counts(&self, id: Uuid) -> (usize, usize) {
            let row = self.row(id);
            (row.undo, row.redo)
        }

        fn edit(&mut self, command: &ChartCommand) {
            let symbol = crate::it(SYMBOL);
            let set = (self.desk().annotations.entry(symbol.clone()))
                .or_insert_with(|| AnnotationSet::new(symbol));
            record_and_apply(&mut set.state, command, source(ObjectOwner::User), None)
                .expect("the edit applies");
        }

        fn draw(&mut self, price: f64, owner: ObjectOwner) -> ObjectId {
            let annotation = line(price, owner);
            let id = annotation.id;
            self.edit(&ChartCommand::AddAnnotation { annotation });
            id
        }

        fn drag(&mut self, id: ObjectId, price: f64) {
            self.edit(&ChartCommand::SetAnchors {
                id,
                anchors: AnnotationAnchors::Horizontal {
                    anchor: Anchor::PriceOnly { price },
                },
            });
        }

        fn price(&mut self, id: ObjectId) -> Option<f64> {
            let set = self.desk().annotations.get(&crate::it(SYMBOL))?;
            level(AnnotationStore::new(set).get(id)?)
        }

        fn on_chart(&mut self, pane: u32, command: &ChartCommand) {
            let grid = self.desk().layout.as_grid().expect("a grid");
            (grid.chart_pane(pane).expect("a chart"))
                .record_chart_command(command, source(ObjectOwner::User), Some(&Registry))
                .expect("the edit applies");
        }

        fn bind(&mut self, pane: u32, definition: &str) -> ObjectId {
            let id = ObjectId::new();
            self.on_chart(
                pane,
                &ChartCommand::AddIndicator {
                    id,
                    definition: definition.to_string(),
                    params: json!({ "period": 20 }),
                    source: source(ObjectOwner::Agent),
                },
            );
            id
        }

        fn params(&mut self, pane: u32) -> Vec<Value> {
            let held = panes(self.desk()).remove(&pane).expect("the pane");
            let bound = held.record.indicators.into_iter();
            bound.map(|one| one.snapshot.params).collect()
        }

        fn turn(&mut self, pane: u32, symbol: &str, timeframe: Timeframe) {
            let (desk, symbol) = (self.desk(), crate::it(symbol));
            desk.pane_views.entry(pane).or_default().switched(&symbol);
            let grid = desk.layout.as_grid_mut().expect("a grid");
            (grid.chart_pane_mut(pane).expect("a chart"))
                .set_binding(taji_chart::ChartBinding::new(symbol, timeframe));
        }

        /// Chart `pane`'s box and legs picked in its view.
        fn pick(&mut self, pane: u32, box_size: Option<f64>, legs: bool) {
            let view = self.desk().pane_views.entry(pane).or_default();
            (view.box_size, view.legs) = (box_size, legs);
        }

        fn picks(&mut self) -> (Option<f64>, bool) {
            let view = &self.desks.active().expect("the desk").pane_views[&self.chart];
            (view.box_size, view.legs)
        }

        fn add_chart(&mut self) -> u32 {
            (self.desks)
                .add_pane(&PaneKindRecord::Chart, None, Position::Right, |id| {
                    chart_pane(id, SYMBOL, Timeframe::Daily)
                })
                .expect("room for a chart")
        }

        fn dock(&mut self, kind: PaneKindRecord, props: Value) -> u32 {
            let held = kind.clone();
            (self.desks)
                .add_pane(&kind, None, Position::Right, |id| {
                    Box::new(KindPane {
                        id,
                        kind: held,
                        props,
                        unread: None,
                    })
                })
                .expect("room for a pane")
        }

        /// The layout shown put away, and a new empty one brought out.
        fn new_layout(&mut self) {
            let desk = self.desk();
            desk.shelve();
            desk.open_layout(None);
            desk.layout = DeskLayout::Grid(PaneLayout::create());
        }

        fn answer(&mut self, title: &str) -> u32 {
            let desk = self.desks.active_id().expect("the desk");
            let props = json!({ "title": title });
            (self.desks)
                .answer_add(desk, view(), props, Some("chat".into()), None, 1)
                .expect("an answer opens")
                .0
        }

        /// Undo, or Redo, of request `id`, applied as the kernel will; the
        /// steps it took.
        fn press(&mut self, id: Uuid, redo: bool) -> Vec<Step> {
            let steps = (self.log.plan(id, redo, self.desks.all())).expect("a request kept");
            for step in &steps {
                let was = tree(self.desk()).cloned();
                match &step.act {
                    Act::Drawing { symbol, commands } => {
                        assert_eq!(*symbol, crate::it(SYMBOL));
                        commands.iter().for_each(|one| self.edit(one));
                    }
                    Act::Indicator { pane, commands } => {
                        commands.iter().for_each(|one| self.on_chart(*pane, one));
                    }
                    Act::Props { pane, props } => self.set_props(*pane, props.clone()),
                    Act::Chart { pane, to } => {
                        self.turn(*pane, &to.symbol.to_string(), to.timeframe);
                        self.pick(*pane, to.box_size, to.legs);
                    }
                    Act::Close { pane } => self.close(*pane),
                    Act::Open { pane, place } => self.open(pane, place.as_ref()),
                }
                if !redo {
                    let desk = self.desks.active().expect("the desk");
                    self.log.took(id, step, was, desk);
                }
            }
            self.log.moved(self.desks.all());
            steps
        }

        fn set_props(&mut self, pane: u32, props: Value) {
            let desk = self.desk();
            if let Some(answer) = desk.answers.iter_mut().find(|one| one.pane_id == pane) {
                answer.props = props;
                return;
            }
            let grid = desk.layout.as_grid_mut().expect("a grid");
            let kind = grid.pane_kind(pane).expect("the pane");
            let id = pane;
            grid.replace_pane(
                pane,
                Box::new(KindPane {
                    id,
                    kind,
                    props,
                    unread: None,
                }),
            );
        }

        fn close(&mut self, pane: u32) {
            let desk = self.desk();
            if desk.answer_end(pane).is_none() {
                desk.close_pane(pane).expect("the pane closes");
                desk.pane_views.remove(&pane);
            }
        }

        fn open(&mut self, pane: &Pane, place: Option<&Place>) {
            let (id, record) = (pane.record.pane_id, &pane.record);
            let desk = self.desk();
            desk.pane_views.insert(id, pane.view.clone());
            if let Seat::Answer {
                chat,
                at_utc,
                lease,
                redrawn,
            } = &pane.seat
            {
                desk.answers.push(Answer {
                    pane_id: id,
                    kind: record.kind.clone(),
                    props: record.props.clone(),
                    chat: chat.clone(),
                    at_utc: *at_utc,
                    last_focus_utc: 9,
                    focus_seq: 9,
                    lease: lease.clone(),
                    redrawn: *redrawn,
                    unread: None,
                });
                return;
            }
            let built = match record.timeframe {
                Some(timeframe) => chart_pane(id, SYMBOL, timeframe),
                None => Box::new(KindPane {
                    id,
                    kind: record.kind.clone(),
                    props: record.props.clone(),
                    unread: None,
                }),
            };
            let fits = place.and_then(|place| place.fits(desk)).cloned();
            match fits {
                Some(tree) => {
                    let grid = desk.layout.as_grid_mut().expect("a grid");
                    grid.insert_pane_with(id, |_| built);
                    (grid.set_workspace_layout(tree)).expect("every pane is live");
                }
                None => {
                    let mint = || 900;
                    desk.add_pane(id, &record.kind, None, Position::Right, mint, |_| built)
                        .expect("room for the pane");
                }
            }
        }

        fn alert_on(&mut self, id: ObjectId, state: &str) {
            let watch: Watch = serde_json::from_value(json!({
                "id": Uuid::from_u128(77),
                "symbol": SYMBOL,
                "when": "crosses",
                "drawing": id,
                "shape": "horizontal_line",
                "session": "regular",
                "added_utc": 1,
                "state": state,
            }))
            .expect("an alert");
            self.desk().watches = vec![watch];
        }
    }

    fn chart_pane(id: u32, symbol: &str, timeframe: Timeframe) -> Box<dyn taji_chart::Pane> {
        Box::new(taji_chart::ChartPane::new(
            id,
            taji_chart::ChartEngine::new(800.0, 600.0),
            taji_chart::ChartBinding::new(crate::it(symbol), timeframe),
        ))
    }

    const A: Uuid = Uuid::from_u128(1);
    const B: Uuid = Uuid::from_u128(2);

    /// `(text, state, why, now)` of each change.
    fn told(row: &Request) -> Vec<(&str, PartState, Option<Why>, Option<&str>)> {
        (row.changed.iter())
            .map(|one| (&*one.text, one.state, one.why, one.now.as_deref()))
            .collect()
    }

    fn stays(row: &Request) -> Vec<&str> {
        row.stays.iter().map(|one| &*one.text).collect()
    }

    use PartState::{Back, Ours, Stays};

    #[test]
    fn one_requests_changes_go_back_and_come_again() {
        let mut rig = Rig::new();
        let chart = rig.chart;
        let (view, _) = rig.asks(A, |rig| rig.answer("Earnings: AAPL"));
        let (low, _) = rig.asks(A, |rig| rig.draw(142.3, ObjectOwner::Agent));
        let (high, _) = rig.asks(A, |rig| rig.draw(151.0, ObjectOwner::Agent));
        rig.asks(A, |rig| rig.bind(chart, "gex@1"));
        rig.asks(A, |rig| rig.turn(chart, SYMBOL, Timeframe::OneMinute));
        rig.log.stay("chat", A, "Alert at 142.30".into());

        let row = rig.row(A);
        assert_eq!((row.undo, row.redo, &*row.session), (5, 0, "chat"));
        assert_eq!(
            told(&row),
            [
                ("Added “Earnings: AAPL” view", Ours, None, None),
                ("Drew a level at 142.30", Ours, None, None),
                ("Drew a level at 151.00", Ours, None, None),
                ("Added GEX levels to the chart", Ours, None, None),
                ("Chart to 1m", Ours, None, None),
            ]
        );
        assert_eq!(stays(&row), ["Alert at 142.30"]);
        assert_eq!(row.changed[0].pane, Some(view));
        assert_eq!(row.changed[1].pane, Some(chart), "a drawing shows there");

        rig.press(A, false);
        assert_eq!(rig.counts(A), (0, 5));
        assert!(rig.desk().answers.is_empty());
        assert_eq!((rig.price(low), rig.price(high)), (None, None));
        assert!(rig.params(chart).is_empty());
        assert!(rig.press(A, false).is_empty(), "a second press is harmless");

        rig.press(A, true);
        assert_eq!(rig.counts(A), (5, 0));
        assert_eq!(
            (rig.price(low), rig.price(high)),
            (Some(142.3), Some(151.0))
        );
        assert_eq!(rig.row(A).stays, row.stays);
    }

    /// The order the kernel applies: a drawing goes before the chart it was
    /// drawn on turns back, whichever the request did first.
    #[test]
    fn undo_goes_newest_first_with_charts_last_and_redo_the_other_way() {
        let mut rig = Rig::new();
        let chart = rig.chart;
        let (first, _) = rig.asks(A, |rig| rig.draw(1.0, ObjectOwner::Agent));
        rig.asks(A, |rig| rig.turn(chart, "equity:MSFT", Timeframe::Daily));
        let (last, _) = rig.asks(A, |rig| rig.draw(2.0, ObjectOwner::Agent));
        let symbol = crate::it(SYMBOL);
        let drawing = |id| Key::Drawing {
            symbol: symbol.clone(),
            id,
        };
        let keys = |steps: Vec<Step>| steps.into_iter().map(|one| one.key).collect::<Vec<_>>();
        let undone = [drawing(last), drawing(first), Key::Chart { pane: chart }];
        assert_eq!(keys(rig.press(A, false)), undone);
        let mut again = keys(rig.press(A, true));
        again.reverse();
        assert_eq!(again, undone);
    }

    #[test]
    fn a_chart_reads_its_interval_and_its_symbol_where_that_moved_too() {
        let mut rig = Rig::new();
        let chart = rig.chart;
        rig.asks(A, |rig| rig.turn(chart, SYMBOL, Timeframe::OneHour));
        assert_eq!(told(&rig.row(A)), [("Chart to 1h", Ours, None, None)]);
        rig.asks(A, |rig| rig.turn(chart, "equity:QQQ", Timeframe::OneHour));
        assert_eq!(told(&rig.row(A)), [("Chart to QQQ, 1h", Ours, None, None)]);

        rig.turn(chart, "equity:QQQ", Timeframe::Daily);
        assert_eq!(
            told(&rig.row(A)),
            [("Chart to QQQ, 1h", Stays, Some(Why::Changed), Some("D"))],
            "moved by hand, or by a link"
        );
        rig.turn(chart, "equity:QQQ", Timeframe::OneHour);
        rig.press(A, false);
        let grid = rig.desk().layout.as_grid().unwrap();
        let bound = grid.chart_pane(chart).unwrap().binding().clone();
        assert_eq!(
            (bound.symbol, bound.timeframe),
            (crate::it(SYMBOL), Timeframe::FiveMinute)
        );
    }

    /// Undo would turn the chart and clear what the hand picked, and so would Redo.
    #[test]
    fn a_chart_whose_box_or_legs_a_hand_picked_since_stays() {
        for (box_size, legs) in [(Some(1.0), false), (None, true)] {
            let mut rig = Rig::new();
            let chart = rig.chart;
            let turn = |rig: &mut Rig, symbol| rig.turn(chart, symbol, Timeframe::FiveMinute);
            rig.asks(A, |rig| turn(rig, "equity:MSFT"));
            rig.pick(chart, box_size, legs);
            let stays = [("Chart to MSFT, 5m", Stays, Some(Why::Changed), None)];
            assert_eq!(told(&rig.row(A)), stays);
            assert!(rig.press(A, false).is_empty());

            rig.pick(chart, None, false);
            rig.press(A, false);
            assert_eq!(rig.counts(A), (0, 1));
            rig.pick(chart, box_size, legs);
            rig.log.moved(rig.desks.all());
            assert_eq!(rig.counts(A), (0, 0));
            rig.asks(A, |rig| turn(rig, "equity:QQQ"));
            assert_eq!(rig.counts(A), (0, 0), "picked between two touches");
        }
    }

    /// The hand's turn cleared the box again, which is no pick of it.
    #[test]
    fn a_chart_turned_back_by_hand_is_back_without_its_box() {
        let mut rig = Rig::new();
        let chart = rig.chart;
        let turn = |rig: &mut Rig, symbol| rig.turn(chart, symbol, Timeframe::FiveMinute);
        rig.pick(chart, Some(2.5), false);
        rig.asks(A, |rig| turn(rig, "equity:MSFT"));
        turn(&mut rig, SYMBOL);
        assert_eq!(told(&rig.row(A)), [("Chart to MSFT, 5m", Back, None, None)]);
        rig.asks(A, |rig| turn(rig, "equity:QQQ"));
        rig.press(A, false);
        assert_eq!((rig.picks(), rig.counts(A)), ((Some(2.5), false), (0, 1)));
        rig.pick(chart, None, false);
        assert_eq!(rig.counts(A), (0, 0), "cleared by hand since");
    }

    /// Alone it is a view's pick, whose line is the caller's.
    #[test]
    fn a_box_the_request_picks_on_a_chart_it_turned_is_its_own() {
        let mut rig = Rig::new();
        let chart = rig.chart;
        let picks = |rig: &mut Rig, size| rig.asks(A, |rig| rig.pick(chart, Some(size), false)).1;
        assert!(!picks(&mut rig, 2.5));
        assert!(rig.log.row(A, rig.desks.all()).is_none());
        rig.asks(A, |rig| {
            rig.turn(chart, "equity:MSFT", Timeframe::FiveMinute);
        });
        assert!(!picks(&mut rig, 1.0));
        assert_eq!(rig.counts(A), (1, 0));
        rig.press(A, false);
        assert_eq!(rig.picks(), (Some(2.5), false));
        rig.press(A, true);
        assert_eq!((rig.picks(), rig.counts(A)), ((Some(1.0), false), (1, 0)));
    }

    #[test]
    fn a_chart_the_request_turned_away_and_back_gets_its_box_back() {
        let mut rig = Rig::new();
        let chart = rig.chart;
        rig.pick(chart, Some(2.5), false);
        for symbol in ["equity:MSFT", SYMBOL] {
            rig.asks(A, |rig| {
                rig.turn(chart, symbol, Timeframe::FiveMinute);
            });
        }
        assert_eq!(told(&rig.row(A)), [("Chart to AAPL, 5m", Ours, None, None)]);
        rig.press(A, false);
        assert_eq!((rig.picks(), rig.counts(A)), ((Some(2.5), false), (0, 1)));
    }

    #[test]
    fn a_restyled_drawing_goes_back_whole() {
        let mut rig = Rig::new();
        let id = rig.draw(100.0, ObjectOwner::User);
        let held = |rig: &mut Rig| {
            let store = AnnotationStore::new(&rig.desk().annotations[&crate::it(SYMBOL)]);
            store.get(id).expect("the level").clone()
        };
        let was = held(&mut rig);
        let patches = [
            AnnotationPatch {
                style: Some(AnnotationStyle {
                    width: 4.0,
                    ..was.style.clone()
                }),
                ..AnnotationPatch::default()
            },
            AnnotationPatch {
                visible: Some(false),
                ..AnnotationPatch::default()
            },
            AnnotationPatch {
                z_index: Some(7),
                ..AnnotationPatch::default()
            },
            AnnotationPatch {
                group: Some(ClearableLabel::Set("Highs".into())),
                ..AnnotationPatch::default()
            },
        ];
        for (request, patch) in (10..).map(Uuid::from_u128).zip(patches) {
            rig.asks(request, |rig| {
                rig.edit(&ChartCommand::UpdateAnnotation { id, patch });
            });
            let left = held(&mut rig);
            assert_eq!(
                told(&rig.row(request)),
                [("Edited a level at 100.00", Ours, None, None)]
            );
            rig.press(request, false);
            assert_eq!(held(&mut rig), was);
            rig.press(request, true);
            assert_eq!(held(&mut rig), left);
            rig.press(request, false);
        }
    }

    #[test]
    fn a_drawing_edited_or_deleted_goes_back_whole() {
        let mut rig = Rig::new();
        let id = rig.draw(100.0, ObjectOwner::User);
        rig.asks(A, |rig| rig.drag(id, 105.0));
        assert_eq!(
            told(&rig.row(A)),
            [("Moved a level to 105.00", Ours, None, None)]
        );
        rig.asks(A, |rig| {
            let patch = AnnotationPatch {
                label: Some(ClearableLabel::Set("High".into())),
                ..AnnotationPatch::default()
            };
            rig.edit(&ChartCommand::UpdateAnnotation { id, patch });
        });
        rig.press(A, false);
        assert_eq!((rig.price(id), rig.counts(A)), (Some(100.0), (0, 1)));

        rig.asks(B, |rig| rig.edit(&ChartCommand::Delete { id }));
        assert_eq!(
            told(&rig.row(B)),
            [("Deleted a level at 100.00", Ours, None, None)]
        );
        rig.press(B, false);
        assert_eq!((rig.price(id), rig.counts(B)), (Some(100.0), (0, 1)));
    }

    #[test]
    fn an_indicators_settings_go_back() {
        let mut rig = Rig::new();
        let chart = rig.chart;
        let id = rig.bind(chart, "rsi@1");
        let set = |rig: &mut Rig, period: u32| {
            let new_params = Some(json!({ "period": period }));
            rig.on_chart(chart, &ChartCommand::UpdateIndicator { id, new_params });
        };
        rig.asks(A, |rig| set(rig, 9));
        assert_eq!(told(&rig.row(A)), [("Edited rsi", Ours, None, None)]);
        rig.press(A, false);
        assert_eq!(rig.params(chart), [json!({ "period": 20 })]);

        rig.asks(B, |rig| {
            rig.on_chart(chart, &ChartCommand::RemoveIndicator { id });
        });
        rig.press(B, false);
        assert_eq!(rig.params(chart), [json!({ "period": 20 })]);
    }

    #[test]
    fn a_view_edit_goes_back_on_a_pane_and_on_an_answer() {
        let mut rig = Rig::new();
        let docked = rig.dock(view(), json!({ "title": "Docked", "n": 1 }));
        let floating = rig.answer("Floating");
        rig.asks(A, |rig| {
            rig.set_props(docked, json!({ "title": "Docked", "n": 2 }));
        });
        rig.asks(A, |rig| {
            rig.set_props(floating, json!({ "title": "Floating", "n": 2 }));
        });
        assert_eq!(
            told(&rig.row(A)),
            [
                ("Edited “Docked” view", Ours, None, None),
                ("Edited “Floating” view", Ours, None, None),
            ]
        );
        rig.press(A, false);
        let held = panes(rig.desk());
        assert_eq!(
            held[&docked].record.props,
            json!({ "title": "Docked", "n": 1 })
        );
        assert_eq!(held[&floating].record.props, json!({ "title": "Floating" }));
    }

    /// What a request does to its own new pane is that pane's one part, and
    /// what moves there by itself is no change.
    #[test]
    fn an_added_pane_is_one_part_with_all_the_request_put_on_it() {
        let mut rig = Rig::new();
        let (pane, _) = rig.asks(A, Rig::add_chart);
        rig.asks(A, |rig| rig.bind(pane, "rsi@1"));
        rig.asks(A, |rig| rig.turn(pane, SYMBOL, Timeframe::OneHour));
        assert_eq!(
            told(&rig.row(A)),
            [("Added the chart of AAPL, 1h", Ours, None, None)]
        );
        rig.desk().pane_views.entry(pane).or_default().bars = 300;
        assert_eq!(rig.counts(A), (1, 0), "the window sets its bars by itself");
        rig.bind(pane, "macd@1");
        assert_eq!(
            told(&rig.row(A)),
            [("Chart of AAPL, 1h", Stays, Some(Why::Changed), None)]
        );
    }

    #[test]
    fn focus_and_provenance_are_no_change() {
        let mut rig = Rig::new();
        let pane = rig.answer("View");
        let id = rig.draw(100.0, ObjectOwner::User);
        let ((), filed) = rig.asks(A, |rig| {
            rig.desk().answer_focus(pane, 50);
            let mut same = line(100.0, ObjectOwner::Agent);
            same.id = id;
            rig.edit(&ChartCommand::Delete { id });
            rig.edit(&ChartCommand::AddAnnotation { annotation: same });
        });
        assert!(!filed);
        assert!(rig.log.row(A, rig.desks.all()).is_none(), "nothing to name");
    }

    #[test]
    fn two_touches_keep_the_first_before_and_the_last_after() {
        let mut rig = Rig::new();
        let id = rig.draw(100.0, ObjectOwner::User);
        rig.asks(A, |rig| rig.drag(id, 105.0));
        rig.asks(A, |rig| rig.drag(id, 110.0));
        assert_eq!(
            told(&rig.row(A)),
            [("Moved a level to 110.00", Ours, None, None)]
        );
        rig.press(A, false);
        assert_eq!(rig.price(id), Some(100.0));
        rig.press(A, true);
        assert_eq!(rig.price(id), Some(110.0));
        let ((), filed) = rig.asks(A, |rig| rig.drag(id, 100.0));
        assert!(filed, "the write moved a part, so no line under Stays");
        assert!(
            rig.log.row(A, rig.desks.all()).is_none(),
            "it changed nothing"
        );
    }

    #[test]
    fn a_part_another_hand_moved_between_two_touches_stays_for_good() {
        let mut rig = Rig::new();
        let id = rig.draw(100.0, ObjectOwner::User);
        rig.asks(A, |rig| rig.drag(id, 105.0));
        rig.drag(id, 107.0);
        rig.asks(A, |rig| rig.drag(id, 110.0));
        let stuck = [("Level at 110.00", Stays, Some(Why::Changed), None)];
        assert_eq!(told(&rig.row(A)), stuck);
        assert!(rig.press(A, false).is_empty());
        assert_eq!(rig.price(id), Some(110.0));
    }

    #[test]
    fn a_part_the_trader_moved_stays_and_says_where_it_is() {
        let mut rig = Rig::new();
        let (id, _) = rig.asks(A, |rig| rig.draw(151.0, ObjectOwner::Agent));
        rig.log.moved(rig.desks.all());
        assert!(!rig.log.moved(rig.desks.all()), "no row moved");
        rig.drag(id, 151.6);
        assert!(rig.log.moved(rig.desks.all()));
        let row = rig.row(A);
        assert_eq!(row.undo, 0);
        assert_eq!(
            told(&row),
            [("Level at 151.00", Stays, Some(Why::Changed), Some("151.60"))]
        );
        rig.drag(id, 151.0);
        rig.edit(&ChartCommand::SetLocked { id, locked: true });
        assert_eq!(
            told(&rig.row(A)),
            [("Level at 151.00", Stays, Some(Why::Changed), None)],
            "locked, at the same price"
        );
    }

    #[test]
    fn redo_counts_only_what_this_undo_took_back() {
        let mut rig = Rig::new();
        let (id, _) = rig.asks(A, |rig| rig.draw(100.0, ObjectOwner::Agent));
        rig.edit(&ChartCommand::Delete { id });
        assert_eq!(
            told(&rig.row(A)),
            [("Drew a level at 100.00", Back, None, None)]
        );
        assert_eq!(rig.counts(A), (0, 0), "the trader deleted it");

        let (id, _) = rig.asks(B, |rig| rig.draw(200.0, ObjectOwner::Agent));
        rig.press(B, false);
        assert_eq!(rig.counts(B), (0, 1));
        let mut again = line(200.0, ObjectOwner::Agent);
        again.id = id;
        rig.edit(&ChartCommand::AddAnnotation { annotation: again });
        rig.log.moved(rig.desks.all());
        assert_eq!(rig.counts(B), (1, 0), "as an undo by key leaves it");
        rig.edit(&ChartCommand::Delete { id });
        rig.log.moved(rig.desks.all());
        assert_eq!(rig.counts(B), (0, 0), "and then the trader deleted it");
    }

    #[test]
    fn a_touch_after_undo_counts_from_there() {
        let mut rig = Rig::new();
        let id = rig.draw(100.0, ObjectOwner::User);
        rig.asks(A, |rig| rig.drag(id, 105.0));
        rig.press(A, false);
        rig.asks(A, |rig| rig.drag(id, 110.0));
        assert_eq!(rig.counts(A), (1, 0));
        rig.press(A, false);
        assert_eq!(rig.price(id), Some(100.0));
    }

    #[test]
    fn a_later_request_on_the_same_part_holds_the_first_until_it_is_undone() {
        let mut rig = Rig::new();
        let id = rig.draw(100.0, ObjectOwner::User);
        rig.asks(A, |rig| rig.drag(id, 105.0));
        rig.asks(B, |rig| rig.drag(id, 110.0));
        assert_eq!((rig.counts(A), rig.counts(B)), ((0, 0), (1, 0)));
        rig.press(B, false);
        assert_eq!((rig.price(id), rig.counts(A)), (Some(105.0), (1, 0)));
        rig.press(A, false);
        assert_eq!(rig.price(id), Some(100.0));
    }

    #[test]
    fn an_added_chart_the_trader_drew_on_since_stays() {
        let mut rig = Rig::new();
        rig.draw(90.0, ObjectOwner::User);
        rig.asks(A, Rig::add_chart);
        rig.asks(B, |rig| rig.draw(95.0, ObjectOwner::Agent));
        assert_eq!(
            rig.counts(A),
            (1, 0),
            "a drawing of before, an agent's since"
        );
        let id = rig.draw(99.0, ObjectOwner::User);
        assert_eq!(
            told(&rig.row(A)),
            [("Chart of AAPL, D", Stays, Some(Why::Drawn), None)]
        );
        rig.edit(&ChartCommand::Delete { id });
        assert_eq!(rig.counts(A), (1, 0));
    }

    #[test]
    fn a_drawing_an_alert_reads_stays_unless_it_was_there_before() {
        let mut rig = Rig::new();
        let old = rig.draw(90.0, ObjectOwner::User);
        let (new, _) = rig.asks(A, |rig| rig.draw(100.0, ObjectOwner::Agent));
        rig.alert_on(old, "active");
        rig.asks(A, |rig| rig.drag(old, 95.0));
        assert_eq!(rig.counts(A), (2, 0), "it is moved back, not removed");
        for state in ["active", "paused"] {
            rig.alert_on(new, state);
            assert_eq!(
                told(&rig.row(A)),
                [
                    ("Level at 100.00", Stays, Some(Why::Alert), None),
                    ("Moved a level to 95.00", Ours, None, None),
                ],
                "{state}"
            );
        }
        rig.alert_on(new, "triggered");
        assert_eq!(rig.counts(A), (2, 0), "an alert that is over reads nothing");
    }

    /// An alert waits where its level is: one set since the request moved the
    /// level was set at that price, and neither Undo nor Redo moves it.
    #[test]
    fn a_level_an_alert_was_set_on_since_is_not_moved() {
        let mut rig = Rig::new();
        let id = rig.draw(90.0, ObjectOwner::User);
        rig.asks(A, |rig| rig.drag(id, 95.0));
        rig.alert_on(id, "active");
        rig.asks(A, |rig| rig.drag(id, 97.0));
        assert_eq!(
            told(&rig.row(A)),
            [("Level at 97.00", Stays, Some(Why::Alert), None)]
        );
        rig.desk().watches.clear();
        rig.press(A, false);
        assert_eq!((rig.price(id), rig.counts(A)), (Some(90.0), (0, 1)));
        rig.alert_on(id, "active");
        assert_eq!(rig.counts(A), (0, 0));

        rig.desk().watches.clear();
        rig.asks(B, |rig| rig.edit(&ChartCommand::Delete { id }));
        rig.press(B, false);
        assert_eq!(rig.counts(B), (0, 1));
        rig.alert_on(id, "active");
        assert_eq!(rig.counts(B), (0, 0), "a Redo would delete its level");
    }

    #[test]
    fn a_level_restyled_goes_back_whatever_alert_reads_it() {
        let mut rig = Rig::new();
        let id = rig.draw(90.0, ObjectOwner::User);
        let patch = AnnotationPatch {
            label: Some(ClearableLabel::Set("Support".into())),
            ..AnnotationPatch::default()
        };
        rig.asks(A, |rig| {
            rig.edit(&ChartCommand::UpdateAnnotation { id, patch })
        });
        rig.alert_on(id, "active");
        assert_eq!(rig.counts(A), (1, 0), "its price is as it was");
    }

    #[test]
    fn a_part_in_a_layout_not_shown_stays_and_drawings_still_go() {
        let mut rig = Rig::new();
        let chart = rig.chart;
        rig.asks(A, |rig| rig.dock(view(), json!({ "title": "Gamma" })));
        rig.asks(A, |rig| rig.bind(chart, "rsi@1"));
        rig.asks(A, |rig| rig.draw(100.0, ObjectOwner::Agent));
        rig.new_layout();
        assert_eq!(
            told(&rig.row(A)),
            [
                ("“Gamma” view", Stays, Some(Why::Layout), None),
                ("rsi", Stays, Some(Why::Layout), None),
                ("Drew a level at 100.00", Ours, None, None),
            ]
        );
    }

    #[test]
    fn a_layout_brought_out_adds_and_closes_no_pane() {
        let mut rig = Rig::new();
        rig.dock(PaneKindRecord::Notes, Value::Null);
        let ((), filed) = rig.asks(A, |rig| {
            rig.new_layout();
            rig.dock(PaneKindRecord::Chain, Value::Null);
        });
        assert!(!filed, "a layout is a line under Stays, the caller's");
    }

    #[test]
    fn a_kept_view_stays() {
        let mut rig = Rig::new();
        let (pane, _) = rig.asks(A, |rig| rig.answer("Earnings: AAPL"));
        let desk = rig.desks.active_id().unwrap();
        (rig.desks)
            .answer_keep(desk, pane, None, Position::Right)
            .expect("it docks");
        let row = rig.row(A);
        assert_eq!(
            told(&row),
            [("“Earnings: AAPL” view", Stays, Some(Why::Changed), None)]
        );
        assert_eq!(row.changed[0].pane, Some(pane));
    }

    #[test]
    fn a_pane_closed_or_made_another_kind_is_a_line_under_stays() {
        let mut rig = Rig::new();
        let notes = rig.dock(PaneKindRecord::Notes, Value::Null);
        let ((), filed) = rig.asks(A, |rig| {
            let grid = rig.desk().layout.as_grid_mut().unwrap();
            let pane = KindPane {
                id: notes,
                kind: PaneKindRecord::Chain,
                props: Value::Null,
                unread: None,
            };
            grid.replace_pane(notes, Box::new(pane));
        });
        assert!(filed);
        rig.asks(A, |rig| rig.close(notes));
        let row = rig.row(A);
        assert_eq!(
            stays(&row),
            [
                "Changed the notes to the option chain",
                "Closed the option chain"
            ]
        );
        assert!(row.changed.is_empty());
    }

    #[test]
    fn a_ninth_answer_names_the_one_it_pushed_out() {
        let mut rig = Rig::new();
        for n in 1..=8 {
            rig.answer(&format!("View {n}"));
        }
        rig.asks(A, |rig| rig.answer("View 9"));
        let row = rig.row(A);
        assert_eq!(told(&row), [("Added “View 9” view", Ours, None, None)]);
        assert_eq!(stays(&row), ["Closed “View 1” view"]);
    }

    #[test]
    fn a_pane_the_request_closed_itself_leaves_nothing_to_name() {
        let mut rig = Rig::new();
        let (pane, _) = rig.asks(A, |rig| rig.answer("Draft"));
        let ((), filed) = rig.asks(A, |rig| rig.close(pane));
        assert!(filed);
        assert!(rig.log.row(A, rig.desks.all()).is_none());
    }

    #[test]
    fn an_indicator_whose_chart_is_closed_can_go_nowhere() {
        let mut rig = Rig::new();
        let pane = rig.add_chart();
        let id = rig.bind(pane, "rsi@1");
        rig.asks(A, |rig| rig.bind(pane, "macd@1"));
        rig.asks(B, |rig| {
            rig.on_chart(pane, &ChartCommand::RemoveIndicator { id });
        });
        rig.press(A, false);
        rig.close(pane);
        assert_eq!(rig.counts(A), (0, 0), "no Redo onto a chart that is gone");
        assert_eq!(rig.counts(B), (0, 0));
        assert_eq!(rig.row(B).changed[0].why, Some(Why::Changed));
        assert_eq!(rig.row(B).changed[0].pane, None);
    }

    #[test]
    fn a_deleted_desks_parts_offer_nothing() {
        let mut rig = Rig::new();
        let id = rig.draw(100.0, ObjectOwner::User);
        rig.asks(A, |rig| rig.edit(&ChartCommand::Delete { id }));
        assert_eq!(rig.log.row(A, &[]).expect("kept").undo, 0);
        assert!(rig.log.plan(A, false, &[]).expect("kept").is_empty());
    }

    #[test]
    fn redo_gives_a_docked_pane_its_old_place_while_the_layout_holds() {
        let mut rig = Rig::new();
        let (chart, notes) = (rig.chart, PaneKindRecord::Notes);
        rig.asks(A, |rig| rig.dock(view(), json!({ "title": "One" })));
        rig.asks(A, |rig| rig.dock(view(), json!({ "title": "Two" })));
        let was = tree(rig.desk()).cloned();
        rig.press(A, false);
        assert_eq!(tree(rig.desk()).unwrap().panes(), [chart]);
        rig.press(A, true);
        assert_eq!(tree(rig.desk()).cloned(), was);

        rig.press(A, false);
        rig.dock(notes, Value::Null);
        let steps = rig.log.plan(A, true, rig.desks.all()).unwrap();
        let Act::Open { place, .. } = &steps[0].act else {
            panic!("{steps:?}");
        };
        let place = place.as_ref().expect("its Undo kept one");
        assert_eq!(place.fits(rig.desks.active().unwrap()), None);
    }

    /// A step [`Requests::took`] was not told of, a draft's, has no Redo.
    #[test]
    fn a_step_not_taken_has_no_redo() {
        let mut rig = Rig::new();
        let (pane, _) = rig.asks(A, |rig| rig.answer("Draft"));
        rig.close(pane);
        assert_eq!(rig.counts(A), (0, 0));
        assert_eq!(rig.row(A).changed[0].state, Back);
    }

    #[test]
    fn the_last_twenty_requests_are_kept() {
        let mut rig = Rig::new();
        let id = |n: usize| Uuid::from_u128(100 + n as u128);
        for n in 0..KEPT {
            rig.log.stay("chat", id(n), "Order".into());
        }
        rig.log.stay("chat", id(0), "Order again".into());
        assert_eq!(rig.log.rows(rig.desks.all()).len(), KEPT);
        rig.asks(id(KEPT), |_| ());
        assert!(
            rig.log.row(id(0), rig.desks.all()).is_some(),
            "a request that changed nothing takes no place"
        );
        rig.log.stay("chat", id(KEPT), "Order".into());
        let kept: Vec<Uuid> = (rig.log.rows(rig.desks.all()).iter())
            .map(|row| row.id)
            .collect();
        assert_eq!(kept, (1..=KEPT).map(id).collect::<Vec<_>>(), "newest last");
        assert!(rig.log.row(id(0), rig.desks.all()).is_none());
        assert!(rig.log.plan(id(0), false, rig.desks.all()).is_none());
    }

    #[test]
    fn a_row_reads_on_the_wire_with_every_member() {
        let mut rig = Rig::new();
        let chart = rig.chart;
        rig.asks(A, |rig| rig.draw(100.0, ObjectOwner::Agent));
        rig.log.stay("chat", A, "Order".into());
        let desk = rig.desk().id;
        assert_eq!(
            serde_json::to_value(rig.row(A)).unwrap(),
            json!({
                "id": A,
                "session": "chat",
                "undo": 1,
                "redo": 0,
                "changed": [{
                    "text": "Drew a level at 100.00",
                    "state": "ours",
                    "why": null,
                    "now": null,
                    "desk": desk,
                    "pane": chart,
                }],
                "stays": [{ "text": "Order" }],
            })
        );
    }
}
