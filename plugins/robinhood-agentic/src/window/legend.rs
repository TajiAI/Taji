//! Steering Legend through the client: controls found by role and accessible name, each click checked against a
//! closed list and hit-tested first, keys from a closed set, fixed delays. It reads no URL and no file; the caller
//! checks the layout and the page's visibility (off the tap) and confirms a steer through the tap. A chart is told
//! from Taji's other widgets by the tree: its link button shares a widget's subtree with `Select an Interval` or `Comparisons Menu`; the option
//! chain by its `Open filter menu` button sharing one with a `Settings` button and a link button; the asset insights
//! widget by its
//! `Summary` and `Fundamentals` tabs sharing one with a link button; the futures list's watchlist widget by its list
//! chooser sharing one with an `Add symbol` button.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::future::Future;
use std::time::Duration;

use chrono::{Datelike, Month, NaiveDate, Weekday};
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::data_request::{future_root, is_dated_future};
use tokio::time::{Instant, sleep};

use super::cdp::{Cdp, CdpError, Method};
use super::list_rows::NAME as FUTURES_LIST;
use super::lists::NAMES;

/// A watchlist widget's list chooser lists each list as a `menuitemradio`; the chain's strikes are `radio`s in a
/// `radiogroup`, its IV toggle a `menuitemcheckbox`, an open expiry's row cells `gridcell`s; the asset insights widget
/// is told by its `tab`s; the symbol search's popup is a `tooltip`.
const ROLES: &[&str] = &[
    "button",
    "StaticText",
    "gridcell",
    "tab",
    "menuitem",
    "menuitemradio",
    "menuitemcheckbox",
    "radio",
    "radiogroup",
    "textbox",
    "dialog",
    "alertdialog",
    "tooltip",
];
/// The roles of a list's or grid's rows and cells, whose buttons are never a widget's list chooser.
const ROW_ROLES: &[&str] = &["row", "gridcell", "cell", "listitem"];
const NEVER: &[&str] = &[
    "buy",
    "sell",
    "order",
    "trade",
    "ladder",
    "position",
    "account",
    "auto-send",
    "delete",
];
const BUTTONS: &[&str] = &[
    OPEN_PRESETS,
    START_FROM_SCRATCH,
    ADD_CHART,
    ADD_WIDGETS,
    ADD_WATCHLIST,
    ADD_CHAIN,
    ADD_SNAPSHOT,
    COMPARISONS_MENU,
    REMOVE_COMPARISON,
];
/// The search's class buttons, clickable while the search is open; the others (All, Indexes) are never pressed.
const EQUITIES: &str = "Equities";
const FUTURES: &str = "Futures";
const CRYPTO: &str = "Crypto";
const CLASSES: &[&str] = &[EQUITIES, FUTURES, CRYPTO];
pub(crate) const OPEN_PRESETS: &str = "Open preset layouts popover";
const START_FROM_SCRATCH: &str = "Start from scratch";
const ADD_CHART: &str = "Add chart";
const SELECT_INTERVAL: &str = "Select an Interval";
/// A watchlist widget's button; the chart's header holds the words only inside longer names.
const ADD_SYMBOL: &str = "Add symbol";
const ADD_WIDGETS: &str = "Add Widgets";
/// The Add Widgets menu's watchlist entry; a new watchlist widget opens on the account's newest list.
const ADD_WATCHLIST: &str = "Add watchlist table";
/// The Add Widgets menu's option chain entry; a new chain joins a link group, which Taji leaves.
const ADD_CHAIN: &str = "Add option chain table";
/// The Add Widgets menu's asset insights (Snapshot) entry; the widget opens in the `Green` link group.
const ADD_SNAPSHOT: &str = "Add asset insights";
/// The asset insights widget's tabs, which no other widget of Taji's shows.
const SUMMARY: &str = "Summary";
const FUNDAMENTALS: &str = "Fundamentals";
const SNAPSHOT: &str = "an asset insights widget";
const SNAPSHOT_LINK: &str = "the asset insights widget's link button";
const SNAPSHOT_UNLINKED: &str = "an unlinked asset insights widget";
/// The chain's strikes and expiries filter; its header's `Settings` holds the IV toggle.
const FILTER: &str = "Open filter menu";
const SETTINGS: &str = "Settings";
const SHOW_IV: &str = "Show IV and expected move";
/// The filter's strikes group; its days group also has a radio named `All`.
const STRIKES: &str = "Number of strikes";
const ALL: &str = "All";
const DONE: &str = "Done";
const CHAIN: &str = "an option chain widget";
const CHAIN_LINK: &str = "the option chain's link button";
const CHAIN_SYMBOL: &str = "the option chain's symbol button";
const CHAIN_ON: &str = "the option chain on the asked underlying";
const EXPIRY: &str = "the asked expiry's accordion";
const A_CHART: &str = "Taji's chart's symbol button";
const LAYOUT_TAB: &str = "Taji's layout's tab";
/// The field a layout tab turns into when double-clicked; Escape does not close it.
const LAYOUT_NAME: &str = "Layout name input field";
const SEARCH: &str = "Search symbols";
const SEARCH_FOCUSED: &str = "the symbol search focused";
/// The chart toolbar's comparisons menu, its `Add symbol` entry, and a comparison's hover button.
const COMPARISONS_MENU: &str = "Comparisons Menu";
const REMOVE_COMPARISON: &str = "Delete comparison";
/// A watchlist row's hover menu button and its remove entry (measured live 2026-12-21).
const MORE_ROW_ACTIONS: &str = "More row actions";
const REMOVE_ROW: &str = "Remove";
const FUTURES_WIDGET: &str = "the watchlist widget on Taji's futures list";
const ROW_ADDED: &str = "the future's row in its widget";
/// A comparison's entry on the chart, which a hover shows its `Delete comparison` button for.
pub(crate) const COMPARED: &str = "the comparison's entry";
pub(crate) const ROW: &str = "the symbol's row";
pub(crate) const VISIBLE: &str = "a visible page";
pub(crate) const BOUND: &str = "a watchlist widget on its list";
pub(crate) const CHOOSER: &str = "a watchlist widget's list chooser";
const LIST_ITEM: &str = "the chooser's item for Taji's list";
const UNLINKED: &str = "Secondary Foreground";
/// The link menu's no-link entry.
const UNLINK: &str = "Secondary Foreground Unlinked";
const LINKS: &[&str] = &[
    UNLINKED, "Blue", "Orange", "Pink", "Purple", "Green", "Yellow",
];

const NO_BOX: &str = "a box for the control";
const MENU_TRIES: usize = 3;
const HIT_TRIES: usize = 20;
const HIT_GAP: Duration = Duration::from_millis(150);
const REREAD: Duration = Duration::from_millis(300);
/// The turns of the wheel an expiry is looked for in: SPY's 32 take six at most (read live 2026-12-22).
const SCROLLS: usize = 12;
/// How long a page has to draw its charts.
const DRAWN: Duration = Duration::from_secs(20);
/// Pixels past any chain's expiry list.
const LIST_END: f64 = 100_000.0;
/// The deepest a control's ancestors are walked.
const DEPTH: usize = 256;

#[derive(Clone)]
pub(crate) struct Node {
    /// The tree's node id.
    pub id: String,
    pub role: String,
    pub name: String,
    pub backend: i64,
    /// The tree's node ids from the root down to this node's parent.
    pub path: Vec<String>,
    /// Whether it has the page's focus.
    pub focused: bool,
    /// Whether it is a checkbox or radio that is on.
    pub checked: bool,
    /// Whether a container above it is a row, cell or list item ([`ROW_ROLES`]).
    pub in_row: bool,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Miss {
    NotThere(&'static str),
    /// The control named, still under something else after every hit test.
    Covered(String),
    Zoomed,
    Dialog,
    Refused,
    Cdp(CdpError),
}

impl From<CdpError> for Miss {
    fn from(e: CdpError) -> Self {
        Miss::Cdp(e)
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Key {
    Enter,
    Escape,
    SelectAll,
}

pub(crate) struct Page<'a> {
    pub cdp: &'a Cdp,
    pub session: &'a str,
}

/// `all`, a tree Chrome lists level by level, each node followed by what is under it, as the page reads.
fn in_tree_order(all: &[Value]) -> Vec<&Value> {
    let mut under: HashMap<Option<&str>, Vec<&Value>> = HashMap::new();
    for n in all.iter().rev() {
        under.entry(n["parentId"].as_str()).or_default().push(n);
    }
    let mut next = under.remove(&None).unwrap_or_default();
    let mut order = Vec::with_capacity(all.len());
    while let Some(n) = next.pop() {
        order.push(n);
        next.extend(under.remove(&n["nodeId"].as_str()).unwrap_or_default());
    }
    order
}

pub(crate) fn is_dialog(n: &Node) -> bool {
    matches!(n.role.as_str(), "dialog" | "alertdialog")
}

fn named<'n>(role: &'n str, name: &'n str) -> impl Fn(&Node) -> bool + 'n {
    move |n| n.role == role && n.name == name
}

/// Whether `name` reads as a symbol: a letter at least, so a price or strike (`190`, `-1.25`) never does.
fn ticker(name: &str) -> bool {
    (1..=16).contains(&name.len())
        && name.bytes().any(|b| b.is_ascii_uppercase())
        && name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || "./:^-".contains(c))
}

/// Each chart's (link, symbol) button pair, in tree order: a symbol button directly follows, among buttons, one
/// named for a link colour, and only in a chart's widget, so a watchlist's rows never count.
pub(crate) fn symbol_buttons(nodes: &[Node]) -> Vec<(&Node, &Node)> {
    let b: Vec<&Node> = nodes.iter().filter(|n| n.role == "button").collect();
    let links: Vec<&Node> = (b.iter().copied())
        .filter(|n| LINKS.contains(&n.name.as_str()))
        .collect();
    let marks: Vec<&Node> = b.iter().copied().filter(|n| marks_chart(n)).collect();
    b.windows(2)
        .filter(|w| LINKS.contains(&w[0].name.as_str()) && ticker(&w[1].name))
        .filter(|w| charted(w[0], &links, &marks))
        .map(|w| (w[0], w[1]))
        .collect()
}

/// Whether `n` is a button only a chart has: its interval, which Legend hides on a symbol it cannot draw
/// ([`unsupported`]), or its comparisons menu.
fn marks_chart(n: &Node) -> bool {
    n.role == "button" && [SELECT_INTERVAL, COMPARISONS_MENU].contains(&n.name.as_str())
}

/// Whether `link` heads a chart: the smallest subtree holding it and one of `marks` ([`marks_chart`]) holds no other
/// link button, so both are one widget's.
fn charted(link: &Node, links: &[&Node], marks: &[&Node]) -> bool {
    chart_scope(link, links, marks).is_some()
}

/// The containers of `link`'s chart widget: the smallest subtree holding it and one of `marks` that holds no other
/// link button.
fn chart_scope<'n>(link: &'n Node, links: &[&Node], marks: &[&Node]) -> Option<&'n [String]> {
    marks.iter().find_map(|i| {
        let shared = (link.path.iter().zip(&i.path))
            .take_while(|(a, b)| a == b)
            .count();
        let scope = &link.path[..shared];
        ((links.iter()).filter(|l| l.path.starts_with(scope)).count() == 1).then_some(scope)
    })
}

/// The containers of the one widget `marks` tell: the widest subtree holding exactly one node each mark picks, so a
/// widget whose header and body sit in sibling subtrees is whole; `None` unless exactly one node the first mark picks
/// has such a subtree.
fn widget_scope<'n>(nodes: &'n [Node], marks: &[&dyn Fn(&Node) -> bool]) -> Option<&'n [String]> {
    let once = |scope: &[String]| {
        (marks.iter()).all(|m| {
            (nodes.iter())
                .filter(|n| m(n) && n.path.starts_with(scope))
                .count()
                == 1
        })
    };
    let mut scopes = (nodes.iter()).filter(|n| marks[0](n)).filter_map(|a| {
        (0..=a.path.len())
            .map(|len| &a.path[..len])
            .find(|scope| once(scope))
    });
    let one = scopes.next()?;
    scopes.next().is_none().then_some(one)
}

/// The containers of the one option chain widget: one `Open filter menu` button, one `Settings` button and one link
/// button, so the widget's header, expiries and strikes control all sit inside and a neighbouring widget does not.
pub(crate) fn chain_scope(nodes: &[Node]) -> Option<&[String]> {
    widget_scope(
        nodes,
        &[
            &named("button", FILTER),
            &named("button", SETTINGS),
            &is_link,
        ],
    )
}

/// The containers of the one asset insights widget: its `Summary` and `Fundamentals` tabs and one link button, as a
/// lone widget's tabs alone would scope the whole page.
pub(crate) fn snapshot_scope(nodes: &[Node]) -> Option<&[String]> {
    widget_scope(
        nodes,
        &[
            &named("tab", SUMMARY),
            &named("tab", FUNDAMENTALS),
            &is_link,
        ],
    )
}

/// The containers of the one watchlist widget on Taji's futures list: the widest subtree holding its list chooser and
/// one `Add symbol` button, and no chart, chain or asset insights control, so its rows are inside and no other
/// widget's tickers are.
pub(crate) fn futures_scope(nodes: &[Node]) -> Option<&[String]> {
    let mut choosers = nodes.iter().filter(|n| named("button", FUTURES_LIST)(n));
    let chooser = choosers.next().filter(|_| choosers.next().is_none())?;
    let inside = |scope: &[String], pick: &dyn Fn(&Node) -> bool| {
        (nodes.iter())
            .filter(|n| pick(n) && n.path.starts_with(scope))
            .count()
    };
    let other = |n: &Node| marks_chart(n) || named("button", FILTER)(n) || named("tab", SUMMARY)(n);
    (0..=chooser.path.len())
        .map(|len| &chooser.path[..len])
        .find(|scope| {
            inside(scope, &named("button", ADD_SYMBOL)) == 1 && inside(scope, &other) == 0
        })
}

/// The symbol cell of the future `root` (`/MNQ`) in Taji's futures widget: a `gridcell` named for the root, alone
/// or before its description, or for a contract of it (`/MNQH27`).
fn future_row<'n>(nodes: &'n [Node], root: &str) -> Option<&'n Node> {
    let scope = futures_scope(nodes)?;
    (nodes.iter()).find(|n| {
        n.role == "gridcell"
            && n.path.starts_with(scope)
            && (shows(&n.name, root) || names(n, root))
    })
}

/// Each future root (`/MNQ`) drawn in Taji's futures widget mapped to the dated contract its `gridcell` shows
/// (`/MNQH27`): a continuous row in the widget subscribes `/MNQ:XCME{cfmc=category}` while showing its front
/// contract in the cell (measured live 2026-12-21).
pub(crate) fn future_fronts(nodes: &[Node]) -> BTreeMap<String, String> {
    let Some(scope) = futures_scope(nodes) else {
        return BTreeMap::new();
    };
    (nodes.iter())
        .filter(|n| n.role == "gridcell" && n.path.starts_with(scope))
        .filter_map(|n| {
            let bare = n.name.strip_prefix('/').filter(|b| is_dated_future(b))?;
            let root = future_root(bare)?;
            Some((format!("/{root}"), n.name.clone()))
        })
        .collect()
}

/// The symbol search's popup: the one `tooltip` holding an `All` button, so its class buttons are inside and a layout
/// tab or list chooser of a class's name is not. Its rows are inside too; its textbox is in a chart's own search, and
/// elsewhere on the page in a comparison's (measured live 2026-12-22).
fn search_popup(nodes: &[Node]) -> Option<&Node> {
    let mut popups = (nodes.iter()).filter(|t| {
        t.role == "tooltip"
            && (nodes.iter()).any(|n| named("button", ALL)(n) && n.path.contains(&t.id))
    });
    popups.next().filter(|_| popups.next().is_none())
}

fn in_popup(n: &Node, nodes: &[Node]) -> bool {
    search_popup(nodes).is_some_and(|popup| n.path.contains(&popup.id))
}

/// The page's one `Search symbols` textbox, while the search popup is open.
fn search_field(nodes: &[Node]) -> Option<&Node> {
    let mut fields = nodes.iter().filter(|n| named("textbox", SEARCH)(n));
    let field = fields.next().filter(|_| fields.next().is_none())?;
    search_popup(nodes).map(|_| field)
}

/// The search popup's class button `class`.
fn class_button<'n>(nodes: &'n [Node], class: &str) -> Option<&'n Node> {
    (nodes.iter()).find(|n| named("button", class)(n) && in_popup(n, nodes))
}

fn is_link(n: &Node) -> bool {
    n.role == "button" && LINKS.contains(&n.name.as_str())
}

/// The date a chain's expiry accordion named `name` reads, `<n>D <Ddd> <Mmm> <d>`, then `, <yyyy>`, IV or earnings
/// text: its weekday, month and day, and its year where shown.
fn expiry_reads(name: &str) -> Option<(Weekday, Month, u32, Option<i32>)> {
    let (n, rest) = name.split_once("D ")?;
    let mut w = rest.splitn(4, ' ');
    let (day, month, date) = (w.next()?, w.next()?, w.next()?);
    let (date, year) = match date.strip_suffix(',') {
        Some(date) => (
            date,
            w.next().and_then(|r| r.split(' ').next()?.parse().ok()),
        ),
        None => (date, None),
    };
    let named = |s: &str| s.len() == 3 && s.starts_with(|c: char| c.is_ascii_uppercase());
    let shaped = !n.is_empty()
        && n.bytes().all(|b| b.is_ascii_digit())
        && named(day)
        && named(month)
        && (1..=2).contains(&date.len())
        && date.bytes().all(|b| b.is_ascii_digit());
    if !shaped {
        return None;
    }
    Some((
        day.parse().ok()?,
        month.parse().ok()?,
        date.parse().ok()?,
        year,
    ))
}

/// Whether `name` reads as a chain's expiry accordion.
fn expiry(name: &str) -> bool {
    expiry_reads(name).is_some()
}

/// Whether the expiry accordion named `name` is `date`'s.
fn expiry_on(name: &str, date: NaiveDate) -> bool {
    expiry_reads(name).is_some_and(|(day, month, d, year)| {
        day == date.weekday()
            && month.number_from_month() == date.month()
            && d == date.day()
            && year.is_none_or(|y| y == date.year())
    })
}

/// Whether `n` is inside the one chain widget.
fn in_chain(n: &Node, nodes: &[Node]) -> bool {
    chain_scope(nodes).is_some_and(|scope| n.path.starts_with(scope))
}

/// The chain's own symbol button.
fn chain_symbol(nodes: &[Node]) -> Option<&Node> {
    symbol_in(nodes, chain_scope(nodes)?)
}

/// The open expiry's accordion: the one whose next named node in the chain is a row's `gridcell`, as a collapsed
/// one's is the next accordion; no node tells it expanded. A `StaticText` is skipped: each accordion holds its own.
fn open_expiry(nodes: &[Node]) -> Option<&Node> {
    let scope = chain_scope(nodes)?;
    let named: Vec<&Node> = (nodes.iter())
        .filter(|n| n.path.starts_with(scope) && !n.name.is_empty() && n.role != "StaticText")
        .collect();
    (named.windows(2))
        .find(|w| w[0].role == "button" && expiry(&w[0].name) && w[1].role == "gridcell")
        .map(|w| w[0])
}

/// The chain's expiry accordions the page draws, in tree order.
fn expiries(nodes: &[Node]) -> Vec<&Node> {
    let Some(scope) = chain_scope(nodes) else {
        return Vec::new();
    };
    (nodes.iter())
        .filter(|n| n.role == "button" && n.path.starts_with(scope) && expiry(&n.name))
        .collect()
}

/// The one link button inside `scope`.
fn link_in<'n>(nodes: &'n [Node], scope: &[String]) -> Option<&'n Node> {
    let mut links = (nodes.iter()).filter(|n| is_link(n) && n.path.starts_with(scope));
    let one = links.next()?;
    links.next().is_none().then_some(one)
}

fn chain_link(nodes: &[Node]) -> Option<&Node> {
    link_in(nodes, chain_scope(nodes)?)
}

fn snapshot_link(nodes: &[Node]) -> Option<&Node> {
    link_in(nodes, snapshot_scope(nodes)?)
}

/// A widget's own symbol button inside `scope`: the ticker-named button right after its link button. Its name is no
/// mark, as a watchlist's row or another widget's symbol can read the same.
fn symbol_in<'n>(nodes: &'n [Node], scope: &[String]) -> Option<&'n Node> {
    let b: Vec<&Node> = (nodes.iter())
        .filter(|n| n.role == "button" && n.path.starts_with(scope))
        .collect();
    (b.windows(2))
        .find(|w| is_link(w[0]) && ticker(&w[1].name))
        .map(|w| w[1])
}

fn snapshot_symbol(nodes: &[Node]) -> Option<&Node> {
    symbol_in(nodes, snapshot_scope(nodes)?)
}

/// Chart `chart`'s link button, in tree order.
fn chart_link(nodes: &[Node], chart: usize) -> Option<&Node> {
    symbol_button(nodes, chart).ok().map(|(link, _)| link)
}

/// The containers of chart `chart`'s widget: the widest holding its link button and no other.
fn chart_widget(nodes: &[Node], chart: usize) -> Option<&[String]> {
    let (link, _) = symbol_button(nodes, chart).ok()?;
    (0..=link.path.len())
        .map(|len| &link.path[..len])
        .find(|scope| {
            (nodes.iter())
                .filter(|n| is_link(n) && n.path.starts_with(scope))
                .count()
                == 1
        })
}

/// Whether chart `chart` says it cannot draw its symbol (`ETC charts aren’t supported on Robinhood Legend.`, seen live
/// 2026-12-21).
pub(crate) fn unsupported(nodes: &[Node], chart: usize) -> bool {
    chart_widget(nodes, chart).is_some_and(|widget| {
        (nodes.iter()).any(|n| {
            n.role == "StaticText"
                && n.name.contains("supported on Robinhood Legend")
                && n.path.starts_with(widget)
        })
    })
}

/// Whether the one chain widget's expiries read their implied volatility and expected move.
pub(crate) fn shows_iv(ns: &[Node]) -> bool {
    (ns.iter()).any(|n| expiry(&n.name) && n.name.contains("% (") && in_chain(n, ns))
}

/// Whether the one chain widget shows a link colour other than unlinked.
pub(crate) fn chain_linked(nodes: &[Node]) -> bool {
    chain_link(nodes).is_some_and(|l| l.name != UNLINKED)
}

/// Whether the one asset insights widget shows a link colour other than unlinked.
pub(crate) fn snapshot_linked(nodes: &[Node]) -> bool {
    snapshot_link(nodes).is_some_and(|l| l.name != UNLINKED)
}

/// Whether a watchlist widget on the page shows the list named `list`: its chooser ([`choosers`]) reads the name.
pub(crate) fn shows_list(nodes: &[Node], list: &str) -> bool {
    choosers(nodes).iter().any(|n| n.name == list)
}

/// The buttons that may be a watchlist widget's list chooser: each shares a container with an `Add symbol` button
/// that holds no chart and is in no row or cell, so a layout tab, a chart's own buttons or a row's never count. None
/// unless the tree holds a chart.
fn choosers(nodes: &[Node]) -> Vec<&Node> {
    let b: Vec<&Node> = nodes.iter().filter(|n| n.role == "button").collect();
    let links: Vec<&Node> = (b.iter().copied())
        .filter(|n| LINKS.contains(&n.name.as_str()))
        .collect();
    let marks: Vec<&Node> = b.iter().copied().filter(|n| marks_chart(n)).collect();
    let charts: Vec<&[String]> = (symbol_buttons(nodes).into_iter())
        .filter_map(|(link, _)| chart_scope(link, &links, &marks))
        .collect();
    if charts.is_empty() {
        return Vec::new();
    }
    let adds: Vec<&Node> = (b.iter().copied())
        .filter(|n| n.name == ADD_SYMBOL)
        .collect();
    (b.into_iter())
        .filter(|n| n.name != ADD_SYMBOL && !n.in_row)
        .filter(|n| {
            adds.iter().any(|a| {
                let shared = (n.path.iter().zip(&a.path))
                    .take_while(|(x, y)| x == y)
                    .count();
                !(charts.iter()).any(|chart| chart.starts_with(&n.path[..shared]))
            })
        })
        .collect()
}

/// Whether the chooser `n` ([`choosers`]) is named for a list on the account (`lists`), never a ticker (a row), a link
/// colour, a control Taji presses or a never word.
fn names_a_list(n: &Node, lists: &[String]) -> bool {
    lists.contains(&n.name)
        && !never(n)
        && !ticker(&n.name)
        && !LINKS.contains(&n.name.as_str())
        && !BUTTONS.contains(&n.name.as_str())
}

/// The list chooser of a watchlist widget that fell off `list` (to the person's newest list): a chooser named for
/// another list on the account ([`names_a_list`]), not Taji's futures list; the first of those so named, or, for Taji's
/// other list, one of exactly two choosers, the other its own widget's. `None` unless exactly one such name.
pub(crate) fn fallen<'n>(nodes: &'n [Node], list: &str, lists: &[String]) -> Option<&'n Node> {
    let all = choosers(nodes);
    let named = |name: &str| all.iter().filter(|n| n.name == name).count();
    let mut choosers = (all.iter().copied()).filter(|n| {
        n.name != list
            && n.name != FUTURES_LIST
            && names_a_list(n, lists)
            && (!NAMES.contains(&n.name.as_str()) || named(&n.name) == 2)
    });
    let first = choosers.next()?;
    choosers.all(|n| n.name == first.name).then_some(first)
}

fn never(n: &Node) -> bool {
    never_name(&n.name)
}

fn never_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    // A chart comparison's own `Delete comparison`: the sole exception to the blanket `delete` word (O4).
    if lower == REMOVE_COMPARISON.to_lowercase() {
        return false;
    }
    NEVER.iter().any(|w| lower.contains(w))
}

/// Whether `n` may be clicked: on the closed list and off the never list.
pub(crate) fn clickable(n: &Node, nodes: &[Node]) -> bool {
    clickable_with(n, nodes, &[])
}

/// As [`clickable`], `lists` the account's list names, which put a watchlist widget's list chooser named for one on
/// the closed list ([`names_a_list`]).
fn clickable_with(n: &Node, nodes: &[Node], lists: &[String]) -> bool {
    if never(n) {
        return false;
    }
    match n.role.as_str() {
        "button" => {
            BUTTONS.contains(&n.name.as_str())
                || (names_a_list(n, lists)
                    && choosers(nodes).iter().any(|c| c.backend == n.backend))
                || symbol_buttons(nodes)
                    .iter()
                    .any(|(_, s)| s.backend == n.backend)
                || (symbol_buttons(nodes).iter()).any(|(link, _)| link.backend == n.backend)
                || n.name == UNLINK
                || (snapshot_link(nodes)
                    .into_iter()
                    .chain(snapshot_symbol(nodes)))
                .any(|s| s.backend == n.backend)
                || ((n.name == FILTER
                    || n.name == SETTINGS
                    || expiry(&n.name)
                    || (chain_link(nodes).into_iter().chain(chain_symbol(nodes)))
                        .any(|c| c.backend == n.backend))
                    && in_chain(n, nodes))
                || (n.name == DONE && strikes_open(nodes))
                || (CLASSES.contains(&n.name.as_str()) && in_popup(n, nodes))
                || ((n.name == ADD_SYMBOL || n.name == MORE_ROW_ACTIONS)
                    && futures_scope(nodes).is_some_and(|scope| n.path.starts_with(scope)))
        }
        // `Add symbol` as a menu entry; as a button, in Taji's futures widget alone (above): another watchlist
        // widget's adds to its list.
        "menuitem" => {
            n.name == UNLINK
                || n.name == ADD_WATCHLIST
                || n.name == ADD_CHAIN
                || n.name == ADD_SYMBOL
                || n.name == REMOVE_ROW
        }
        "menuitemradio" => NAMES.contains(&n.name.as_str()) || n.name == FUTURES_LIST,
        "menuitemcheckbox" => n.name == SHOW_IV,
        "radio" => n.name == ALL && in_strikes(n, nodes),
        // Pressed for its focus alone.
        "textbox" => search_field(nodes).is_some_and(|f| f.backend == n.backend),
        _ => false,
    }
}

/// Whether `n` is inside the `Number of strikes` radio group.
fn in_strikes(n: &Node, nodes: &[Node]) -> bool {
    (nodes.iter()).any(|g| g.role == "radiogroup" && g.name == STRIKES && n.path.contains(&g.id))
}

/// Whether the chain's filter menu shows its `Number of strikes` group.
fn strikes_open(nodes: &[Node]) -> bool {
    nodes.iter().any(named("radiogroup", STRIKES))
}

/// Chart `chart`'s link and symbol buttons, the charts in tree order, unless the tree holds no such chart.
pub(crate) fn symbol_button(nodes: &[Node], chart: usize) -> Result<(&Node, &Node), Miss> {
    (symbol_buttons(nodes).get(chart).copied()).ok_or(Miss::NotThere(A_CHART))
}

/// Whether every chart the tree holds is unlinked, and it holds one.
pub(crate) fn unlinked(nodes: &[Node]) -> bool {
    let charts = symbol_buttons(nodes);
    !charts.is_empty() && charts.iter().all(|(link, _)| link.name == UNLINKED)
}

/// The third check before a steer of chart `chart`: there, unlinked, and no dialog.
pub(crate) fn check(nodes: &[Node], chart: usize) -> Result<(), Miss> {
    let (link, _) = symbol_button(nodes, chart)?;
    if link.name != UNLINKED {
        return Err(Miss::NotThere("an unlinked chart"));
    }
    if nodes.iter().any(is_dialog) {
        return Err(Miss::Dialog);
    }
    Ok(())
}

/// `(key, code, windowsVirtualKeyCode)` of a character that may be typed: never one that needs Shift.
fn key_for(c: char) -> Option<(String, String, i64)> {
    let (code, vk) = match c {
        'a'..='z' => (
            format!("Key{}", c.to_ascii_uppercase()),
            c.to_ascii_uppercase() as i64,
        ),
        '0'..='9' => (format!("Digit{c}"), c as i64),
        '/' => ("Slash".into(), 191),
        '.' => ("Period".into(), 190),
        ' ' => ("Space".into(), 32),
        _ => return None,
    };
    Some((c.to_string(), code, vk))
}

/// Whether a chart whose symbol button reads `shown` shows `want`: a pair's button reads its base (`BTC` of
/// `BTC/USD:CXBITS`); a future's its front contract (`/MESH27`: the root, a month code, two year digits), which shows
/// the root (`/MES`).
pub(crate) fn shows(shown: &str, want: &str) -> bool {
    if shown == want || shown == searched(want) {
        return true;
    }
    let Some(month) = shown.strip_prefix(want).filter(|_| want.starts_with('/')) else {
        return false;
    };
    let b = month.as_bytes();
    b.len() == 3 && b"FGHJKMNQUVXZ".contains(&b[0]) && b[1..].iter().all(u8::is_ascii_digit)
}

/// What Legend's search is typed and lists a symbol's row by: a pair's base (`BTC` of `BTC/USD:CXBITS`), else the
/// symbol (`AAPL`, `/MES`).
fn searched(sym: &str) -> &str {
    match sym.split_once('/') {
        Some((base, _)) if !base.is_empty() => base,
        _ => sym,
    }
}

/// What is typed into Legend's search for `sym`: [`searched`] in lower case, refused if any character needs a key
/// Taji does not send.
pub(crate) fn typed(sym: &str) -> Result<String, Miss> {
    let typed = searched(sym).to_ascii_lowercase();
    if typed.is_empty() || !typed.chars().all(|c| key_for(c).is_some()) {
        return Err(Miss::Refused);
    }
    Ok(typed)
}

/// The longest futures search typed: a root and a contract's month.
const QUERY_MAX: usize = 16;

/// What is typed into a chart's search for the futures search `word`: trimmed, lower case, 1 to [`QUERY_MAX`]
/// characters Taji sends as keys; `None` otherwise.
pub(crate) fn search_query(word: &str) -> Option<String> {
    let typed = word.trim().to_ascii_lowercase();
    ((1..=QUERY_MAX).contains(&typed.len()) && typed.chars().all(|c| key_for(c).is_some()))
        .then_some(typed)
}

/// The search class button that lists `sym`: a future's `/ROOT`, a pair's `BASE/QUOTE:VENUE`, else an equity.
fn class_of(sym: &str) -> &'static str {
    match sym.find('/') {
        Some(0) => FUTURES,
        Some(_) => CRYPTO,
        None => EQUITIES,
    }
}

impl Page<'_> {
    /// With the search typed, presses `sym`'s class button in the search popup ([`search_popup`]), then waits for
    /// exactly one row named `searched`, the same twice running, as refined results replace the first ones' row: a miss
    /// when none or several list, as a ticker can name an ETF and a pair.
    async fn lone_row(&self, sym: &str, searched: &str) -> Result<Node, Miss> {
        let class = class_of(sym);
        self.press_class(class).await?;
        let last = Cell::new(None);
        let settled = move |ns: &[Node]| {
            let mut rows = ns.iter().filter(|n| row_of(searched)(n));
            let one = (rows.next().map(|n| n.backend)).filter(|_| rows.next().is_none());
            one.is_some() && last.replace(one) == one
        };
        let ns = self.until(ROW, settled, Duration::from_secs(3)).await?;
        let row = (ns.iter())
            .find(|n| row_of(searched)(n))
            .ok_or(Miss::NotThere(ROW))?;
        // Its company may hold a never word (`BBY Best Buy`); its symbol may not be one, nor may another menu's item
        // that starts with the symbol (`AAPL Buy`) hold one.
        let symbol = searched.to_ascii_lowercase();
        if never(row) && (!in_popup(row, &ns) || NEVER.contains(&symbol.as_str())) {
            return Err(Miss::Refused);
        }
        Ok(row.clone())
    }

    async fn call(&self, m: Method, params: Value) -> Result<Value, Miss> {
        Ok(self.cdp.call(m, params, Some(self.session)).await?)
    }

    /// The tree's controls: nodes with a DOM node and one of the roles steering reads, each with its ancestors, in tree
    /// order ([`in_tree_order`]).
    pub(crate) async fn nodes(&self) -> Result<Vec<Node>, Miss> {
        let t = self
            .call(Method::AccessibilityGetFullAxTree, json!({}))
            .await?;
        let all = t["nodes"].as_array().map(Vec::as_slice).unwrap_or_default();
        let parent: HashMap<&str, &str> = (all.iter())
            .filter_map(|n| Some((n["nodeId"].as_str()?, n["parentId"].as_str()?)))
            .collect();
        let rows: HashSet<&str> = (all.iter())
            .filter(|n| (n["role"]["value"].as_str()).is_some_and(|r| ROW_ROLES.contains(&r)))
            .filter_map(|n| n["nodeId"].as_str())
            .collect();
        let path = |n: &Value| {
            let mut up = Vec::new();
            let mut at = n["nodeId"].as_str().and_then(|id| parent.get(id));
            while let Some(&p) = at.filter(|_| up.len() < DEPTH) {
                up.push(p.to_string());
                at = parent.get(p);
            }
            up.reverse();
            up
        };
        Ok((in_tree_order(all).into_iter())
            .filter(|n| n["ignored"] != true)
            .filter_map(|n| {
                let role = n["role"]["value"].as_str().filter(|r| ROLES.contains(r))?;
                let path = path(n);
                Some(Node {
                    in_row: path.iter().any(|p| rows.contains(p.as_str())),
                    id: n["nodeId"].as_str()?.to_string(),
                    role: role.to_string(),
                    name: n["name"]["value"].as_str().unwrap_or_default().to_string(),
                    backend: n["backendDOMNodeId"].as_i64()?,
                    path,
                    focused: (n["properties"].as_array().into_iter().flatten())
                        .any(|p| p["name"] == "focused" && p["value"]["value"] == true),
                    checked: (n["properties"].as_array().into_iter().flatten())
                        .any(|p| p["name"] == "checked" && p["value"]["value"] == "true"),
                })
            })
            .collect())
    }

    /// The DOM nodes under `backend`, each to its parent (`None` for `backend`).
    async fn subtree(&self, backend: i64) -> Result<HashMap<i64, Option<i64>>, Miss> {
        let d = self
            .call(
                Method::DomDescribeNode,
                json!({"backendNodeId": backend, "depth": -1}),
            )
            .await?;
        let mut ids = HashMap::new();
        let mut stack = vec![(&d["node"], None)];
        while let Some((x, up)) = stack.pop() {
            let id = x["backendNodeId"].as_i64();
            if let Some(id) = id {
                ids.insert(id, up);
            }
            let children = x["children"].as_array().into_iter().flatten();
            stack.extend(children.map(|c| (c, id.or(up))));
        }
        Ok(ids)
    }

    /// Whether the node `hit`, or one between it and the top of `inside` ([`Page::subtree`]), is named by a never word.
    /// Never an ancestor's name: Legend wraps a chart in a `button` named by all its text, `Auto-send` included.
    ///
    /// `row` is a symbol's own row, whose name may hold a never word while it still reads as it did when matched; none
    /// of its text may be one.
    async fn never_between(
        &self,
        hit: i64,
        inside: &HashMap<i64, Option<i64>>,
        row: Option<&Node>,
    ) -> Result<bool, Miss> {
        let mut chain = HashSet::new();
        let mut at = Some(hit);
        while let Some(id) = at {
            chain.insert(id);
            at = inside.get(&id).copied().flatten();
        }
        let t = self
            .call(Method::AccessibilityGetFullAxTree, json!({}))
            .await?;
        Ok((t["nodes"].as_array().into_iter().flatten()).any(|n| {
            let Some(id) = n["backendDOMNodeId"].as_i64() else {
                return false;
            };
            let name = n["name"]["value"].as_str().unwrap_or_default();
            let role = &n["role"]["value"];
            match row {
                Some(r) if id == r.backend && *role == r.role && name == r.name => false,
                Some(_) if role == "StaticText" || role == "InlineTextBox" => {
                    inside.contains_key(&id) && NEVER.contains(&name.trim().to_lowercase().as_str())
                }
                _ => chain.contains(&id) && never_name(name),
            }
        }))
    }

    /// Whether `hit` is inside a node of the tree whose role is `tooltip`.
    async fn in_tooltip(&self, hit: i64) -> Result<bool, Miss> {
        let t = self
            .call(Method::AccessibilityGetFullAxTree, json!({}))
            .await?;
        let tips: Vec<i64> = t["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|n| n["role"]["value"] == "tooltip")
            .filter_map(|n| n["backendDOMNodeId"].as_i64())
            .collect();
        for tip in tips {
            if self.subtree(tip).await?.contains_key(&hit) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Clicks `n` at its border quad's centre once a hit test there lands inside it; refuses an unlisted name
    /// before any call, and a zoomed or scaled page. A hover tooltip over it is moved off once, by the mouse to the
    /// viewport's bottom-right corner.
    pub(crate) async fn press(&self, n: &Node, nodes: &[Node]) -> Result<(), Miss> {
        self.click(n, clickable(n, nodes)).await
    }

    /// As [`Page::press`], `allowed` the caller's closed-list check.
    async fn click(&self, n: &Node, allowed: bool) -> Result<(), Miss> {
        if !allowed || never(n) {
            return Err(Miss::Refused);
        }
        self.clicks(n, false, &[1]).await
    }

    /// Clicks `row`, a search's one row for its symbol ([`Page::lone_row`]).
    async fn click_row(&self, row: &Node) -> Result<(), Miss> {
        self.clicks(row, true, &[1]).await
    }

    /// Double-clicks the layout tab `n`, which Legend turns into its name field: only a button named exactly `listed`,
    /// the name `get_legend_layouts` lists for Taji's layout, never one naming `Delete` (the tab's variant that holds
    /// its Delete layout button) or any never word. Refused before any call otherwise.
    async fn double_click_tab(&self, n: &Node, listed: &str) -> Result<(), Miss> {
        if n.role != "button"
            || listed.is_empty()
            || n.name != listed
            || n.name.contains("Delete")
            || never(n)
        {
            return Err(Miss::Refused);
        }
        self.clicks(n, false, &[1, 2]).await
    }

    /// The centre of `n`'s border quad (without a hit test, for hovering a `StaticText` `#text` node whose
    /// `DOM.getNodeForLocation` returns its enclosing element) and the page's visual viewport; a zoomed or scaled page
    /// is refused.
    async fn box_center(&self, n: &Node) -> Result<((f64, f64), Value), Miss> {
        let model = match self
            .call(Method::DomGetBoxModel, json!({"backendNodeId": n.backend}))
            .await
        {
            Ok(model) => model,
            // A control with no layout box (detached or collapsed) is a click miss, never window drift.
            Err(Miss::Cdp(CdpError::Protocol { code: -32000, .. })) => {
                log::debug!("robinhood: the {} {} has no box", n.role, n.name);
                return Err(Miss::NotThere(NO_BOX));
            }
            Err(e) => return Err(e),
        };
        let q: Vec<f64> = model["model"]["border"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_f64)
            .collect();
        if q.len() != 8 {
            return Err(Miss::NotThere(NO_BOX));
        }
        let mut m = self.call(Method::PageGetLayoutMetrics, json!({})).await?;
        let v = m["cssVisualViewport"].take();
        if v["scale"].as_f64() != Some(1.0) || v["zoom"].as_f64().is_some_and(|z| z != 1.0) {
            return Err(Miss::Zoomed);
        }
        Ok((((q[0] + q[2]) / 2.0, (q[1] + q[3] + q[5] + q[7]) / 4.0), v))
    }

    /// The DOM node at `(x, y)` of the visual viewport `v`.
    async fn node_at(&self, (x, y): (f64, f64), v: &Value) -> Result<Option<i64>, Miss> {
        let hit = self
            .call(
                Method::DomGetNodeForLocation,
                json!({
                    "x": (x + v["pageX"].as_f64().unwrap_or(0.0)).round() as i64,
                    "y": (y + v["pageY"].as_f64().unwrap_or(0.0)).round() as i64,
                    "includeUserAgentShadowDOM": false,
                    "ignorePointerEventsNone": false,
                }),
            )
            .await
            .map_err(|e| match e {
                // No node at the point (covered, scrolled off) is a click miss, never window drift.
                Miss::Cdp(CdpError::Protocol { code: -32000, .. }) => {
                    Miss::NotThere("a hit target for the control")
                }
                e => e,
            })?;
        Ok(hit["backendNodeId"].as_i64())
    }

    /// The centre of the first of `rows` a click would land on.
    async fn first_reached(&self, rows: &[&Node]) -> Result<(f64, f64), Miss> {
        for n in rows {
            let hit = async {
                let (at, v) = self.box_center(n).await?;
                Ok((at, self.node_at(at, &v).await?))
            };
            match hit.await {
                Ok((at, Some(hit))) if self.subtree(n.backend).await?.contains_key(&hit) => {
                    return Ok(at);
                }
                Ok(_) | Err(Miss::NotThere(_)) => {}
                Err(m) => return Err(m),
            }
        }
        Err(Miss::NotThere(EXPIRY))
    }

    /// The mouse wheel turned `by` pixels at `at`, then the time the page takes to draw what came into view.
    async fn wheel(&self, (x, y): (f64, f64), by: f64) -> Result<(), Miss> {
        self.call(
            Method::InputDispatchMouseEvent,
            json!({"type": "mouseWheel", "x": x, "y": y, "deltaX": 0, "deltaY": by}),
        )
        .await?;
        sleep(REREAD).await;
        Ok(())
    }

    /// The centre of `n`'s border quad once a hit test there lands inside it; a zoomed or scaled page is refused, and
    /// a hit on or under a node a never word names, `row` as in [`Page::never_between`]. A hover tooltip over it is
    /// moved off once, by the mouse to the viewport's bottom-right corner.
    async fn aim(&self, n: &Node, row: bool) -> Result<(f64, f64), Miss> {
        let mut at = None;
        let mut moved = false;
        for i in 0..HIT_TRIES {
            if i > 0 {
                sleep(HIT_GAP).await;
            }
            let ((x, y), v) = self.box_center(n).await?;
            let inside = self.subtree(n.backend).await?;
            let hit = self.node_at((x, y), &v).await?;
            if let Some(h) = hit.filter(|h| inside.contains_key(h)) {
                let row = row.then_some(n);
                if self.never_between(h, &inside, row).await? {
                    return Err(Miss::Refused);
                }
                at = Some((x, y));
                break;
            }
            if !moved
                && let (Some(h), Some(w), Some(ht)) =
                    (hit, v["clientWidth"].as_f64(), v["clientHeight"].as_f64())
                && self.in_tooltip(h).await?
            {
                moved = true;
                self.call(
                    Method::InputDispatchMouseEvent,
                    json!({"type": "mouseMoved", "x": w - 1.0, "y": ht - 1.0}),
                )
                .await?;
            }
        }
        at.ok_or_else(|| Miss::Covered(n.name.clone()))
    }

    /// The mouse moved to where `n` is aimed at ([`Page::aim`], `row` its), then pressed and released once per `counts`
    /// entry, as its `clickCount`, where it is aimed at again: what covered or moved `n` since the hover takes no press.
    async fn clicks(&self, n: &Node, row: bool, counts: &[i64]) -> Result<(), Miss> {
        let (x, y) = self.aim(n, row).await?;
        self.call(
            Method::InputDispatchMouseEvent,
            json!({"type": "mouseMoved", "x": x, "y": y}),
        )
        .await?;
        sleep(Duration::from_millis(100)).await;
        let (x, y) = self.aim(n, row).await?;
        for &count in counts {
            self.call(
                Method::InputDispatchMouseEvent,
                json!({"type": "mousePressed", "x": x, "y": y, "button": "left", "buttons": 1, "clickCount": count}),
            )
            .await?;
            sleep(Duration::from_millis(80)).await;
            self.call(
                Method::InputDispatchMouseEvent,
                json!({"type": "mouseReleased", "x": x, "y": y, "button": "left", "buttons": 0, "clickCount": count}),
            )
            .await?;
        }
        Ok(())
    }

    async fn stroke(&self, down: Value, up: Value) -> Result<(), Miss> {
        self.call(Method::InputDispatchKeyEvent, down).await?;
        sleep(Duration::from_millis(60)).await;
        self.call(Method::InputDispatchKeyEvent, up).await?;
        sleep(Duration::from_millis(120)).await;
        Ok(())
    }

    pub(crate) async fn key(&self, k: Key) -> Result<(), Miss> {
        let (key, code, vk) = match k {
            Key::Enter => ("Enter", "Enter", 13),
            Key::Escape => ("Escape", "Escape", 27),
            Key::SelectAll => ("a", "KeyA", 65),
        };
        let up = json!({"type": "keyUp", "key": key, "code": code, "windowsVirtualKeyCode": vk, "modifiers": 0});
        let mut down = up.clone();
        match k {
            Key::Enter => {
                down["type"] = json!("keyDown");
                down["text"] = json!("\r");
                down["unmodifiedText"] = json!("\r");
            }
            Key::Escape => down["type"] = json!("rawKeyDown"),
            Key::SelectAll => {
                down["type"] = json!("rawKeyDown");
                down["modifiers"] = json!(if cfg!(target_os = "macos") { 4 } else { 2 });
                down["commands"] = json!(["selectAll"]);
            }
        }
        self.stroke(down, up).await
    }

    /// Types `text` a character at a time; refuses, before any call, a character outside lowercase letters,
    /// digits, `/`, `.` and space.
    pub(crate) async fn type_text(&self, text: &str) -> Result<(), Miss> {
        let keys = text.chars().map(key_for).collect::<Option<Vec<_>>>();
        for (key, code, vk) in keys.ok_or(Miss::Refused)? {
            let up = json!({"type": "keyUp", "key": key, "code": code, "windowsVirtualKeyCode": vk, "modifiers": 0});
            let mut down = up.clone();
            down["type"] = json!("keyDown");
            down["text"] = json!(key);
            down["unmodifiedText"] = json!(key);
            self.stroke(down, up).await?;
        }
        Ok(())
    }

    /// `text` put in the focused field as text, no key pressed; refuses, before any call, anything but letters,
    /// digits and spaces.
    pub(crate) async fn insert_text(&self, text: &str) -> Result<(), Miss> {
        if !super::cdp::text_ok(text) {
            return Err(Miss::Refused);
        }
        self.call(Method::InputInsertText, json!({"text": text}))
            .await
            .map(drop)
    }

    pub(crate) async fn escape(&self) -> Result<(), Miss> {
        self.key(Key::Escape).await
    }

    /// Re-reads the tree every 300 ms until `pick` names a node: `Dialog` if one shows while it does not,
    /// `NotThere(what)` after `within`.
    pub(crate) async fn wait_for(
        &self,
        what: &'static str,
        pick: impl Fn(&Node) -> bool,
        within: Duration,
    ) -> Result<(Node, Vec<Node>), Miss> {
        let nodes = self.until(what, |ns| ns.iter().any(&pick), within).await?;
        let n = nodes
            .iter()
            .find(|n| pick(n))
            .cloned()
            .ok_or(Miss::NotThere(what))?;
        Ok((n, nodes))
    }

    /// As [`Page::wait_for`], the one button named `name`: refused, with a warn, when another shares its name, as
    /// Taji cannot tell which is its own.
    async fn wait_for_one(
        &self,
        what: &'static str,
        name: &str,
        within: Duration,
    ) -> Result<(Node, Vec<Node>), Miss> {
        self.wait_for_unique(what, "button", name, within).await
    }

    /// As [`Page::wait_for`], the one `role` control named `name`: refused, with a warn, when another shares its name.
    async fn wait_for_unique(
        &self,
        what: &'static str,
        role: &str,
        name: &str,
        within: Duration,
    ) -> Result<(Node, Vec<Node>), Miss> {
        let (n, ns) = self.wait_for(what, named(role, name), within).await?;
        if ns.iter().filter(|m| named(role, name)(m)).count() > 1 {
            log::warn!("robinhood: several {role}s read as {what}; none is clicked");
            return Err(Miss::Refused);
        }
        Ok((n, ns))
    }

    /// Presses the search popup's class button `class` once it shows.
    async fn press_class(&self, class: &'static str) -> Result<(), Miss> {
        let shown = |ns: &[Node]| class_button(ns, class).is_some();
        let ns = self.until(class, shown, Duration::from_secs(3)).await?;
        let button = class_button(&ns, class).ok_or(Miss::NotThere(class))?;
        self.press(button, &ns).await
    }

    /// The search popup's textbox focused, pressed once if it is not: a miss when it still is not, so no key reaches
    /// another field.
    async fn focus_search(&self) -> Result<(), Miss> {
        let shown = |ns: &[Node]| search_field(ns).is_some();
        let ns = self.until(SEARCH, shown, Duration::from_secs(3)).await?;
        let field = search_field(&ns).ok_or(Miss::NotThere(SEARCH))?;
        if field.focused {
            return Ok(());
        }
        self.press(field, &ns).await?;
        let ns = self.nodes().await?;
        (search_field(&ns).is_some_and(|f| f.focused))
            .then_some(())
            .ok_or(Miss::NotThere(SEARCH_FOCUSED))
    }

    /// The tree, reread until `done` holds of it, a dialog opens or `within` passes.
    async fn until(
        &self,
        what: &'static str,
        done: impl Fn(&[Node]) -> bool,
        within: Duration,
    ) -> Result<Vec<Node>, Miss> {
        let end = Instant::now() + within;
        loop {
            let nodes = self.nodes().await?;
            if done(&nodes) {
                return Ok(nodes);
            }
            if nodes.iter().any(is_dialog) {
                return Err(Miss::Dialog);
            }
            if Instant::now() >= end {
                return Err(Miss::NotThere(what));
            }
            sleep(REREAD).await;
        }
    }

    /// Runs `f`, pressing Escape if it misses: the step after a click.
    async fn or_escape<T>(&self, f: impl Future<Output = Result<T, Miss>>) -> Result<T, Miss> {
        let r = f.await;
        if r.is_err() {
            let _ = self.escape().await;
        }
        r
    }

    /// Presses `n`, then waits for the next control, escaping if it does not show.
    async fn press_to(
        &self,
        n: &Node,
        nodes: &[Node],
        what: &'static str,
        pick: impl Fn(&Node) -> bool,
        within: Duration,
    ) -> Result<(Node, Vec<Node>), Miss> {
        self.press(n, nodes).await?;
        self.or_escape(self.wait_for(what, pick, within)).await
    }

    /// The page once a layout has drawn: a chart's symbol button, or `Add chart` in an empty layout. A layout
    /// navigated to draws its charts after its URL changes.
    pub(crate) async fn settled(&self) -> Result<Vec<Node>, Miss> {
        let add = named("button", ADD_CHART);
        self.until(
            "a chart or Add chart",
            |ns| !symbol_buttons(ns).is_empty() || ns.iter().any(&add),
            DRAWN,
        )
        .await
    }

    /// The tree once Taji's chart `chart` is drawn and each chart there is unlinked: a reload draws none for a moment
    /// while its candles already stream, and a new chart can come up in a link colour (an added one joins `Green`).
    pub(crate) async fn unlinked(&self, chart: usize) -> Result<Vec<Node>, Miss> {
        let drawn = |ns: &[Node]| symbol_button(ns, chart).is_ok();
        let mut ns = self.until(A_CHART, drawn, DRAWN).await?;
        for chart in 0..symbol_buttons(&ns).len() {
            let link = |ns: &[Node]| chart_link(ns, chart).cloned();
            ns = self.unlink(ns, &link, A_CHART, "an unlinked chart").await?;
        }
        Ok(ns)
    }

    /// The tree once the widget whose link button `link` finds is unlinked, `ns` the tree now (`what` the miss when
    /// none is found, `done` when it stays linked): linked, it would move, and be moved by, the user's widgets of its
    /// colour. Its link button, then `Secondary Foreground Unlinked`, done once the button reads `Secondary Foreground`.
    async fn unlink(
        &self,
        ns: Vec<Node>,
        link: &(dyn Fn(&[Node]) -> Option<Node> + Sync),
        what: &'static str,
        done: &'static str,
    ) -> Result<Vec<Node>, Miss> {
        let l = link(&ns).ok_or(Miss::NotThere(what))?;
        if l.name == UNLINKED {
            return Ok(ns);
        }
        let unlink =
            |n: &Node| n.name == UNLINK && matches!(n.role.as_str(), "button" | "menuitem");
        let (item, ns) = self
            .press_to(&l, &ns, UNLINK, unlink, Duration::from_secs(3))
            .await?;
        self.press(&item, &ns).await?;
        self.or_escape(self.until(
            done,
            |ns| link(ns).is_some_and(|l| l.name == UNLINKED),
            Duration::from_secs(3),
        ))
        .await
    }

    /// Opens Add Widgets and presses its `entry`; the tree Add Widgets was found in.
    async fn add_widget(&self, entry: &'static str) -> Result<Vec<Node>, Miss> {
        let (add, before) = self
            .wait_for(
                ADD_WIDGETS,
                named("button", ADD_WIDGETS),
                Duration::from_secs(10),
            )
            .await?;
        let pick = |n: &Node| n.name == entry && matches!(n.role.as_str(), "button" | "menuitem");
        let (item, ns) = self
            .press_to(&add, &before, entry, pick, Duration::from_secs(8))
            .await?;
        self.press(&item, &ns).await?;
        Ok(before)
    }

    /// Opens the preset layouts and presses `Start from scratch`; the caller reads the new layout's id.
    pub(crate) async fn begin_layout(&self) -> Result<(), Miss> {
        let (open, ns) = self
            .wait_for(
                OPEN_PRESETS,
                named("button", OPEN_PRESETS),
                Duration::from_secs(20),
            )
            .await?;
        let (scratch, ns) = self
            .press_to(
                &open,
                &ns,
                START_FROM_SCRATCH,
                named("button", START_FROM_SCRATCH),
                Duration::from_secs(8),
            )
            .await?;
        self.press(&scratch, &ns).await
    }

    /// Adds a chart to a layout holding widgets through Add Widgets, done once one more chart draws; the
    /// caller unlinks it and sets its interval through the MCP. Escape and a miss otherwise.
    pub(crate) async fn add_another_chart(&self) -> Result<(), Miss> {
        let before = symbol_buttons(&self.add_widget(ADD_CHART).await?).len();
        let more = |ns: &[Node]| symbol_buttons(ns).len() > before;
        self.or_escape(self.until(ADD_CHART, more, Duration::from_secs(10)))
            .await
            .map(drop)
    }

    /// Adds a chart to the empty layout in front, done once it draws; the caller sets its interval through the MCP.
    pub(crate) async fn add_chart(&self) -> Result<(), Miss> {
        let (add, ns) = self
            .wait_for(
                ADD_CHART,
                named("button", ADD_CHART),
                Duration::from_secs(10),
            )
            .await?;
        self.press_to(
            &add,
            &ns,
            SELECT_INTERVAL,
            named("button", SELECT_INTERVAL),
            Duration::from_secs(8),
        )
        .await
        .map(drop)
    }

    /// Renames the layout in front from `from`, the name `get_legend_layouts` lists for it, `to`: its tab double-clicked
    /// ([`Page::double_click_tab`]) opens the name field, which takes all-selected, `to` put in as text (no key, so no
    /// Shift) and Enter; done once a tab reads `to`. Escape does not close that field, so a miss sends none.
    pub(crate) async fn rename_layout(&self, from: &str, to: &str) -> Result<(), Miss> {
        let (tab, _) = self
            .wait_for_one(LAYOUT_TAB, from, Duration::from_secs(3))
            .await?;
        self.double_click_tab(&tab, from).await?;
        // Focused, or SelectAll, the text and Enter would go to whatever else holds focus.
        self.wait_for(
            LAYOUT_NAME,
            |n| n.focused && named("textbox", LAYOUT_NAME)(n),
            Duration::from_secs(3),
        )
        .await?;
        self.key(Key::SelectAll).await?;
        self.insert_text(to).await?;
        self.key(Key::Enter).await?;
        let glyph = format!("{to} Layout Glyph");
        self.until(
            "a tab named for the layout",
            |ns| {
                ns.iter()
                    .any(|n| n.role == "button" && (n.name == to || n.name.starts_with(&glyph)))
            },
            Duration::from_secs(5),
        )
        .await
        .map(drop)
    }

    /// Adds a watchlist widget through Add Widgets, done once a button names `list` more often than before: the new
    /// widget opens on the account's newest list, so the caller makes `list` just before; one it adopted is not
    /// the newest, and [`BOUND`] missed leaves the widget on another list. Escape and a miss otherwise.
    pub(crate) async fn add_watchlist(&self, list: &str) -> Result<(), Miss> {
        let shown = |ns: &[Node]| {
            (ns.iter())
                .filter(|n| n.role == "button" && n.name == list)
                .count()
        };
        let before = shown(&self.add_widget(ADD_WATCHLIST).await?);
        self.or_escape(self.until(BOUND, |ns| shown(ns) > before, Duration::from_secs(10)))
            .await
            .map(drop)
    }

    /// Adds Taji's option chain through Add Widgets, done once one chain widget shows ([`chain_scope`]) and is set
    /// ([`Page::set_chain`]). Escape and a miss otherwise.
    pub(crate) async fn add_chain(&self) -> Result<(), Miss> {
        self.add_widget(ADD_CHAIN).await?;
        let ns = (self.or_escape(self.until(
            CHAIN,
            |ns| chain_scope(ns).is_some(),
            Duration::from_secs(10),
        )))
        .await?;
        self.set_chain(ns).await
    }

    /// The one chain widget unlinked ([`Page::chain_unlinked`]) and, unless an expiry already reads an IV
    /// ([`shows_iv`]), its strikes set to All (the filter, the `All` radio in `Number of strikes`, `Done`) and its IV
    /// shown (its `Settings`, then `Show IV and expected move` where that is off). Escape and a miss otherwise.
    pub(crate) async fn set_chain(&self, ns: Vec<Node>) -> Result<(), Miss> {
        let ns = self.chain_unlinked(ns).await?;
        if shows_iv(&ns) {
            return Ok(());
        }

        let filter = (ns
            .iter()
            .find(|n| n.name == FILTER && in_chain(n, &ns))
            .cloned())
        .ok_or(Miss::NotThere(CHAIN))?;
        let all = |ns: &[Node]| {
            (ns.iter())
                .find(|n| n.role == "radio" && n.name == ALL && in_strikes(n, ns))
                .cloned()
        };
        self.press(&filter, &ns).await?;
        let ns =
            (self.or_escape(self.until(STRIKES, |ns| all(ns).is_some(), Duration::from_secs(3))))
                .await?;
        let radio = all(&ns).ok_or(Miss::NotThere(STRIKES))?;
        self.or_escape(self.press(&radio, &ns)).await?;
        let (done, ns) =
            (self.or_escape(self.wait_for_one(DONE, DONE, Duration::from_secs(3)))).await?;
        self.or_escape(self.press(&done, &ns)).await?;
        let ns = (self.or_escape(self.until(
            "the strikes filter closed",
            |ns| !strikes_open(ns),
            Duration::from_secs(3),
        )))
        .await?;

        let settings = (ns
            .iter()
            .find(|n| n.name == SETTINGS && in_chain(n, &ns))
            .cloned())
        .ok_or(Miss::NotThere(CHAIN))?;
        let (toggle, ns) = self
            .press_to(
                &settings,
                &ns,
                SHOW_IV,
                named("menuitemcheckbox", SHOW_IV),
                Duration::from_secs(3),
            )
            .await?;
        if toggle.checked {
            return self.escape().await;
        }
        self.or_escape(self.press(&toggle, &ns)).await?;
        let ns = (self.or_escape(self.until(
            "an expiry showing its IV",
            shows_iv,
            Duration::from_secs(5),
        )))
        .await?;
        if ns.iter().any(named("menuitemcheckbox", SHOW_IV)) {
            self.escape().await?;
        }
        Ok(())
    }

    /// The tree once the one chain widget is unlinked, `ns` the tree now: a new chain joins a link group.
    pub(crate) async fn chain_unlinked(&self, ns: Vec<Node>) -> Result<Vec<Node>, Miss> {
        self.unlink(
            ns,
            &|ns| chain_link(ns).cloned(),
            CHAIN_LINK,
            "an unlinked chain",
        )
        .await
    }

    /// The tree once the one asset insights widget is unlinked, `ns` the tree now.
    pub(crate) async fn snapshot_unlinked(&self, ns: Vec<Node>) -> Result<Vec<Node>, Miss> {
        self.unlink(
            ns,
            &|ns| snapshot_link(ns).cloned(),
            SNAPSHOT_LINK,
            SNAPSHOT_UNLINKED,
        )
        .await
    }

    /// Adds Taji's asset insights widget through Add Widgets, done once one shows ([`snapshot_scope`]); then unlinked,
    /// as it opens in a link group. Escape and a miss otherwise.
    pub(crate) async fn add_snapshot(&self) -> Result<(), Miss> {
        self.add_widget(ADD_SNAPSHOT).await?;
        let ns = (self.or_escape(self.until(
            SNAPSHOT,
            |ns| snapshot_scope(ns).is_some(),
            Duration::from_secs(10),
        )))
        .await?;
        self.snapshot_unlinked(ns).await.map(drop)
    }

    /// Puts `list` back in the watchlist widget that fell off it: its list chooser ([`fallen`], `lists` the account's
    /// list names), then the menu item named `list`, done once a button names `list`. Escape and a miss otherwise.
    pub(crate) async fn repick(&self, list: &str, lists: &[String]) -> Result<(), Miss> {
        let ns = self.nodes().await?;
        let chooser = fallen(&ns, list, lists).ok_or(Miss::NotThere(CHOOSER))?;
        self.click(chooser, clickable_with(chooser, &ns, lists))
            .await?;
        let (item, ns) = (self.or_escape(self.wait_for(
            LIST_ITEM,
            named("menuitemradio", list),
            Duration::from_secs(3),
        )))
        .await?;
        self.press(&item, &ns).await?;
        self.or_escape(self.until(BOUND, |ns| shows_list(ns, list), Duration::from_secs(5)))
            .await
            .map(drop)
    }

    /// Switches the unlinked chart `chart` to `sym`: its symbol button, the search, then `sym`'s row clicked once
    /// listed and `visible()` holds after it, never Enter, which loads the row Legend highlights (`FA` for `F`);
    /// otherwise Escape and a miss. The caller confirms the switch through the tap.
    pub(crate) async fn steer(
        &self,
        chart: usize,
        sym: &str,
        visible: impl Fn() -> bool,
    ) -> Result<(), Miss> {
        let typed = typed(sym)?;
        let ns = self.unlinked(chart).await?;
        check(&ns, chart)?;
        let (_, button) = symbol_button(&ns, chart)?;
        self.press(button, &ns).await?;
        let row = self.searched_row(sym, &typed, visible).await?;
        // A search row for `sym` alone, which no closed name can list.
        self.or_escape(self.click_row(&row)).await
    }

    /// Types the futures search `word` into the unlinked chart `chart`'s symbol search: its symbol button, the
    /// `Futures` class, then the keys; never Enter or a row. The search stays open for the caller to read what it
    /// loaded and Escape; Escape and a miss otherwise.
    pub(crate) async fn type_futures(
        &self,
        chart: usize,
        word: &str,
        visible: impl Fn() -> bool,
    ) -> Result<(), Miss> {
        let typed = search_query(word).ok_or(Miss::Refused)?;
        let ns = self.nodes().await?;
        check(&ns, chart)?;
        let (_, button) = symbol_button(&ns, chart)?;
        self.press(button, &ns).await?;
        self.or_escape(async {
            self.press_class(FUTURES).await?;
            self.focus_search().await?;
            self.key(Key::SelectAll).await?;
            self.type_text(&typed).await?;
            visible().then_some(()).ok_or(Miss::NotThere(VISIBLE))
        })
        .await
    }

    /// Switches the one asset insights widget to `sym` through its own symbol button and search, never the chart's:
    /// unlinked first, as linked its steer also moves its group's widgets; `sym`'s row clicked once listed
    /// and `visible()` holds after it; otherwise Escape and a miss. The caller confirms the switch through the tap.
    pub(crate) async fn steer_snapshot(
        &self,
        sym: &str,
        visible: impl Fn() -> bool,
    ) -> Result<(), Miss> {
        let typed = typed(sym)?;
        let ns = self.nodes().await?;
        let ns = (self.unlink(
            ns,
            &|ns| snapshot_link(ns).cloned(),
            SNAPSHOT_LINK,
            SNAPSHOT_UNLINKED,
        ))
        .await?;
        if ns.iter().any(is_dialog) {
            return Err(Miss::Dialog);
        }
        let button = snapshot_symbol(&ns).ok_or(Miss::NotThere(SNAPSHOT))?;
        self.press(button, &ns).await?;
        let row = self.searched_row(sym, &typed, visible).await?;
        // A search row for `sym` alone, which no closed name can list.
        self.or_escape(self.click_row(&row)).await
    }

    /// Switches the one option chain to `underlying`'s `expiry`, `None` for any open one else the nearest: unlinked
    /// first; unless its own symbol button shows `underlying`, that button, its search and `underlying`'s row, done
    /// once the button reads it; then [`Page::open_only`] `expiry`, once `visible()` holds. Returns `true` when it changed the symbol or expiry and
    /// `false` when the widget already showed both. Otherwise Escape after a search and a miss. The caller confirms
    /// the switch through the tap.
    pub(crate) async fn steer_chain(
        &self,
        underlying: &str,
        expiry: Option<NaiveDate>,
        visible: impl Fn() -> bool,
    ) -> Result<bool, Miss> {
        let typed = typed(underlying)?;
        let ns = self.nodes().await?;
        let ns = self.chain_unlinked(ns).await?;
        if ns.iter().any(is_dialog) {
            return Err(Miss::Dialog);
        }
        let mut steered = false;
        let button = chain_symbol(&ns).ok_or(Miss::NotThere(CHAIN_SYMBOL))?;
        if !shows(&button.name, underlying) {
            self.press(button, &ns).await?;
            let row = self.searched_row(underlying, &typed, &visible).await?;
            // A search row for `underlying` alone, which no closed name can list.
            self.or_escape(self.click_row(&row)).await?;
            let on = |ns: &[Node]| chain_symbol(ns).is_some_and(|b| shows(&b.name, underlying));
            self.until(CHAIN_ON, on, Duration::from_secs(5)).await?;
            steered = true;
        }
        Ok(self.open_only(expiry, visible).await? || steered)
    }

    /// Leaves `date`'s expiry open in the chain, `None` for any open one else the nearest, each other open one drawn
    /// closed first; whether it pressed one. Legend draws only the rows near its view, some of them under the columns'
    /// heads or past the widget's edge: the wheel, over a row a click reaches, brings the one to press there, looked
    /// for from the top down where it is not drawn.
    async fn open_only(
        &self,
        date: Option<NaiveDate>,
        visible: impl Fn() -> bool,
    ) -> Result<bool, Miss> {
        let (mut from_top, mut pressed) = (false, false);
        for _ in 0..SCROLLS {
            let drawn = |ns: &[Node]| !expiries(ns).is_empty();
            let ns = (self.until(EXPIRY, drawn, Duration::from_secs(3))).await?;
            let (rows, open) = (expiries(&ns), open_expiry(&ns));
            let asked = |n: &Node| date.is_none_or(|date| expiry_on(&n.name, date));
            if open.is_some_and(asked) {
                return Ok(pressed);
            }
            let first = |n: &&Node| asked(n) && (date.is_some() || from_top);
            let target = open.or_else(|| rows.iter().copied().find(first));
            if let Some(target) = target
                && self.first_reached(&[target]).await.is_ok()
            {
                if !visible() {
                    return Err(Miss::NotThere(VISIBLE));
                }
                self.press(target, &ns).await?;
                if open.is_none() {
                    return Ok(true);
                }
                pressed = true;
                let closed = |ns: &[Node]| open_expiry(ns).is_none_or(|n| n.name != target.name);
                self.until(EXPIRY, closed, Duration::from_secs(3)).await?;
                continue;
            }
            let to = target.or(rows.last().copied().filter(|_| from_top));
            let turn = async {
                let at = self.first_reached(&rows).await?;
                let by = match to {
                    Some(row) => self.box_center(row).await?.0.1 - at.1,
                    None => -LIST_END,
                };
                Ok((at, by))
            };
            match turn.await {
                // Drawn again since the tree was read.
                Err(Miss::NotThere(_)) => sleep(REREAD).await,
                turn => {
                    let (at, by) = turn?;
                    from_top |= to.is_none();
                    self.wheel(at, by).await?;
                }
            }
        }
        Err(Miss::NotThere(EXPIRY))
    }

    /// With a search just opened: `typed` put in over its last query, then `sym`'s one row ([`Page::lone_row`]) once
    /// `visible()` holds; otherwise Escape and a miss.
    async fn searched_row(
        &self,
        sym: &str,
        typed: &str,
        visible: impl Fn() -> bool,
    ) -> Result<Node, Miss> {
        self.or_escape(async {
            self.focus_search().await?;
            self.key(Key::SelectAll).await?;
            self.type_text(typed).await?;
            let row = self.lone_row(sym, searched(sym)).await?;
            if !visible() {
                return Err(Miss::NotThere(VISIBLE));
            }
            Ok(row)
        })
        .await
    }

    /// `Add symbol` pressed in the unlinked chart `chart`'s own `Comparisons Menu`; otherwise Escape and a miss.
    async fn press_add_symbol(&self, chart: usize) -> Result<(), Miss> {
        let ns = self.unlinked(chart).await?;
        check(&ns, chart)?;
        let widget = chart_widget(&ns, chart).ok_or(Miss::NotThere(A_CHART))?;
        let menu = (ns.iter())
            .find(|n| named("button", COMPARISONS_MENU)(n) && n.path.starts_with(widget))
            .ok_or(Miss::NotThere(COMPARISONS_MENU))?;
        let (add, ns) = self
            .press_to(
                menu,
                &ns,
                ADD_SYMBOL,
                named("menuitem", ADD_SYMBOL),
                Duration::from_secs(3),
            )
            .await?;
        self.or_escape(self.press(&add, &ns)).await
    }

    /// Adds `sym` to the unlinked chart `chart`'s comparisons: `Add symbol` ([`Page::press_add_symbol`], opened again
    /// where the menu closed first, as Legend's does while it loads the last symbol added), `sym` typed into the
    /// search, then its row clicked once listed and `visible()` holds; otherwise Escape and a miss. The caller
    /// confirms the add through the tap.
    pub(crate) async fn compare(
        &self,
        chart: usize,
        sym: &str,
        visible: impl Fn() -> bool,
    ) -> Result<(), Miss> {
        let typed = typed(sym)?;
        let mut tries = 1;
        while let Err(m) = self.press_add_symbol(chart).await {
            if m != Miss::NotThere(NO_BOX) || tries == MENU_TRIES {
                return Err(m);
            }
            tries += 1;
        }
        let row = self.searched_row(sym, &typed, visible).await?;
        // A search row for `sym` alone, which no closed name can list.
        self.or_escape(self.click_row(&row)).await
    }

    /// Removes `sym` from chart `chart`'s comparisons: its entry hovered, then its `Delete comparison` pressed; done
    /// once the entry is gone. The page sends no unsubscribe, so its rows stream on until a reload.
    pub(crate) async fn uncompare(&self, chart: usize, sym: &str) -> Result<(), Miss> {
        let ns = self.nodes().await?;
        check(&ns, chart)?;
        let (entry, widget) = compared(&ns, chart, sym).ok_or(Miss::NotThere(COMPARED))?;
        let (entry, widget) = (entry.clone(), widget.to_vec());
        // `entry` is a `StaticText` (`#text` node), so `DOM.getNodeForLocation` returns its enclosing element;
        // hover by its layout box, then `self.press` runs the full hit test on `Delete comparison`.
        let ((x, y), _) = self.box_center(&entry).await?;
        self.call(
            Method::InputDispatchMouseEvent,
            json!({"type": "mouseMoved", "x": x, "y": y}),
        )
        .await?;
        let ns = self
            .until(
                REMOVE_COMPARISON,
                |ns| remover(ns, &entry, &widget, REMOVE_COMPARISON).is_some(),
                Duration::from_secs(3),
            )
            .await?;
        let remove = (remover(&ns, &entry, &widget, REMOVE_COMPARISON))
            .ok_or(Miss::NotThere(REMOVE_COMPARISON))?;
        self.press(remove, &ns).await?;
        self.until(
            "the comparison removed",
            |ns| compared(ns, chart, sym).is_none(),
            Duration::from_secs(3),
        )
        .await
        .map(drop)
    }

    /// Adds the future `root` (`/MNQ`) to Taji's futures list in its widget, as no tool adds a future: its
    /// `Add symbol`, `root` typed, the `Futures` class and the one continuous row ([`Page::lone_row`]) clicked once
    /// `visible()` holds; done once the widget draws its row. Otherwise Escape and a miss. The caller confirms its
    /// stream through the tap.
    pub(crate) async fn add_row(&self, root: &str, visible: impl Fn() -> bool) -> Result<(), Miss> {
        let typed = typed(root)?;
        let ns = self.nodes().await?;
        if ns.iter().any(is_dialog) {
            return Err(Miss::Dialog);
        }
        let scope = futures_scope(&ns).ok_or(Miss::NotThere(FUTURES_WIDGET))?;
        if future_row(&ns, root).is_some() {
            return Ok(());
        }
        let add = (ns.iter())
            .find(|n| named("button", ADD_SYMBOL)(n) && n.path.starts_with(scope))
            .ok_or(Miss::NotThere(ADD_SYMBOL))?
            .clone();
        self.press(&add, &ns).await?;
        let row = self.searched_row(root, &typed, visible).await?;
        // A search row for `root` alone, which no closed name can list.
        self.or_escape(self.click_row(&row)).await?;
        self.until(
            ROW_ADDED,
            |ns| future_row(ns, root).is_some(),
            Duration::from_secs(5),
        )
        .await
        .map(drop)
    }

    /// Takes the future `root`'s row off Taji's futures list in its widget, as no tool removes a future: the row
    /// hovered, its [`MORE_ROW_ACTIONS`] opened, and its [`REMOVE_ROW`] pressed; done once the row is gone.
    pub(crate) async fn remove_row(&self, root: &str) -> Result<(), Miss> {
        let ns = self.nodes().await?;
        if ns.iter().any(is_dialog) {
            return Err(Miss::Dialog);
        }
        let widget = futures_scope(&ns)
            .ok_or(Miss::NotThere(FUTURES_WIDGET))?
            .to_vec();
        let row = future_row(&ns, root).ok_or(Miss::NotThere(ROW))?.clone();
        let (x, y) = self.aim(&row, true).await?;
        self.call(
            Method::InputDispatchMouseEvent,
            json!({"type": "mouseMoved", "x": x, "y": y}),
        )
        .await?;
        let ns = self
            .until(
                MORE_ROW_ACTIONS,
                |ns| remover(ns, &row, &widget, MORE_ROW_ACTIONS).is_some(),
                Duration::from_secs(3),
            )
            .await?;
        let more = remover(&ns, &row, &widget, MORE_ROW_ACTIONS)
            .ok_or(Miss::NotThere(MORE_ROW_ACTIONS))?
            .clone();
        self.press(&more, &ns).await?;
        // The user's own watchlist menu may be open too: only a lone `Remove` is Taji's.
        self.or_escape(async {
            let (remove, ns) = self
                .wait_for_unique(REMOVE_ROW, "menuitem", REMOVE_ROW, Duration::from_secs(3))
                .await?;
            self.press(&remove, &ns).await
        })
        .await?;
        self.until(
            "the future's row removed",
            |ns| future_row(ns, root).is_none(),
            Duration::from_secs(5),
        )
        .await
        .map(drop)
    }
}

/// Whether `n` is named `searched` (`AAPL`, `/MES`, a pair's base), alone or before a space and its description.
fn names(n: &Node, searched: &str) -> bool {
    let upper = searched.to_ascii_uppercase();
    n.name == upper || (n.name.strip_prefix(&upper)).is_some_and(|rest| rest.starts_with(' '))
}

/// A search row of `searched`.
fn row_of(searched: &str) -> impl Fn(&Node) -> bool + '_ {
    move |n| n.role == "menuitem" && names(n, searched)
}

/// `sym`'s comparison entry on chart `chart`: a `StaticText` in the chart's widget ([`chart_widget`]), outside its symbol
/// button's subtree, named as Legend searches `sym` ([`names`]); with that widget.
fn compared<'n>(nodes: &'n [Node], chart: usize, sym: &str) -> Option<(&'n Node, &'n [String])> {
    let (_, symbol) = symbol_button(nodes, chart).ok()?;
    let widget = chart_widget(nodes, chart)?;
    let entry = (nodes.iter()).find(|n| {
        n.role == "StaticText"
            && !n.path.contains(&symbol.id)
            && n.path.starts_with(widget)
            && names(n, searched(sym))
    })?;
    Some((entry, widget))
}

/// The futures and pairs of `symbols` that chart `chart` lists as comparisons ([`compared`]), but the one its symbol
/// button shows.
pub(crate) fn comparisons(nodes: &[Node], chart: usize, symbols: &BTreeSet<String>) -> Vec<String> {
    let Ok((_, button)) = symbol_button(nodes, chart) else {
        return Vec::new();
    };
    (symbols.iter())
        .filter(|sym| sym.contains('/') && !shows(&button.name, sym))
        .filter(|sym| compared(nodes, chart, sym).is_some())
        .cloned()
        .collect()
}

/// The button named `name` (`Delete comparison` or `More row actions`) of `entry` in the widget `widget`: the
/// smallest container holding both lies inside the widget and holds no other such button and no other entry of
/// `entry`'s role ([`row_named`]), so another entry's is never taken.
fn remover<'n>(nodes: &'n [Node], entry: &Node, widget: &[String], name: &str) -> Option<&'n Node> {
    let b: Vec<&Node> = nodes.iter().filter(|n| n.role == "button").collect();
    let entries: Vec<&Node> = nodes.iter().filter(|n| n.role == entry.role).collect();
    (b.iter().copied()).find(|r| {
        let shared = (entry.path.iter().zip(&r.path))
            .take_while(|(a, b)| a == b)
            .count();
        let scope = &entry.path[..shared];
        let buttons = (b.iter())
            .filter(|n| n.path.starts_with(scope) && n.name == name)
            .count();
        let rows = (entries.iter())
            .filter(|n| n.path.starts_with(scope) && row_named(&n.name))
            .count();
        r.name == name && shared > widget.len() && buttons == 1 && rows == 1
    })
}

/// Whether `name` reads as a row's: a ticker, alone or before a space and its description.
fn row_named(name: &str) -> bool {
    ticker(name.split_once(' ').map_or(name, |(t, _)| t))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::{Arc, Mutex};

    use tokio::sync::mpsc;

    use super::*;

    const LINK: i64 = 10;
    const SYMBOL: i64 = 11;
    const INTERVAL: i64 = 12;
    /// A node inside every control's subtree: the hit test's answer when the control is on top. One more is the node
    /// between them.
    pub(crate) const INNER: i64 = 1000;
    /// A hover tooltip, and the node inside it a hit test answers when it covers a control.
    const TIP: i64 = 20;
    /// The search popup's node in [`listing`].
    const POPUP: i64 = 900;
    const TIP_INNER: i64 = 2000;

    pub(crate) fn node(role: &str, name: &str, backend: i64) -> Node {
        Node {
            id: backend.to_string(),
            role: role.into(),
            name: name.into(),
            backend,
            path: Vec::new(),
            focused: false,
            checked: false,
            in_row: false,
        }
    }

    /// The symbol search's textbox, focused as Legend opens it.
    pub(crate) fn search_box(backend: i64) -> Node {
        Node {
            focused: true,
            ..node("textbox", SEARCH, backend)
        }
    }

    /// `nodes` in the symbol search's popup, the `tooltip` Legend draws it in ([`search_popup`]).
    pub(crate) fn popped(nodes: Vec<Node>) -> Vec<Node> {
        let mut ns = vec![node("tooltip", "", POPUP)];
        ns.extend(within(&["900"], nodes));
        ns
    }

    /// `nodes` under the containers `path`, root first.
    pub(crate) fn within(path: &[&str], nodes: Vec<Node>) -> Vec<Node> {
        let path: Vec<String> = path.iter().map(|p| p.to_string()).collect();
        (nodes.into_iter())
            .map(|n| Node {
                path: path.clone(),
                ..n
            })
            .collect()
    }

    /// Legend's chart wrapper is a `button` whose name is all the text in it, `Auto-send` included (read live
    /// 2026-12-21); a chart's own control inside it is still pressed.
    #[tokio::test(start_paused = true)]
    async fn a_chart_control_inside_its_wrapper_is_pressed() {
        let ns = || {
            let mut wrapper = node(
                "button",
                "Secondary Foreground SPY Comparisons Menu Auto-send",
                90,
            );
            wrapper.id = "w".into();
            let mut ns = vec![wrapper];
            ns.extend(within(&["w"], vec![node("button", COMPARISONS_MENU, 3)]));
            ns
        };
        let (cdp, log) = rig(Look::of(move |_| ns())).await;
        let ns = page(&cdp).nodes().await.unwrap();
        let menu = ns.iter().find(|n| n.backend == 3).unwrap();
        assert_eq!(page(&cdp).press(menu, &ns).await, Ok(()));
        assert!(!of(&log, "Input.dispatchMouseEvent").is_empty());
    }

    /// A future's button reads its front contract (`/MESH27`: the root, a month code, two year digits), which shows
    /// the root Taji streams, so the window does not steer to it; another root or a malformed month does not.
    #[test]
    fn a_futures_button_shows_its_root() {
        assert!(shows("/MESH27", "/MES"));
        assert!(shows("/ESZ26", "/ES"));
        assert!(shows("AAPL", "AAPL"));
        assert!(!shows("/MESH27", "/ES"));
        assert!(!shows("/MESH2", "/MES"));
        assert!(!shows("/MESA27", "/MES"));
        assert!(!shows("/MESH27X", "/MES"));
        assert!(!shows("AAPLH27", "AAPL"));
    }

    #[test]
    fn a_crypto_button_shows_its_pair() {
        assert!(shows("BTC", "BTC/USD:CXBITS"));
        assert!(!shows("ETH", "BTC/USD:CXBITS"));
        assert!(!shows("BTC", "BTCX/USD:CXBITS"));
    }

    /// A chart's header: its link and symbol buttons and its interval.
    pub(crate) fn chart(link: &str, sym: &str) -> Vec<Node> {
        vec![
            node("button", link, LINK),
            node("button", sym, SYMBOL),
            node("button", SELECT_INTERVAL, INTERVAL),
        ]
    }

    /// A chart on a symbol Legend cannot draw has no interval button, but is still Taji's chart to steer.
    #[test]
    fn a_chart_on_an_unsupported_symbol_is_still_a_chart() {
        let mut ns = within(&["w1", "hdr"], chart(UNLINKED, "BTC"));
        ns.extend(within(
            &["w2", "hdr"],
            vec![
                node("button", UNLINKED, 60),
                node("button", "ETC", 61),
                node("button", COMPARISONS_MENU, 62),
            ],
        ));
        ns.extend(within(
            &["w2", "body"],
            vec![node(
                "StaticText",
                "ETC charts aren’t supported on Robinhood Legend.",
                63,
            )],
        ));
        let names: Vec<&str> = (symbol_buttons(&ns).iter())
            .map(|(_, b)| b.name.as_str())
            .collect();
        assert_eq!(names, ["BTC", "ETC"]);
        assert_eq!([0, 1].map(|i| unsupported(&ns, i)), [false, true]);
    }

    /// The tree of `nodes`, each path's containers once, as generic nodes with no DOM node: listed level by level, as
    /// Chrome lists it (read live 2026-12-22).
    fn tree(nodes: &[Node]) -> Value {
        let mut out: Vec<(usize, Value)> = Vec::new();
        let mut seen = HashSet::new();
        for n in nodes {
            for (i, id) in n.path.iter().enumerate() {
                if seen.insert(id.clone()) {
                    let container = json!({"nodeId": id, "ignored": false, "role": {"type": "role", "value": "generic"},
                        "parentId": i.checked_sub(1).map(|j| &n.path[j])});
                    out.push((i, container));
                }
            }
            seen.insert(n.id.clone());
            let control = json!({
                "nodeId": n.id, "ignored": false, "backendDOMNodeId": n.backend,
                "parentId": n.path.last(),
                "role": {"type": "role", "value": n.role}, "name": {"type": "computedString", "value": n.name},
                "properties": [
                    {"name": "focused", "value": {"type": "booleanOrUndefined", "value": n.focused}},
                    {"name": "checked", "value": {"type": "tristate", "value": n.checked.to_string()}},
                ],
            });
            out.push((n.path.len(), control));
        }
        out.sort_by_key(|(depth, _)| *depth);
        json!({"nodes": out.into_iter().map(|(_, n)| n).collect::<Vec<_>>()})
    }

    /// The tree the page shows, given every message sent so far.
    type Tree = dyn Fn(&[Value]) -> Vec<Node> + Send;

    /// The node under the pointer, given every message sent so far.
    type Hit = dyn Fn(&[Value]) -> i64 + Send;

    /// Whether a backend node has a layout box, given every message sent so far, the ask for it last.
    type Boxed = dyn Fn(&[Value], i64) -> bool + Send;

    type Top = dyn Fn(&[Value], i64) -> i64 + Send;

    /// What the page answers, given every message sent so far: the tree, and the node under the pointer.
    pub(crate) struct Look {
        pub(crate) tree: Box<Tree>,
        pub(crate) hit: Box<Hit>,
        boxed: Box<Boxed>,
        /// A backend node's top, given every message sent so far.
        top: Box<Top>,
        viewport: Value,
    }

    impl Look {
        pub(crate) fn of(tree: impl Fn(&[Value]) -> Vec<Node> + Send + 'static) -> Self {
            Look {
                tree: Box::new(tree),
                hit: Box::new(|_| INNER),
                boxed: Box::new(|_, _| true),
                top: Box::new(|_, _| 20),
                viewport: json!({"pageX": 0, "pageY": 5, "scale": 1, "clientWidth": 800, "clientHeight": 600}),
            }
        }
    }

    impl Look {
        /// The page's answer to `method`, given every message sent so far; `None` for a method it does not read.
        pub(crate) fn answer(&self, method: &str, p: &Value, sent: &[Value]) -> Option<Value> {
            Some(match method {
                "Accessibility.getFullAXTree" => tree(&(self.tree)(sent)),
                "DOM.getBoxModel" => {
                    let node = p["backendNodeId"].as_i64()?;
                    let (y, to) = ((self.top)(sent, node), (self.top)(sent, node) + 20);
                    let border = match (self.boxed)(sent, node) {
                        true => vec![10, y, 30, y, 30, to, 10, to],
                        false => Vec::new(),
                    };
                    json!({"model": {"border": border}})
                }
                "Page.getLayoutMetrics" => json!({"cssVisualViewport": self.viewport}),
                "DOM.describeNode" => {
                    let child = if p["backendNodeId"] == TIP {
                        TIP_INNER
                    } else {
                        INNER
                    };
                    json!({"node": {"backendNodeId": p["backendNodeId"],
                        "children": [{"backendNodeId": child + 1, "children": [{"backendNodeId": child}]}]}})
                }
                "DOM.getNodeForLocation" => json!({"backendNodeId": (self.hit)(sent)}),
                _ => return None,
            })
        }

        /// This page for the first `presses` mouse presses, then `next`, which sees only what is sent after them.
        pub(crate) fn then(self, presses: usize, next: Look) -> Look {
            let pressed = |m: &Value| m["params"]["type"] == "mousePressed";
            let after = move |sent: &[Value]| {
                let mut n = 0;
                (sent.iter().position(|m| {
                    n += usize::from(pressed(m));
                    n == presses
                }))
                .map(|i| i + 1)
            };
            let (first, second) = (self.tree, next.tree);
            Look {
                tree: Box::new(move |sent| match after(sent) {
                    Some(i) => second(&sent[i..]),
                    None => first(sent),
                }),
                ..self
            }
        }
    }

    pub(crate) type Log = Arc<Mutex<Vec<(Instant, Value)>>>;

    /// A client with session `S1`, on a peer answering by method; the log holds what was sent after the session.
    pub(crate) async fn rig(look: Look) -> (Cdp, Log) {
        let (out, mut rx) = mpsc::channel::<String>(16);
        let (tx, inp) = mpsc::channel(16);
        let (cdp, _ev) = Cdp::new(out, inp);
        let log: Log = Arc::default();
        let seen = log.clone();
        tokio::spawn(async move {
            let _ev = _ev;
            while let Some(line) = rx.recv().await {
                let m: Value = serde_json::from_str(&line).unwrap();
                let p = &m["params"];
                let result = match m["method"].as_str().unwrap() {
                    "Target.createTarget" => json!({"targetId": "T1"}),
                    "Target.attachToTarget" => json!({"sessionId": "S1"}),
                    method => {
                        let mut l = seen.lock().unwrap();
                        l.push((Instant::now(), m.clone()));
                        let sent: Vec<Value> = l.iter().map(|(_, v)| v.clone()).collect();
                        look.answer(method, p, &sent).unwrap_or_else(|| json!({}))
                    }
                };
                tx.send(json!({"id": m["id"], "result": result}).to_string())
                    .await
                    .unwrap();
            }
        });
        cdp.call(
            Method::TargetCreateTarget,
            json!({"url": "about:blank"}),
            None,
        )
        .await
        .unwrap();
        cdp.call(
            Method::TargetAttachToTarget,
            json!({"targetId": "T1"}),
            None,
        )
        .await
        .unwrap();
        (cdp, log)
    }

    fn methods(log: &Log) -> Vec<String> {
        log.lock()
            .unwrap()
            .iter()
            .map(|(_, m)| m["method"].as_str().unwrap().to_string())
            .collect()
    }

    pub(crate) fn of(log: &Log, method: &str) -> Vec<Value> {
        log.lock()
            .unwrap()
            .iter()
            .filter(|(_, m)| m["method"] == method)
            .map(|(_, m)| m["params"].clone())
            .collect()
    }

    /// The backend node of each control aimed at, in order; a click's second aim, between its hover and its press,
    /// is the first's.
    pub(crate) fn aims<'a>(sent: impl Iterator<Item = &'a Value>) -> Vec<Value> {
        let (mut nodes, mut hovered) = (Vec::new(), false);
        for m in sent {
            if m["method"] == "DOM.getBoxModel" {
                let node = m["params"]["backendNodeId"].clone();
                if !hovered || nodes.last() != Some(&node) {
                    nodes.push(node);
                }
                hovered = false;
            } else if m["method"] == "Input.dispatchMouseEvent" {
                hovered = m["params"]["type"] == "mouseMoved";
            }
        }
        nodes
    }

    pub(crate) fn aimed(log: &Log) -> Vec<Value> {
        aims(log.lock().unwrap().iter().map(|(_, m)| m))
    }

    /// The `(type, key)` of each key event sent.
    pub(crate) fn keys(log: &Log) -> Vec<(String, String)> {
        of(log, "Input.dispatchKeyEvent")
            .iter()
            .map(|p| {
                (
                    p["type"].as_str().unwrap().into(),
                    p["key"].as_str().unwrap().into(),
                )
            })
            .collect()
    }

    pub(crate) fn page(cdp: &Cdp) -> Page<'_> {
        Page { cdp, session: "S1" }
    }

    #[tokio::test(start_paused = true)]
    async fn a_never_name_is_refused_before_any_call() {
        let (cdp, log) = rig(Look::of(|_| Vec::new())).await;
        let p = page(&cdp);
        for name in [
            "Buy",
            "Sell AAPL",
            "Place order",
            "Trade",
            "Ladder",
            "Positions",
            "Account",
            "Auto-send",
            "Delete layout",
        ] {
            let n = node("button", name, 5);
            assert_eq!(
                p.press(&n, std::slice::from_ref(&n)).await,
                Err(Miss::Refused),
                "{name}"
            );
        }
        // A ticker that reads as a never word, in a symbol button's place.
        let ns = chart(UNLINKED, "TRADE");
        assert_eq!(p.press(&ns[1], &ns).await, Err(Miss::Refused));
        // A headline, as a link and as a button, inside the asset insights widget.
        let ns = snapshotted(Some("Green"));
        for b in [86, 87] {
            let headline = ns.iter().find(|n| n.backend == b).unwrap();
            assert_eq!(p.press(headline, &ns).await, Err(Miss::Refused));
        }
        assert!(methods(&log).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn an_off_list_name_is_refused() {
        let (cdp, log) = rig(Look::of(|_| Vec::new())).await;
        let p = page(&cdp);
        for n in [
            node("button", "Duplicate layout", 5),
            node("button", SELECT_INTERVAL, 5),
            node("menuitem", "1 minute", 5),
            node("menuitem", "5 minutes", 5),
            node("textbox", SEARCH, 5),
            node("button", "add chart", 5),
            node("button", "AAPL", 5),
        ] {
            assert_eq!(
                p.press(&n, std::slice::from_ref(&n)).await,
                Err(Miss::Refused)
            );
        }
        assert!(methods(&log).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_covered_node_is_not_clicked() {
        let mut look = Look::of(|_| Vec::new());
        look.hit = Box::new(|_| 77);
        let (cdp, log) = rig(look).await;
        let n = node("button", ADD_CHART, 5);
        assert_eq!(
            page(&cdp).press(&n, std::slice::from_ref(&n)).await,
            Err(Miss::Covered(ADD_CHART.into()))
        );
        assert_eq!(of(&log, "DOM.getNodeForLocation").len(), HIT_TRIES);
        assert!(of(&log, "Input.dispatchMouseEvent").is_empty());
    }

    /// A listed control whose hit lands on, or under, a node a never word names is not clicked.
    #[tokio::test(start_paused = true)]
    async fn a_hit_on_or_under_a_never_name_is_refused() {
        for (backend, name) in [(INNER, "Buy"), (INNER + 1, "Place order")] {
            let (cdp, log) = rig(Look::of(move |_| vec![node("button", name, backend)])).await;
            let n = node("button", ADD_CHART, 5);
            assert_eq!(
                page(&cdp).press(&n, std::slice::from_ref(&n)).await,
                Err(Miss::Refused),
                "{name}"
            );
            assert!(of(&log, "Input.dispatchMouseEvent").is_empty());
        }
    }

    /// A press whose hit test lands in a hover tooltip until the mouse moves to the viewport's corner.
    fn tooltip_until_moved() -> Look {
        let mut look = Look::of(|_| vec![node("tooltip", "Change symbol", TIP)]);
        look.hit = Box::new(|sent| {
            let moved = sent.iter().any(|m| {
                m["method"] == "Input.dispatchMouseEvent" && m["params"]["type"] == "mouseMoved"
            });
            if moved { INNER } else { TIP_INNER }
        });
        look
    }

    #[tokio::test(start_paused = true)]
    async fn a_tooltip_over_a_control_is_moved_off_then_the_control_pressed() {
        let (cdp, log) = rig(tooltip_until_moved()).await;
        let n = node("button", ADD_CHART, 5);
        page(&cdp)
            .press(&n, std::slice::from_ref(&n))
            .await
            .unwrap();
        assert_eq!(of(&log, "DOM.getNodeForLocation").len(), 3);
        assert_eq!(
            of(&log, "Input.dispatchMouseEvent"),
            [
                json!({"type": "mouseMoved", "x": 799.0, "y": 599.0}),
                json!({"type": "mouseMoved", "x": 20.0, "y": 30.0}),
                json!({"type": "mousePressed", "x": 20.0, "y": 30.0, "button": "left", "buttons": 1, "clickCount": 1}),
                json!({"type": "mouseReleased", "x": 20.0, "y": 30.0, "button": "left", "buttons": 0, "clickCount": 1}),
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_tooltip_that_stays_or_a_cover_that_is_not_one_is_covered() {
        // A tooltip in the tree, but the cover is another node: no move.
        let mut look = tooltip_until_moved();
        look.hit = Box::new(|_| 77);
        let (cdp, log) = rig(look).await;
        let n = node("button", ADD_CHART, 5);
        assert_eq!(
            page(&cdp).press(&n, std::slice::from_ref(&n)).await,
            Err(Miss::Covered(ADD_CHART.into()))
        );
        assert_eq!(of(&log, "DOM.getNodeForLocation").len(), HIT_TRIES);
        assert!(of(&log, "Input.dispatchMouseEvent").is_empty());

        // A tooltip that stays: one move, then no press.
        let mut look = tooltip_until_moved();
        look.hit = Box::new(|_| TIP_INNER);
        let (cdp, log) = rig(look).await;
        assert_eq!(
            page(&cdp).press(&n, std::slice::from_ref(&n)).await,
            Err(Miss::Covered(ADD_CHART.into()))
        );
        assert_eq!(of(&log, "DOM.getNodeForLocation").len(), HIT_TRIES);
        assert_eq!(
            of(&log, "Input.dispatchMouseEvent"),
            [json!({"type": "mouseMoved", "x": 799.0, "y": 599.0})]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_zoomed_page_is_not_clicked() {
        for viewport in [
            json!({"pageX": 0, "pageY": 0, "scale": 1, "zoom": 1.25}),
            json!({"pageX": 0, "pageY": 0, "scale": 2}),
        ] {
            let mut look = Look::of(|_| Vec::new());
            look.viewport = viewport;
            let (cdp, log) = rig(look).await;
            let n = node("button", ADD_CHART, 5);
            assert_eq!(
                page(&cdp).press(&n, std::slice::from_ref(&n)).await,
                Err(Miss::Zoomed)
            );
            assert!(of(&log, "Input.dispatchMouseEvent").is_empty());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_click_is_moved_pressed_released_at_the_quads_centre() {
        let (cdp, log) = rig(Look::of(|_| Vec::new())).await;
        let n = node("button", ADD_CHART, 5);
        page(&cdp)
            .press(&n, std::slice::from_ref(&n))
            .await
            .unwrap();
        let aim = [
            "DOM.getBoxModel",
            "Page.getLayoutMetrics",
            "DOM.describeNode",
            "DOM.getNodeForLocation",
            "Accessibility.getFullAXTree",
        ];
        let mouse = "Input.dispatchMouseEvent";
        assert_eq!(
            methods(&log),
            [&aim[..], &[mouse], &aim, &[mouse, mouse]].concat()
        );
        let hit = &of(&log, "DOM.getNodeForLocation")[0];
        assert_eq!((&hit["x"], &hit["y"]), (&json!(20), &json!(35)));
        assert_eq!(of(&log, "DOM.describeNode")[0]["depth"], -1);
        assert_eq!(
            of(&log, "Input.dispatchMouseEvent"),
            [
                json!({"type": "mouseMoved", "x": 20.0, "y": 30.0}),
                json!({"type": "mousePressed", "x": 20.0, "y": 30.0, "button": "left", "buttons": 1, "clickCount": 1}),
                json!({"type": "mouseReleased", "x": 20.0, "y": 30.0, "button": "left", "buttons": 0, "clickCount": 1}),
            ]
        );
        let at: Vec<Instant> = (log.lock().unwrap().iter())
            .filter(|(_, m)| m["method"] == mouse)
            .map(|(t, _)| *t)
            .collect();
        assert_eq!(at[1] - at[0], Duration::from_millis(100));
        assert_eq!(at[2] - at[1], Duration::from_millis(80));
    }

    /// A popup that opens or closes over the control between the hover and the press takes no click, nor does what it
    /// uncovers; a control that moved is pressed where it now is.
    #[tokio::test(start_paused = true)]
    async fn a_control_covered_or_moved_since_the_hover_is_not_pressed_where_it_was() {
        let hovered = |sent: &[Value]| sent.iter().any(|m| m["params"]["type"] == "mouseMoved");
        let n = node("button", ADD_CHART, 5);
        let mut look = Look::of(|_| Vec::new());
        look.hit = Box::new(move |sent| if hovered(sent) { 999 } else { INNER });
        let (cdp, log) = rig(look).await;
        assert_eq!(
            page(&cdp).press(&n, std::slice::from_ref(&n)).await,
            Err(Miss::Covered(ADD_CHART.into()))
        );
        let sent = of(&log, "Input.dispatchMouseEvent");
        assert!(sent.iter().all(|m| m["type"] == "mouseMoved"), "{sent:?}");

        let mut look = Look::of(|_| Vec::new());
        look.top = Box::new(move |sent, _| if hovered(sent) { 60 } else { 20 });
        let (cdp, log) = rig(look).await;
        (page(&cdp).press(&n, std::slice::from_ref(&n)).await).unwrap();
        let at: Vec<Value> = (of(&log, "Input.dispatchMouseEvent").iter())
            .map(|m| m["y"].clone())
            .collect();
        assert_eq!(at, [json!(30.0), json!(70.0), json!(70.0)]);
    }

    #[tokio::test(start_paused = true)]
    async fn select_all_passes_the_clients_key_rule() {
        let (cdp, log) = rig(Look::of(|_| Vec::new())).await;
        page(&cdp).key(Key::SelectAll).await.unwrap();
        let select_all = if cfg!(target_os = "macos") { 4 } else { 2 };
        assert_eq!(
            of(&log, "Input.dispatchKeyEvent"),
            [
                json!({"type": "rawKeyDown", "key": "a", "code": "KeyA", "windowsVirtualKeyCode": 65,
                       "modifiers": select_all, "commands": ["selectAll"]}),
                json!({"type": "keyUp", "key": "a", "code": "KeyA", "windowsVirtualKeyCode": 65, "modifiers": 0}),
            ]
        );
    }

    #[test]
    fn the_symbol_button_follows_its_link_button() {
        let mut ns = vec![
            node("button", "AAPL", 1),
            node("textbox", "Blue", 2),
            node("button", "MSFT", 3),
        ];
        ns.extend(chart("Orange", "SPY"));
        assert!(!clickable(&ns[0], &ns));
        assert!(!clickable(&ns[2], &ns));
        let (link, sym) = symbol_button(&ns, 0).unwrap();
        assert_eq!((link.backend, sym.backend), (LINK, SYMBOL));
        assert!(clickable(sym, &ns));
        assert!(clickable(link, &ns));
        ns.extend([node("button", "Blue", 20), node("button", "QQQ", 21)]);
        assert!(!clickable(&ns[3], &ns));
        let lower = chart(UNLINKED, "spy");
        assert!(symbol_button(&lower, 0).is_err());
    }

    #[test]
    fn a_price_or_strike_is_never_a_ticker() {
        for name in ["190", "189.23", "-1.25", "4/5"] {
            assert!(!ticker(name), "{name}");
            assert!(symbol_button(&chart(UNLINKED, name), 0).is_err(), "{name}");
        }
        for name in ["SPY", "BRK.B", "/MESH27", "BTC"] {
            assert!(ticker(name), "{name}");
        }
    }

    #[test]
    fn a_chart_not_there_or_linked_fails_the_check() {
        assert_eq!(check(&chart(UNLINKED, "SPY"), 0), Ok(()));
        let mut two = within(&["root", "1"], chart(UNLINKED, "SPY"));
        two.extend(within(
            &["root", "2"],
            vec![
                node("button", "Green", 20),
                node("button", "QQQ", 21),
                node("button", SELECT_INTERVAL, 22),
            ],
        ));
        assert_eq!(check(&two, 0), Ok(()));
        assert!(check(&two, 1).is_err(), "linked");
        assert!(check(&two, 2).is_err(), "no third");
        assert!(!unlinked(&two));
        assert_eq!(symbol_button(&two, 1).map(|(_, s)| s.backend), Ok(21));
        let flat: Vec<Node> = (two.into_iter())
            .map(|n| Node {
                path: Vec::new(),
                ..n
            })
            .collect();
        assert!(check(&flat, 0).is_err(), "no tree to scope two by");
        assert!(check(&[], 0).is_err());
        assert!(check(&chart("Blue", "SPY"), 0).is_err());
        let mut dialog = chart(UNLINKED, "SPY");
        dialog.push(node("alertdialog", "", 30));
        assert_eq!(check(&dialog, 0), Err(Miss::Dialog));
    }

    /// The search's class buttons, backend 42 to 46 in the order Legend lists them.
    fn classes() -> Vec<Node> {
        ["All", EQUITIES, FUTURES, CRYPTO, "Indexes"]
            .iter()
            .zip(42..)
            .map(|(name, backend)| node("button", name, backend))
            .collect()
    }

    /// The chart; the search once the symbol button is pressed; the row once a character is typed, if `row`.
    fn search(row: bool) -> Look {
        listing(row.then_some("AAPL Apple"))
    }

    /// As [`search`], listing `row` once a character is typed: in the popup, beside its header, as Legend draws it.
    fn listing(row: Option<&'static str>) -> Look {
        Look::of(move |sent| {
            let mut ns = chart(UNLINKED, "SPY");
            let pressed = sent.iter().any(|m| m["params"]["type"] == "mousePressed");
            let typed = sent.iter().any(|m| m["params"]["type"] == "keyDown");
            if pressed {
                ns.extend(within(&["root"], vec![node("tooltip", "", POPUP)]));
                let mut head = vec![search_box(40)];
                head.extend(classes());
                ns.extend(within(&["root", "900", "head"], head));
            }
            if let (true, Some(row)) = (typed, row) {
                ns.extend(within(
                    &["root", "900", "rows"],
                    vec![node("menuitem", row, 41)],
                ));
            }
            ns
        })
    }

    #[tokio::test(start_paused = true)]
    async fn a_search_row_whose_company_has_a_never_word_is_clicked() {
        for (sym, row) in [
            ("BBY", "BBY Best Buy"),
            ("TTD", "TTD The Trade Desk"),
            ("/RTY", "/RTY E-mini Russell 2000 Index"),
        ] {
            let mut look = listing(Some(row));
            look.tree = listed_with(
                look.tree,
                node("StaticText", &row[row.find(' ').unwrap() + 1..], INNER),
            );
            let (cdp, log) = rig(look).await;
            assert_eq!(page(&cdp).steer(0, sym, || true).await, Ok(()), "{row}");
            assert!(row_clicked(&log), "{row}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_never_control_inside_a_search_row_is_not_clicked() {
        for role in ["button", "link", "menuitem", "StaticText"] {
            let mut look = listing(Some("AAPL Apple"));
            look.tree = listed_with(look.tree, node(role, "Buy", INNER));
            let (cdp, log) = rig(look).await;
            let r = page(&cdp).steer(0, "AAPL", || true).await;
            assert_eq!(r, Err(Miss::Refused), "{role}");
            assert!(!row_clicked(&log), "{role}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_never_word_is_refused_outside_the_search_as_the_symbol_and_once_the_row_changes() {
        let refused = async |sym: &str, look: Look| {
            let (cdp, log) = rig(look).await;
            let r = page(&cdp).steer(0, sym, || true).await;
            assert_eq!(r, Err(Miss::Refused), "{sym}");
            assert!(!row_clicked(&log), "{sym}");
        };
        // Another menu's item, open beside the search.
        let mut look = listing(Some("AAPL Buy"));
        let tree = look.tree;
        look.tree = Box::new(move |sent| {
            let mut ns = tree(sent);
            if let Some(n) = ns.iter_mut().find(|n| n.backend == 41) {
                n.path = vec!["root".into(), "menu".into()];
            }
            ns
        });
        refused("AAPL", look).await;
        refused("BUY", listing(Some("BUY Example"))).await;
        // The row's node reads as an order control by the time it is aimed at.
        let mut look = listing(Some("AAPL Apple"));
        let tree = look.tree;
        look.tree = Box::new(move |sent| {
            let mut ns = tree(sent);
            if aimed_at_row(sent) {
                ns.retain(|n| n.backend != 41);
                ns.extend(within(
                    &["root", "900", "rows"],
                    vec![node("menuitem", "Sell AAPL", 41)],
                ));
            }
            ns
        });
        refused("AAPL", look).await;
    }

    /// Whether the search's row was the last control aimed at, and pressed.
    fn row_clicked(log: &Log) -> bool {
        let sent: Vec<Value> = (log.lock().unwrap().iter())
            .map(|(_, m)| m.clone())
            .collect();
        aimed_at_row(&sent)
            && (sent.iter().rev())
                .take_while(|m| m["method"] != "DOM.getBoxModel")
                .any(|m| m["params"]["type"] == "mousePressed")
    }

    /// Whether the last control aimed at is the search's row (41).
    fn aimed_at_row(sent: &[Value]) -> bool {
        (sent.iter().rev())
            .find(|m| m["method"] == "DOM.getBoxModel")
            .is_some_and(|m| m["params"]["backendNodeId"] == 41)
    }

    /// `tree`, with `n` inside the search's row while that is aimed at.
    fn listed_with(tree: Box<Tree>, n: Node) -> Box<Tree> {
        Box::new(move |sent| {
            let mut ns = tree(sent);
            if aimed_at_row(sent) {
                ns.push(n.clone());
            }
            ns
        })
    }

    #[tokio::test(start_paused = true)]
    async fn a_steer_clicks_the_row_only_when_listed_and_the_page_visible() {
        let typed: Vec<(String, String)> = ["rawKeyDown", "keyUp"]
            .iter()
            .map(|t| (t.to_string(), "a".to_string()))
            .chain("aapl".chars().flat_map(|c| {
                [
                    ("keyDown".to_string(), c.to_string()),
                    ("keyUp".to_string(), c.to_string()),
                ]
            }))
            .collect();
        let escaped = {
            let mut v = typed.clone();
            v.extend([
                ("rawKeyDown".into(), "Escape".into()),
                ("keyUp".into(), "Escape".into()),
            ]);
            v
        };

        let (cdp, log) = rig(search(false)).await;
        let r = page(&cdp).steer(0, "AAPL", || true).await;
        assert_eq!(r, Err(Miss::NotThere("the symbol's row")));
        assert_eq!(keys(&log), escaped);

        let (cdp, log) = rig(search(true)).await;
        let r = page(&cdp).steer(0, "AAPL", || false).await;
        assert_eq!(r, Err(Miss::NotThere("a visible page")));
        assert_eq!(keys(&log), escaped);

        let (cdp, log) = rig(search(true)).await;
        page(&cdp).steer(0, "AAPL", || true).await.unwrap();
        assert_eq!(keys(&log), typed, "no Enter");
        let boxed: Vec<Value> = aimed(&log);
        assert_eq!(
            boxed,
            [json!(SYMBOL), json!(43), json!(41)],
            "the button, Equities, the row"
        );
    }

    /// Legend highlights its first row, `FA` for a search of `F`: the steer clicks `F`'s own row, never Enter.
    #[tokio::test(start_paused = true)]
    async fn a_steer_takes_the_named_row_not_the_highlighted_one() {
        let look = Look::of(|sent| {
            let mut ns = chart(UNLINKED, "SPY");
            if sent.iter().any(|m| m["params"]["type"] == "mousePressed") {
                ns.push(search_box(40));
                ns.extend(popped(classes()));
            }
            if sent.iter().any(|m| m["params"]["type"] == "keyDown") {
                ns.push(node("menuitem", "FA Fabrinet", 60));
                ns.push(node("menuitem", "F Ford Motor", 61));
            }
            ns
        });
        let (cdp, log) = rig(look).await;
        page(&cdp).steer(0, "F", || true).await.unwrap();
        assert!(
            keys(&log).iter().all(|(_, k)| k != "Enter"),
            "{:?}",
            keys(&log)
        );
        let last = of(&log, "DOM.getBoxModel").last().unwrap()["backendNodeId"].clone();
        assert_eq!(last, json!(61));
    }

    #[tokio::test(start_paused = true)]
    async fn a_crypto_and_a_future_steer_type_what_legend_searches() {
        for (want, typed, row) in [
            ("BTC/USD:CXBITS", "btc", "BTC Bitcoin"),
            ("/MES", "/mes", "/MES Micro E-mini S&P 500"),
        ] {
            let (cdp, log) = rig(listing(Some(row))).await;
            page(&cdp).steer(0, want, || true).await.unwrap();
            let downs: String = keys(&log)
                .into_iter()
                .filter(|(t, _)| t == "keyDown")
                .map(|(_, k)| k)
                .collect();
            assert_eq!(downs, typed, "{want}");
        }
        let (cdp, _) = rig(listing(Some("BTCUSD Bitcoin USD"))).await;
        assert_eq!(
            page(&cdp).steer(0, "BTC/USD:CXBITS", || true).await,
            Err(Miss::NotThere(ROW)),
            "only the base's own row"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_futures_search_presses_the_class_types_and_leaves_the_search_open_unpicked() {
        let (cdp, log) = rig(listing(Some("/MES Micro E-mini S&P 500"))).await;
        page(&cdp).type_futures(0, " MES ", || true).await.unwrap();
        let boxed: Vec<Value> = aimed(&log);
        assert_eq!(
            boxed,
            [json!(SYMBOL), json!(44)],
            "the button, Futures: no row"
        );
        let all = keys(&log);
        let downs: String = (all.iter())
            .filter(|(t, _)| t == "keyDown")
            .map(|(_, k)| k.as_str())
            .collect();
        assert_eq!(downs, "mes");
        assert!(
            all.iter().all(|(_, k)| k != "Enter" && k != "Escape"),
            "left open: {all:?}"
        );

        let (cdp, log) = rig(listing(None)).await;
        let r = page(&cdp).type_futures(0, "mes", || false).await;
        assert_eq!(r, Err(Miss::NotThere(VISIBLE)));
        assert_eq!(keys(&log).last().unwrap().1, "Escape");

        let (cdp, log) = rig(listing(None)).await;
        for word in ["", "  ", "mes$", "A_B", "abcdefghijklmnopq"] {
            let r = page(&cdp).type_futures(0, word, || true).await;
            assert_eq!(r, Err(Miss::Refused), "{word:?}");
        }
        assert!(of(&log, "Input.dispatchKeyEvent").is_empty());
        assert!(of(&log, "DOM.getBoxModel").is_empty());
    }

    /// The comparing chart whose search lists an ETF (backend 60) and a pair (61) under `BTC` until a class button
    /// is pressed, then the pressed class's alone: Crypto the pair, Equities the ETF, Futures both.
    fn btc_search() -> Look {
        Look::of(|sent| {
            let mut ns = comparing_chart(sent);
            if !sent.iter().any(|m| m["params"]["type"] == "keyDown") {
                return ns;
            }
            let class = (sent.iter().rev())
                .filter(|m| m["method"] == "DOM.getBoxModel")
                .find_map(|m| m["params"]["backendNodeId"].as_i64())
                .filter(|b| (42..47).contains(b));
            let etf = node("menuitem", "BTC Grayscale Bitcoin Mini Trust ETF", 60);
            let pair = node("menuitem", "BTC Bitcoin", 61);
            match class {
                Some(45) => ns.push(pair),
                Some(43) => ns.push(etf),
                _ => ns.extend([etf, pair]),
            }
            ns
        })
    }

    #[tokio::test(start_paused = true)]
    async fn a_search_picks_within_the_asked_class() {
        let (cdp, log) = rig(btc_search()).await;
        page(&cdp)
            .compare(0, "BTC/USD:CXBITS", || true)
            .await
            .unwrap();
        let boxed: Vec<Value> = aimed(&log);
        assert_eq!(boxed[2..], [json!(45), json!(61)], "Crypto, then the pair");

        let (cdp, log) = rig(btc_search()).await;
        page(&cdp).compare(0, "BTC", || true).await.unwrap();
        let last = of(&log, "DOM.getBoxModel").last().unwrap()["backendNodeId"].clone();
        assert_eq!(last, json!(60), "Equities, then the ETF");

        let (cdp, _) = rig(btc_search()).await;
        let r = page(&cdp).compare(0, "/BTC", || true).await;
        assert_eq!(r, Err(Miss::NotThere(ROW)), "two rows under Futures");
    }

    #[test]
    fn the_comparison_controls_are_clickable_and_a_watchlists_add_symbol_is_not() {
        let ns = chart(UNLINKED, "SPY");
        assert!(clickable(&node("button", COMPARISONS_MENU, 30), &ns));
        assert!(clickable(&node("menuitem", ADD_SYMBOL, 31), &ns));
        assert!(clickable(&node("button", REMOVE_COMPARISON, 32), &ns));
        assert!(!clickable(&node("button", ADD_SYMBOL, 33), &ns));
        assert!(!clickable(&node("menuitem", "QQQ Invesco QQQ", 34), &ns));
    }

    #[test]
    fn a_class_button_is_clickable_only_while_the_search_is_open() {
        let mut ns = chart(UNLINKED, "SPY");
        for c in [EQUITIES, FUTURES, CRYPTO] {
            assert!(!clickable(&node("button", c, 43), &ns), "{c}");
        }
        let class = |c: &str| popped(vec![node("button", c, 43)]).remove(1);
        ns.push(search_box(40));
        for c in [EQUITIES, FUTURES, CRYPTO] {
            assert!(!clickable(&class(c), &ns), "{c}: no All, no popup");
        }
        ns.extend(popped(classes()));
        for c in [EQUITIES, FUTURES, CRYPTO] {
            assert!(clickable(&class(c), &ns), "{c}");
            assert!(!clickable(&node("button", c, 43), &ns), "{c}, elsewhere");
        }
        for c in ["All", "Indexes"] {
            assert!(!clickable(&class(c), &ns), "{c}");
        }
    }

    /// Taji's chart, then a layout tab and a list chooser named as class buttons, then the search popup once the
    /// symbol button is pressed: its textbox (40, focused once `focused` holds of what was sent), its class buttons
    /// (42 to 46) when `all` (else without `All`), and `/MES`'s row (41) once a character is typed.
    fn popup(all: bool, focused: fn(&[Value]) -> bool) -> Look {
        Look::of(move |sent| {
            let mut ns = within(&["root", "chart"], chart(UNLINKED, "SPY"));
            ns.extend(within(
                &["root", "tabs"],
                vec![node("button", FUTURES, 7), node("button", CRYPTO, 8)],
            ));
            if !sent.iter().any(|m| m["params"]["type"] == "mousePressed") {
                return ns;
            }
            let field = Node {
                focused: focused(sent),
                ..node("textbox", SEARCH, 40)
            };
            ns.extend(within(&["root"], vec![node("tooltip", "", POPUP)]));
            ns.extend(within(&["root", "900", "head"], vec![field]));
            let classes = classes().into_iter().filter(|c| all || c.name != ALL);
            ns.extend(within(&["root", "900", "classes"], classes.collect()));
            if sent.iter().any(|m| m["params"]["type"] == "keyDown") {
                ns.extend(within(
                    &["root", "900", "rows"],
                    vec![node("menuitem", "/MES Micro E-mini S&P 500", 41)],
                ));
            }
            ns
        })
    }

    /// A class button is the search popup's alone: a layout tab or a list chooser of its name, anywhere else on the
    /// page, is never pressed, and with no popup to scope it nothing is.
    #[tokio::test(start_paused = true)]
    async fn a_class_button_is_taken_inside_the_search_popup_alone() {
        let (cdp, log) = rig(popup(true, |_| true)).await;
        page(&cdp).steer(0, "/MES", || true).await.unwrap();
        assert_eq!(pressed(&log), [SYMBOL, 44, 41], "the popup's Futures");

        let (cdp, log) = rig(popup(true, |_| true)).await;
        page(&cdp).type_futures(0, "mes", || true).await.unwrap();
        assert_eq!(pressed(&log), [SYMBOL, 44]);
        let ns = page(&cdp).nodes().await.unwrap();
        for b in [7, 8] {
            let tab = ns.iter().find(|n| n.backend == b).unwrap();
            assert!(!clickable(tab, &ns), "{}", tab.name);
        }

        let (cdp, log) = rig(popup(false, |_| true)).await;
        assert!(page(&cdp).steer(0, "/MES", || true).await.is_err());
        assert_eq!(pressed(&log), [SYMBOL], "no class pressed");
    }

    /// Nothing is typed into a search box without its focus: one unfocused is pressed once, typed into once focused,
    /// and left with nothing typed when it stays unfocused.
    #[tokio::test(start_paused = true)]
    async fn a_search_is_typed_into_only_once_focused() {
        let pressed_box = |sent: &[Value]| {
            (sent.iter())
                .any(|m| m["method"] == "DOM.getBoxModel" && m["params"]["backendNodeId"] == 40)
        };
        let (cdp, log) = rig(popup(true, pressed_box)).await;
        page(&cdp).steer(0, "/MES", || true).await.unwrap();
        assert_eq!(
            pressed(&log),
            [SYMBOL, 40, 44, 41],
            "the box, then Futures and the row"
        );

        let (cdp, log) = rig(popup(true, |_| false)).await;
        assert!(page(&cdp).steer(0, "/MES", || true).await.is_err());
        assert_eq!(pressed(&log), [SYMBOL, 40]);
        assert!(
            keys(&log).iter().all(|(t, _)| t != "keyDown"),
            "nothing typed"
        );

        let (cdp, log) = rig(popup(true, |_| false)).await;
        assert!(page(&cdp).type_futures(0, "mes", || true).await.is_err());
        assert!(
            keys(&log).iter().all(|(t, _)| t != "keyDown"),
            "nothing typed"
        );
    }

    /// The pressed count of mouse presses sent.
    fn presses(log: &Log) -> usize {
        (of(log, "Input.dispatchMouseEvent").iter())
            .filter(|p| p["type"] == "mousePressed")
            .count()
    }

    /// The chart with its comparisons menu, a watchlist's own `Add symbol` and a layout tab named `Futures` beside it;
    /// `Add symbol` once the menu is pressed, the search once that is, and `row` once a character is typed. Its popup
    /// holds the class buttons and the row, its textbox elsewhere on the page (measured live 2026-12-22).
    fn comparing(row: Option<&'static str>) -> Look {
        Look::of(move |sent| {
            let mut ns = comparing_chart(sent);
            let typed = sent.iter().any(|m| m["params"]["type"] == "keyDown");
            if let (true, Some(row)) = (typed, row) {
                ns.extend(within(&["900"], vec![node("menuitem", row, 41)]));
            }
            ns
        })
    }

    #[tokio::test(start_paused = true)]
    async fn a_future_whose_name_has_a_never_word_is_compared() {
        let row = "/RTY E-mini Russell 2000 Index Futures";
        let (cdp, log) = rig(comparing(Some(row))).await;
        page(&cdp).compare(0, "/RTY", || true).await.unwrap();
        assert_eq!(
            pressed(&log),
            [30, 31, 44, 41],
            "the menu, Add symbol, the popup's Futures and never the layout tab, the row"
        );
    }

    /// A comparisons menu that closes before its `Add symbol` is pressed is opened again, three times at most.
    #[tokio::test(start_paused = true)]
    async fn a_comparisons_menu_that_closes_first_is_opened_again() {
        const ADD: i64 = 31;
        for (closes, added) in [(1, true), (2, true), (3, false)] {
            let look = Look {
                boxed: Box::new(move |sent, node| {
                    let asks = (sent.iter())
                        .filter(|m| m["method"] == "DOM.getBoxModel")
                        .filter(|m| m["params"]["backendNodeId"] == ADD)
                        .count();
                    node != ADD || asks > closes
                }),
                ..comparing(Some("QQQ Invesco QQQ"))
            };
            let (cdp, log) = rig(look).await;
            let r = page(&cdp).compare(0, "QQQ", || true).await;
            assert_eq!(r.is_ok(), added, "closes {closes} times: {r:?}");
            let escapes = keys(&log).iter().filter(|(_, k)| k == "Escape").count();
            assert!(escapes >= closes, "each closed menu escaped");
        }
    }

    /// Legend replaces a search's first rows with the refined ones: the row clicked is one that stayed.
    #[tokio::test(start_paused = true)]
    async fn a_search_row_the_refined_results_replace_is_not_clicked() {
        let (cdp, log) = rig(Look::of(|sent| {
            let mut ns = comparing_chart(sent);
            let mut presses = 0;
            // The trees read since the class was pressed, the third press.
            let read = (sent.iter())
                .skip_while(|m| {
                    presses += usize::from(m["params"]["type"] == "mousePressed");
                    presses < 3
                })
                .filter(|m| m["method"] == "Accessibility.getFullAXTree")
                .count();
            if read > 0 {
                ns.push(node(
                    "menuitem",
                    "QQQ Example",
                    if read == 1 { 41 } else { 42 },
                ));
            }
            ns
        }))
        .await;
        page(&cdp).compare(0, "QQQ", || true).await.unwrap();
        assert_eq!(pressed(&log).last(), Some(&42));
    }

    /// [`comparing`] without a row.
    fn comparing_chart(sent: &[Value]) -> Vec<Node> {
        let mut ns = within(&["w"], chart(UNLINKED, "/MESH27"));
        ns.push(within(&["w"], vec![node("button", COMPARISONS_MENU, 30)]).remove(0));
        ns.push(within(&["wl"], vec![node("button", ADD_SYMBOL, 50)]).remove(0));
        ns.push(within(&["tabs"], vec![node("button", FUTURES, 7)]).remove(0));
        let pressed = (sent.iter())
            .filter(|m| m["params"]["type"] == "mousePressed")
            .count();
        if pressed >= 1 {
            ns.push(node("menuitem", ADD_SYMBOL, 31));
        }
        if pressed >= 2 {
            ns.push(search_box(40));
            ns.extend(popped(classes()));
        }
        ns
    }

    #[tokio::test(start_paused = true)]
    async fn a_comparison_is_added_through_the_menu_and_its_row_clicked_only_when_listed_and_visible()
     {
        let (cdp, log) = rig(comparing(Some("QQQ Invesco QQQ"))).await;
        page(&cdp).compare(0, "QQQ", || true).await.unwrap();
        assert_eq!(presses(&log), 4, "the menu, Add symbol, the class, the row");
        let downs: String = (keys(&log).into_iter())
            .filter(|(t, _)| t == "keyDown")
            .map(|(_, k)| k)
            .collect();
        assert_eq!(downs, "qqq", "no Enter");
        let boxed: Vec<Value> = aimed(&log);
        assert_eq!(
            boxed,
            [json!(30), json!(31), json!(43), json!(41)],
            "never the watchlist's"
        );

        let (cdp, log) = rig(comparing(None)).await;
        let r = page(&cdp).compare(0, "QQQ", || true).await;
        assert_eq!(r, Err(Miss::NotThere(ROW)));
        assert_eq!(presses(&log), 3);
        assert_eq!(keys(&log).last().unwrap().1, "Escape");

        let (cdp, log) = rig(comparing(Some("QQQ Invesco QQQ"))).await;
        let r = page(&cdp).compare(0, "QQQ", || false).await;
        assert_eq!(r, Err(Miss::NotThere(VISIBLE)));
        assert_eq!(presses(&log), 3, "the row not clicked");
        assert_eq!(keys(&log).last().unwrap().1, "Escape");
    }

    /// The chart comparing QQQ and BTC, each entry with its Delete comparison; QQQ's shows once the mouse has
    /// moved, and goes with its entry once pressed. A watchlist row named QQQ sits outside the chart.
    pub(crate) fn compared_page() -> Look {
        Look::of(|sent| {
            let mut ns = within(&["w", "hdr"], chart(UNLINKED, "/MESH27"));
            ns.extend(within(
                &["w", "cmp", "b"],
                vec![
                    node("StaticText", "BTC", 40),
                    node("button", REMOVE_COMPARISON, 41),
                ],
            ));
            ns.extend(within(
                &["wl"],
                vec![node("button", "Blue", 51), node("button", "QQQ", 50)],
            ));
            let moved = sent.iter().any(|m| m["params"]["type"] == "mouseMoved");
            let pressed = sent.iter().any(|m| m["params"]["type"] == "mousePressed");
            if !pressed {
                ns.extend(within(
                    &["w", "cmp", "q"],
                    vec![node("StaticText", "QQQ", 30)],
                ));
                if moved {
                    ns.extend(within(
                        &["w", "cmp", "q"],
                        vec![node("button", REMOVE_COMPARISON, 31)],
                    ));
                }
            }
            ns
        })
    }

    /// Of what the page streams, a chart's comparisons are the entries it lists: not its own symbol, a symbol of
    /// another widget, nor an equity, whose ticker (`V`) can read as a figure's label.
    #[tokio::test]
    async fn a_charts_comparisons_are_the_entries_it_lists() {
        let (cdp, _log) = rig(compared_page()).await;
        let mut ns = page(&cdp).nodes().await.unwrap();
        ns.extend(within(
            &["w", "legend"],
            vec![node("StaticText", "V", 60), node("StaticText", "/MES", 61)],
        ));
        let streamed = ["/MES", "/ES", "BTC/USD:CXBITS", "V"].map(String::from);
        assert_eq!(
            comparisons(&ns, 0, &BTreeSet::from(streamed)),
            ["BTC/USD:CXBITS"]
        );
    }

    #[test]
    fn only_a_comparisons_own_delete_is_clickable_and_the_symbol_button_is_no_entry() {
        let ns = chart(UNLINKED, "SPY");
        for name in ["Delete widget", "Delete layout", "Delete", "Delete all"] {
            assert!(never_name(name), "{name}");
            assert!(!clickable(&node("button", name, 60), &ns), "{name}");
        }
        assert!(!never_name(REMOVE_COMPARISON));
        let mut ns = chart(UNLINKED, "SPY");
        let symbol = symbol_button(&ns, 0).unwrap().1.id.clone();
        let mut inside = node("StaticText", "SPY", 61);
        inside.path = vec![symbol];
        ns.push(inside);
        assert!(compared(&ns, 0, "SPY").is_none());
    }

    #[test]
    fn another_entrys_remove_is_never_taken_while_this_ones_is_not_drawn() {
        let mut ns = within(&["w", "hdr"], chart(UNLINKED, "/MESH27"));
        ns.extend(within(
            &["w", "cmp", "b"],
            vec![
                node("StaticText", "BTC", 40),
                node("button", REMOVE_COMPARISON, 41),
            ],
        ));
        ns.extend(within(
            &["w", "cmp", "q"],
            vec![node("StaticText", "QQQ", 30)],
        ));
        let (entry, widget) = compared(&ns, 0, "QQQ").unwrap();
        assert_eq!(entry.backend, 30);
        assert!(remover(&ns, entry, widget, REMOVE_COMPARISON).is_none());
        let (btc, _) = compared(&ns, 0, "BTC/USD:CXBITS").unwrap();
        assert_eq!(
            remover(&ns, btc, widget, REMOVE_COMPARISON).map(|r| r.backend),
            Some(41)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_comparison_is_removed_by_hovering_its_entry_then_pressing_its_own_remove() {
        let (cdp, log) = rig(compared_page()).await;
        page(&cdp).uncompare(0, "QQQ").await.unwrap();
        assert_eq!(presses(&log), 1);
        let boxed: Vec<Value> = aimed(&log);
        assert_eq!(
            boxed,
            [json!(30), json!(31)],
            "its entry hovered, its own remove pressed"
        );

        let (cdp, log) = rig(compared_page()).await;
        assert_eq!(
            page(&cdp).uncompare(0, "ETH/USD:CXBITS").await,
            Err(Miss::NotThere(COMPARED))
        );
        assert!(of(&log, "Input.dispatchMouseEvent").is_empty());
    }

    /// Legend's own reload, or Taji's once its page answers, leaves a moment with no chart drawn, or not each of them.
    #[tokio::test(start_paused = true)]
    async fn a_steer_waits_for_its_chart_to_be_drawn_again() {
        let (cdp, log) = rig(Look::of(|sent| {
            let reads = (sent.iter())
                .filter(|m| m["method"] == "Accessibility.getFullAXTree")
                .count();
            let mut ns = Vec::new();
            if reads > 2 {
                ns = within(&["root", "a"], chart(UNLINKED, "SPY"));
            }
            if reads > 4 {
                let second = vec![
                    node("button", UNLINKED, 20),
                    node("button", "QQQ", 21),
                    node("button", SELECT_INTERVAL, 22),
                ];
                ns.extend(within(&["root", "b"], second));
            }
            ns
        }))
        .await;
        // No search opens on this page, so the steer ends at the one its second chart's button should have.
        let steered = page(&cdp).steer(1, "AAPL", || true).await;
        assert_eq!(pressed(&log), [21], "{steered:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_linked_chart_is_unlinked_before_a_steer() {
        let (cdp, log) = rig(Look::of(|sent| {
            match sent
                .iter()
                .filter(|m| m["params"]["type"] == "mousePressed")
                .count()
            {
                0 => chart("Green", "MSFT"),
                1 => {
                    let mut ns = chart("Green", "MSFT");
                    ns.push(node("menuitem", UNLINK, 9));
                    ns
                }
                _ => chart(UNLINKED, "MSFT"),
            }
        }))
        .await;
        let ns = page(&cdp).unlinked(0).await.unwrap();
        assert_eq!(check(&ns, 0), Ok(()));
        assert_eq!(of(&log, "Input.dispatchMouseEvent").len(), 6);
    }

    #[tokio::test(start_paused = true)]
    async fn a_layout_is_read_once_its_chart_has_drawn() {
        let (cdp, _) = rig(Look::of(|sent| {
            let reads = sent
                .iter()
                .filter(|m| m["method"] == "Accessibility.getFullAXTree")
                .count();
            if reads < 3 {
                Vec::new()
            } else {
                chart(UNLINKED, "SPY")
            }
        }))
        .await;
        let nodes = page(&cdp).settled().await.unwrap();
        assert_eq!(symbol_buttons(&nodes).len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_dialog_after_a_click_is_escaped_and_reported() {
        let (cdp, log) = rig(Look::of(|sent| {
            let mut ns = vec![node("button", ADD_CHART, 5)];
            if sent.iter().any(|m| m["params"]["type"] == "mousePressed") {
                ns.push(node("dialog", "", 6));
            }
            ns
        }))
        .await;
        assert_eq!(page(&cdp).add_chart().await, Err(Miss::Dialog));
        assert_eq!(of(&log, "Input.dispatchMouseEvent").len(), 3);
        assert_eq!(
            keys(&log),
            [
                ("rawKeyDown".to_string(), "Escape".to_string()),
                ("keyUp".to_string(), "Escape".to_string())
            ]
        );
    }

    /// Taji's layout as Legend draws it: a watchlist first in tree order, its first row a ticker right after its
    /// link button, then the chart, then a second watchlist linked Blue.
    fn layout() -> Vec<Node> {
        let mut ns = within(
            &["root", "watchlist"],
            vec![
                node("button", UNLINKED, 30),
                node("button", "AAPL", 31),
                node("button", "Taji", 32),
                node("button", "MSFT", 33),
                node("button", ADD_SYMBOL, 34),
            ],
        );
        ns.extend(within(&["root", "chart"], chart(UNLINKED, "SPY")));
        ns.extend(within(
            &["root", "watchlist 2"],
            vec![node("button", "Blue", 40), node("button", "QQQ", 41)],
        ));
        ns
    }

    #[tokio::test(start_paused = true)]
    async fn a_watchlist_row_named_like_a_symbol_never_matches_the_charts_symbol_button() {
        let (cdp, _) = rig(Look::of(|_| layout())).await;
        let ns = page(&cdp).nodes().await.unwrap();
        let pairs: Vec<(i64, i64)> = (symbol_buttons(&ns).iter())
            .map(|(l, s)| (l.backend, s.backend))
            .collect();
        assert_eq!(pairs, [(LINK, SYMBOL)]);
        assert_eq!(symbol_button(&ns, 0).unwrap().1.name, "SPY");
        assert_eq!(check(&ns, 0), Ok(()));
        for row in [31, 33, 41] {
            let row = ns.iter().find(|n| n.backend == row).unwrap();
            assert!(!clickable(row, &ns), "{}", row.name);
        }
        assert!(shows_list(&ns, "Taji") && !shows_list(&ns, "Taji 2"));

        // With no tree to scope by, no button is taken for the chart's.
        let flat: Vec<Node> = (ns.into_iter())
            .map(|n| Node {
                path: Vec::new(),
                ..n
            })
            .collect();
        assert!(symbol_button(&flat, 0).is_err());
    }

    /// Taji's chart and two watchlist widgets, A's chooser reading `a` and B's `b`, B's first row `row`.
    fn two_widgets(a: &str, b: &str, row: &str) -> Vec<Node> {
        let mut ns = within(&["root", "chart"], chart(UNLINKED, "SPY"));
        ns.extend(within(
            &["root", "a"],
            vec![
                node("button", UNLINKED, 30),
                node("button", "AAPL", 31),
                node("button", a, 32),
            ],
        ));
        ns.extend(within(
            &["root", "b"],
            vec![
                node("button", "Blue", 40),
                node("button", row, 41),
                node("button", b, 42),
            ],
        ));
        ns.extend(within(&["root", "a"], vec![node("button", ADD_SYMBOL, 33)]));
        ns.extend(within(&["root", "b"], vec![node("button", ADD_SYMBOL, 43)]));
        ns
    }

    /// The only chooser Taji clicks is the one a widget fell to, named for another list on the account; never a
    /// chart's button, a row, a name it cannot tell apart, or a never word.
    #[test]
    fn only_a_fallen_widgets_chooser_is_taken() {
        let lists = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let fell =
            |ns: &[Node], names: &[&str]| fallen(ns, "Taji 2", &lists(names)).map(|n| n.backend);
        let all = ["Taji", "Taji 2", "foo", "SPY", "AAPL", "Buy the dip"];
        assert_eq!(fell(&two_widgets("Taji", "foo", "MSFT"), &all), Some(42));
        assert_eq!(
            fell(&two_widgets("Taji", "foo", "MSFT"), &["Taji"]),
            None,
            "not a list"
        );
        // A list named like a ticker, a link colour or a control: never taken, the chart's buttons included.
        let named = ["Taji", "Taji 2", "SPY", "Blue", ADD_WIDGETS];
        for b in ["SPY", "Blue", ADD_WIDGETS] {
            assert_eq!(fell(&two_widgets("Taji", b, "MSFT"), &named), None, "{b}");
        }
        // A list named like a row, or with a never word: never taken.
        assert_eq!(fell(&two_widgets("Taji", "AAPL", "MSFT"), &all), None);
        assert_eq!(
            fell(&two_widgets("Taji", "Buy the dip", "MSFT"), &all),
            None
        );
        // Two widgets on one of the person's lists: the first.
        assert_eq!(fell(&two_widgets("foo", "foo", "MSFT"), &all), Some(32));
        // Two names it could be: neither.
        let mut two = two_widgets("Taji", "foo", "MSFT");
        two.extend(within(&["root", "b"], vec![node("button", "bar", 60)]));
        assert_eq!(fell(&two, &["foo", "bar"]), None);
        // Fallen to Taji's other list: one of the two reading it; one alone is its own widget's.
        assert_eq!(fell(&two_widgets("Taji", "Taji", "MSFT"), &all), Some(32));
        let mut one = within(&["root", "chart"], chart(UNLINKED, "SPY"));
        one.extend(within(
            &["root", "a"],
            vec![node("button", "Taji", 32), node("button", ADD_SYMBOL, 33)],
        ));
        assert_eq!(fell(&one, &all), None);
        // Shown already, or no chart to scope by.
        assert_eq!(fell(&two_widgets("Taji", "Taji 2", "MSFT"), &all), None);
        let flat: Vec<Node> = (two_widgets("Taji", "foo", "MSFT").into_iter())
            .map(|n| Node {
                path: Vec::new(),
                ..n
            })
            .collect();
        assert_eq!(fell(&flat, &all), None);

        // `press` takes no chooser and no button named for Taji's list; the menu item named for it, it does.
        let ns = two_widgets("Taji", "foo", "MSFT");
        assert!(!clickable(&ns[8], &ns) && !clickable(&ns[5], &ns));
        assert!(clickable(&node("menuitemradio", "Taji 2", 50), &ns));
        assert!(!clickable(&node("menuitemradio", "foo", 51), &ns));
    }

    /// With the account's lists, the closed list takes a watchlist widget's chooser named for one, and nothing else
    /// so named: not a row, a link colour, a never word, or a button outside every watchlist widget.
    #[test]
    fn a_chooser_named_for_a_list_is_on_the_closed_list() {
        let lists = ["Taji", "Taji 2", "foo"].map(String::from);
        let ns = two_widgets("Taji", "foo", "MSFT");
        assert!(clickable_with(&ns[8], &ns, &lists) && clickable_with(&ns[5], &ns, &lists));
        assert!(!clickable_with(&ns[8], &ns, &lists[..2]), "not a list");
        let rows = ["MSFT", "Blue", "Buy the dip"].map(String::from);
        for (n, ns) in [
            (7, two_widgets("Taji", "foo", "MSFT")),
            (8, two_widgets("Taji", "Blue", "MSFT")),
            (8, two_widgets("Taji", "Buy the dip", "MSFT")),
        ] {
            assert!(!clickable_with(&ns[n], &ns, &rows), "{}", ns[n].name);
        }
        let tabbed = tabbed(true);
        assert_eq!(tabbed[0].name, "Taji");
        assert!(
            !clickable_with(&tabbed[0], &tabbed, &lists),
            "the layout tab"
        );
    }

    /// A button in a widget's row named for the list the other widget fell to is no chooser, though it comes first.
    #[tokio::test(start_paused = true)]
    async fn a_row_button_named_like_a_list_is_no_chooser() {
        let lists = ["Taji", "Taji 2", "foo"].map(String::from);
        let (cdp, _) = rig(Look::of(|_| {
            let mut ns = two_widgets("Taji", "foo", "MSFT");
            let row = within(&["root", "a"], vec![node("row", "", 34)]);
            let cell = within(&["root", "a", "34"], vec![node("button", "foo", 35)]);
            ns.splice(3..3, row.into_iter().chain(cell));
            ns
        }))
        .await;
        let ns = page(&cdp).nodes().await.unwrap();
        assert_eq!(fallen(&ns, "Taji 2", &lists).map(|n| n.backend), Some(42));
        let cell = ns.iter().find(|n| n.backend == 35).unwrap();
        assert!(!clickable_with(cell, &ns, &lists));
    }

    /// Legend's live layout: its layout tab named "Taji" outside the chart and every widget; widget A (unless
    /// `!with_a`) on "Taji", widget B fallen to "foo", each chooser beside its widget's Add symbol button.
    fn tabbed(with_a: bool) -> Vec<Node> {
        let mut ns = within(&["root", "tabs"], vec![node("button", "Taji", 8)]);
        ns.extend(within(&["root", "chart"], chart(UNLINKED, "SPY")));
        for (k, list) in [(3, "Taji"), (4, "foo")]
            .into_iter()
            .skip(usize::from(!with_a))
        {
            let w = format!("widget {k}");
            ns.extend(within(
                &["root", &w, "bar"],
                vec![node("button", ADD_SYMBOL, k * 10)],
            ));
            ns.extend(within(
                &["root", &w, "head"],
                vec![node("button", list, k * 10 + 1)],
            ));
            ns.extend(within(
                &["root", &w, "rows"],
                vec![node("button", "AAPL", k * 10 + 2)],
            ));
        }
        ns
    }

    /// A button outside the chart and every watchlist widget (Legend's layout tab) is no widget's chooser.
    #[test]
    fn a_layout_tab_named_like_a_list_is_no_chooser() {
        let lists = ["Taji", "Taji 2", "foo"].map(String::from);
        let ns = tabbed(true);
        assert_eq!(fallen(&ns, "Taji 2", &lists).map(|n| n.backend), Some(41));
        assert!(shows_list(&ns, "Taji") && !shows_list(&ns, "Taji 2"));
        assert!(!shows_list(&tabbed(false), "Taji"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_repick_with_no_fallen_widget_or_no_item_clicks_nothing_more() {
        let lists = vec!["Taji".to_string(), "Taji 2".to_string(), "foo".to_string()];
        let (cdp, log) = rig(Look::of(|_| two_widgets("Taji", "Taji 2", "MSFT"))).await;
        assert_eq!(
            page(&cdp).repick("Taji 2", &lists).await,
            Err(Miss::NotThere(CHOOSER))
        );
        assert!(of(&log, "Input.dispatchMouseEvent").is_empty());

        // The chooser opens no item for the list: Escape, and the one press.
        let (cdp, log) = rig(Look::of(|_| two_widgets("Taji", "foo", "MSFT"))).await;
        assert_eq!(
            page(&cdp).repick("Taji 2", &lists).await,
            Err(Miss::NotThere(LIST_ITEM))
        );
        let pressed: Vec<Value> = aimed(&log);
        assert_eq!(pressed, [json!(42)]);
        assert_eq!(keys(&log).last().unwrap().1, "Escape");
    }

    /// Add Widgets; its watchlist entry once pressed; after the entry, a watchlist widget on `list`.
    fn widgets(list: &'static str) -> Look {
        Look::of(move |sent| {
            let presses = (sent.iter())
                .filter(|m| m["params"]["type"] == "mousePressed")
                .count();
            let mut ns = within(&["root", "chart"], chart(UNLINKED, "SPY"));
            ns.push(node("button", ADD_WIDGETS, 5));
            match presses {
                0 => {}
                1 => ns.push(node("button", ADD_WATCHLIST, 6)),
                _ => ns.extend(within(
                    &["root", "watchlist"],
                    vec![
                        node("button", UNLINKED, 30),
                        node("button", list, 32),
                        node("button", ADD_SYMBOL, 33),
                    ],
                )),
            }
            ns
        })
    }

    #[tokio::test(start_paused = true)]
    async fn a_watchlist_is_added_through_add_widgets_and_counted_once_it_shows_its_list() {
        let (cdp, log) = rig(widgets("Taji")).await;
        page(&cdp).add_watchlist("Taji").await.unwrap();
        let pressed: Vec<Value> = aimed(&log);
        assert_eq!(pressed, [json!(5), json!(6)]);
        assert!(keys(&log).is_empty());

        // A widget that opens on another list is not counted.
        let (cdp, log) = rig(widgets("My First List")).await;
        assert_eq!(
            page(&cdp).add_watchlist("Taji").await,
            Err(Miss::NotThere(BOUND))
        );
        assert_eq!(keys(&log).last().unwrap().1, "Escape");
    }

    /// An expiry reading its implied volatility and expected move.
    pub(crate) const EXPIRY_IV: &str = "3D Mon Dec 21 32.1% (±4.50)";

    /// A page with Taji's chart, a watchlist holding its own `Settings` and `Green` link, and, once `chain`, the chain
    /// as the real page nests it: the link and symbol buttons in a header, the filter and `Settings` one node
    /// further in, the body (an expiry reading `expiry`, a Bid cell, `Trade`) a subtree beside the header.
    pub(crate) fn chained(chain: bool, link: &str, expiry: &str) -> Vec<Node> {
        let mut ns = within(&["root", "chart"], chart(UNLINKED, "SPY"));
        ns.push(node("button", ADD_WIDGETS, 5));
        ns.extend(within(
            &["root", "watchlist"],
            vec![node("button", "Green", 50), node("button", SETTINGS, 51)],
        ));
        if chain {
            ns.extend(within(
                &["root", "chain", "top", "head"],
                vec![node("button", link, 40), node("button", "AAPL", 41)],
            ));
            ns.extend(within(
                &["root", "chain", "top", "head", "bar"],
                vec![node("button", SETTINGS, 42), node("button", FILTER, 43)],
            ));
            ns.extend(within(
                &["root", "chain", "body"],
                vec![
                    node("button", expiry, 44),
                    node("button", "Bid 1.23", 45),
                    node("button", "Trade", 46),
                ],
            ));
        }
        ns
    }

    /// The filter menu: its days group's `All` first, then its strikes group's, and `Done`.
    fn filter_menu() -> Vec<Node> {
        let group = |id: &str, name: &str, backend: i64| Node {
            id: id.into(),
            ..node("radiogroup", name, backend)
        };
        let mut ns = within(
            &["root", "pop"],
            vec![group("days", "Days to expiration", 60)],
        );
        ns.extend(within(
            &["root", "pop", "days"],
            vec![node("radio", ALL, 61)],
        ));
        ns.extend(within(
            &["root", "pop"],
            vec![group("strikes", STRIKES, 62)],
        ));
        ns.extend(within(
            &["root", "pop", "strikes"],
            vec![node("radio", ALL, 63)],
        ));
        ns.extend(within(&["root", "pop"], vec![node("button", DONE, 64)]));
        ns
    }

    /// The page through a chain's build, by presses so far: Add Widgets, its chain entry, the chain's link button,
    /// `Secondary Foreground Unlinked`, the filter, the strikes' `All`, `Done`, the chain's `Settings`, the IV toggle.
    pub(crate) fn chain_build() -> Look {
        Look::of(|sent| {
            let presses = (sent.iter())
                .filter(|m| m["params"]["type"] == "mousePressed")
                .count();
            let plain = "3D Mon Dec 21";
            let mut ns = chained(
                presses >= 2,
                if presses < 4 { "Green" } else { UNLINKED },
                plain,
            );
            match presses {
                1 => ns.push(node("button", ADD_CHAIN, 6)),
                3 => ns.push(node("menuitem", UNLINK, 9)),
                5 | 6 => ns.extend(filter_menu()),
                8 => ns.extend(within(
                    &["root", "menu"],
                    vec![
                        node("menuitemcheckbox", SHOW_IV, 70),
                        node("menuitem", "Delete widget", 71),
                    ],
                )),
                9.. => ns = chained(true, UNLINKED, EXPIRY_IV),
                _ => {}
            }
            ns
        })
    }

    #[tokio::test(start_paused = true)]
    async fn a_chain_is_added_unlinked_on_all_strikes_with_its_iv_each_control_its_own() {
        let (cdp, log) = rig(chain_build()).await;
        page(&cdp).add_chain().await.unwrap();
        let pressed: Vec<Value> = aimed(&log);
        // Add Widgets, entry, link, unlink, filter, strikes' All, Done, chain's Settings, Show IV.
        let order = [5, 6, 40, 9, 43, 63, 64, 42, 70];
        assert_eq!(pressed, order.map(|b| json!(b)));
        assert!(keys(&log).is_empty());
    }

    /// A chain an earlier layout holds is set as an added one is; its IV already on, though no expiry reads one yet,
    /// is never clicked off.
    #[tokio::test(start_paused = true)]
    async fn a_chain_already_there_shows_its_iv_and_never_loses_it() {
        for on in [false, true] {
            let look = Look::of(move |sent| {
                let presses = (sent.iter())
                    .filter(|m| m["params"]["type"] == "mousePressed")
                    .count();
                let name = if presses >= 5 {
                    EXPIRY_IV
                } else {
                    "3D Mon Dec 21"
                };
                let mut ns = chained(true, UNLINKED, name);
                match presses {
                    1 | 2 => ns.extend(filter_menu()),
                    4 => ns.extend(within(
                        &["root", "menu"],
                        vec![Node {
                            checked: on,
                            ..node("menuitemcheckbox", SHOW_IV, 70)
                        }],
                    )),
                    _ => {}
                }
                ns
            });
            let (cdp, log) = rig(look).await;
            let ns = page(&cdp).nodes().await.unwrap();
            page(&cdp).set_chain(ns).await.unwrap();
            // Filter, strikes' All, Done, chain's Settings, then Show IV only where it is off.
            let order: &[i64] = if on {
                &[43, 63, 64, 42]
            } else {
                &[43, 63, 64, 42, 70]
            };
            assert_eq!(pressed(&log), order, "on: {on}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_chain_already_unlinked_is_left_and_one_not_unlinked_is_escaped() {
        let (cdp, log) = rig(Look::of(|_| chained(true, UNLINKED, "3D Mon Dec 21"))).await;
        let ns = page(&cdp).nodes().await.unwrap();
        assert!(!chain_linked(&ns));
        page(&cdp).chain_unlinked(ns).await.unwrap();
        assert!(of(&log, "DOM.getBoxModel").is_empty());

        // The menu's item pressed, the button still reads Green.
        let stuck = Look::of(|sent| {
            let presses = (sent.iter())
                .filter(|m| m["params"]["type"] == "mousePressed")
                .count();
            let mut ns = chained(true, "Green", "3D Mon Dec 21");
            if presses == 1 {
                ns.push(node("menuitem", UNLINK, 9));
            }
            ns
        });
        let (cdp, log) = rig(stuck).await;
        let ns = page(&cdp).nodes().await.unwrap();
        assert!(chain_linked(&ns));
        assert_eq!(
            page(&cdp).chain_unlinked(ns).await.err(),
            Some(Miss::NotThere("an unlinked chain"))
        );
        assert_eq!(keys(&log).last().unwrap().1, "Escape");
    }

    /// The chain's own controls, its symbol button among them, are clickable only inside its subtree; a cell, `Trade`,
    /// `Delete widget` and the days group's `All` never are.
    #[test]
    fn only_the_chains_own_controls_are_clickable() {
        let mut ns = chained(
            true,
            "Green",
            "12D Fri Jan 15, 2027 30.2% (±7.10) Earnings Jan 20",
        );
        ns.extend(filter_menu());
        ns.push(node("menuitemcheckbox", SHOW_IV, 70));
        ns.push(node("menuitem", "Delete widget", 71));
        let at = |b: i64| ns.iter().find(|n| n.backend == b).unwrap();
        for b in [40, 41, 42, 43, 44, 63, 64, 70] {
            assert!(clickable(at(b), &ns), "{}", at(b).name);
        }
        // The watchlist's link and Settings, a Bid cell, Trade, the days' All, Delete widget.
        for b in [50, 51, 45, 46, 61, 71] {
            assert!(!clickable(at(b), &ns), "{}", at(b).name);
        }
        // An expiry-shaped name outside the chain; Done with no filter open.
        let outside = node("button", "3D Mon Dec 21", 80);
        assert!(!clickable(&outside, &ns));
        let closed = chained(true, "Green", "3D Mon Dec 21");
        assert!(!clickable(&node("button", DONE, 64), &closed));
        // Two chains: neither's controls.
        let mut two = closed.clone();
        two.extend(within(
            &["root", "chain2"],
            vec![
                node("button", UNLINKED, 92),
                node("button", FILTER, 90),
                node("button", SETTINGS, 91),
            ],
        ));
        assert!(chain_scope(&two).is_none());
        assert!(!clickable(&two[two.len() - 2], &two));
    }

    /// A widget beside the chain with a link button and no `Settings` is outside the chain's scope.
    #[test]
    fn the_chain_scope_holds_one_link_button() {
        let mut ns = within(&["root", "chart"], chart(UNLINKED, "SPY"));
        ns.extend(within(
            &["root", "watchlist"],
            vec![node("button", "Green", 50), node("button", SETTINGS, 51)],
        ));
        ns.extend(within(
            &["root", "pane", "chain"],
            vec![
                node("button", "Blue", 40),
                node("button", "AAPL", 41),
                node("button", SETTINGS, 42),
                node("button", FILTER, 43),
            ],
        ));
        ns.extend(within(
            &["root", "pane", "news"],
            vec![node("button", "Orange", 80), node("button", "MSFT", 81)],
        ));
        assert_eq!(
            chain_scope(&ns),
            Some(&["root", "pane", "chain"].map(String::from)[..])
        );
        assert_eq!(chain_link(&ns).map(|n| n.backend), Some(40));
        assert_eq!(chain_symbol(&ns).map(|n| n.backend), Some(41));
        assert!(!clickable(&ns[ns.len() - 2], &ns) && !clickable(&ns[ns.len() - 1], &ns));
    }

    #[test]
    fn an_expiry_reads_by_its_days_and_date() {
        for name in [
            "0D Fri Dec 18",
            "3D Mon Dec 21 32.1% (±4.50)",
            "400D Fri Jan 21, 2028",
            "7D Fri Dec 25 Ex-div Dec 23",
        ] {
            assert!(expiry(name), "{name}");
        }
        for name in [
            "D Mon Dec 21",
            "3D Monday Dec 21",
            "3D Mon Dec 123",
            "Bid 1.23",
            "3D",
            "AD Mon Dec 1",
            "3D Mon Dex 21",
        ] {
            assert!(!expiry(name), "{name}");
        }
    }

    #[test]
    fn an_expiry_matches_a_date_by_its_weekday_month_day_and_any_year_shown() {
        let date = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap();
        assert!(expiry_on("6D Thu Dec 24 31.0% (±5.20)", date(2026, 12, 24)));
        assert!(expiry_on("26D Fri Jan 15, 2027", date(2027, 1, 15)));
        assert!(expiry_on(
            "26D Fri Jan 15, 2027 30.2% (±7.10)",
            date(2027, 1, 15)
        ));
        assert!(expiry_on(
            "26D Fri Jan 15, 2027 Earnings Jan 15",
            date(2027, 1, 15)
        ));
        assert!(expiry_on(
            "6D Thu Dec 24 Earnings Dec 24",
            date(2026, 12, 24)
        ));
        assert!(!expiry_on("26D Fri Jan 15, 2027", date(2027, 1, 14)));
        assert!(
            !expiry_on("6D Thu Dec 24", date(2026, 12, 23)),
            "another day"
        );
        assert!(
            !expiry_on("6D Fri Dec 24", date(2026, 12, 24)),
            "another weekday"
        );
        assert!(
            !expiry_on("390D Fri Jan 15, 2028", date(2027, 1, 15)),
            "another year"
        );
    }

    /// The chain's expiries: Mon Dec 21, Thu Dec 24 (its IV shown) and Fri Jan 15, 2027.
    const EXPIRIES: [(&str, i64); 3] = [
        ("3D Mon Dec 21", 44),
        ("6D Thu Dec 24 31.0% (±5.20)", 48),
        ("26D Fri Jan 15, 2027", 49),
    ];

    /// Taji's page with its unlinked chain on `symbol`: with the expiry `open` (by backend), the expiries up to it, then
    /// its row's price cells (`gridcell`s 45 and 47) around its Bid and Ask buttons (46, 53), a level below, pushing the
    /// later expiries out of the list; else every expiry. The search, its classes (92 to 96) and, once `typed`, its row (98) when
    /// `search`. A watchlist row and the chart read like a chain's symbol.
    fn chain_view(symbol: &str, open: Option<i64>, search: bool, typed: &str) -> Vec<Node> {
        let mut ns = within(&["root", "chart"], chart(UNLINKED, "SPY"));
        ns.extend(within(
            &["root", "watchlist"],
            vec![
                node("button", "Green", 50),
                node("button", SETTINGS, 51),
                node("button", "QQQ", 52),
            ],
        ));
        ns.extend(within(
            &["root", "chain", "top", "head"],
            vec![node("button", UNLINKED, 40), node("button", symbol, 41)],
        ));
        ns.extend(within(
            &["root", "chain", "top", "head", "bar"],
            vec![node("button", SETTINGS, 42), node("button", FILTER, 43)],
        ));
        let shown = match EXPIRIES.iter().position(|(_, b)| Some(*b) == open) {
            Some(i) => &EXPIRIES[..=i],
            None => &EXPIRIES[..],
        };
        let body: Vec<Node> = (shown.iter())
            .flat_map(|(name, b)| [node("button", name, *b), node("StaticText", name, *b + 100)])
            .collect();
        ns.extend(within(&["root", "chain", "body"], body));
        if open.is_some() {
            let cells = vec![
                node("StaticText", "Bid", 144),
                node("gridcell", "$9.99", 45),
                node("button", "$1.23", 46),
                node("button", "$1.25", 53),
                node("gridcell", "+$0.05", 47),
            ];
            ns.extend(within(&["root", "chain", "body", "rows"], cells));
        }
        if search {
            ns.push(search_box(90));
            ns.extend(popped(
                (classes().iter())
                    .map(|c| node("button", &c.name, c.backend + 50))
                    .collect(),
            ));
            if !typed.is_empty() {
                let row = format!("{} Example", typed.to_ascii_uppercase());
                ns.push(node("menuitem", &row, 98));
            }
        }
        ns
    }

    /// The chain's expiry list: a row's height, and the top of its one row in view.
    const ROW_H: i64 = 40;
    const LIST_TOP: i64 = 1000;

    /// [`chain_view`] by what was sent, from the chain on `symbol` with `open` open: its symbol button's press opens
    /// the search, the row's click puts the chain on what was typed with every expiry closed, Escape closes the
    /// search, an expiry's press opens it or closes it if open. As on Legend's page (read live 2026-12-22), closing one
    /// leaves the list scrolled to where it was, the wheel moves the list, and a row out of view is drawn one beyond
    /// it, under something else.
    pub(crate) fn chain_steer(symbol: &'static str, open: Option<i64>) -> Look {
        chain_scrolled(symbol, open, open.and_then(expiry_row).unwrap_or(0))
    }

    fn expiry_row(b: i64) -> Option<i64> {
        EXPIRIES.iter().position(|(_, e)| *e == b).map(|i| i as i64)
    }

    /// [`chain_steer`] with its list scrolled to the row `at`.
    fn chain_scrolled(symbol: &'static str, open: Option<i64>, at: i64) -> Look {
        let row = expiry_row;
        let state = move |sent: &[Value]| {
            let (mut symbol, mut open) = (symbol.to_string(), open);
            let (mut search, mut typed) = (false, String::new());
            let mut scrolled = at * ROW_H;
            let mut boxed = None;
            for m in sent {
                let p = &m["params"];
                match (m["method"].as_str(), p["type"].as_str(), p["key"].as_str()) {
                    (Some("DOM.getBoxModel"), ..) => boxed = p["backendNodeId"].as_i64(),
                    (_, Some("mousePressed"), _) => match boxed {
                        Some(41) => (search, typed) = (true, String::new()),
                        Some(98) => {
                            (symbol, open, search) = (typed.to_ascii_uppercase(), None, false)
                        }
                        Some(b) if row(b).is_some() => {
                            open = (open != Some(b)).then_some(b);
                            scrolled = row(b).unwrap_or(0) * ROW_H;
                        }
                        _ => {}
                    },
                    (_, Some("mouseWheel"), _) => {
                        let by = p["deltaY"].as_f64().unwrap() as i64;
                        scrolled = (scrolled + by).clamp(0, (EXPIRIES.len() as i64 - 1) * ROW_H);
                    }
                    (_, Some("rawKeyDown"), Some("Escape")) => search = false,
                    (_, Some("keyDown"), Some(key)) => typed.push_str(key),
                    _ => {}
                }
            }
            (symbol, open, search, typed, scrolled)
        };
        let look = Look::of(move |sent| {
            let (symbol, open, search, typed, scrolled) = state(sent);
            let drawn = |b: i64| row(b).is_none_or(|i| (i * ROW_H - scrolled).abs() <= ROW_H);
            let mut ns = chain_view(&symbol, open, search, &typed);
            ns.retain(|n| drawn(n.backend) && drawn(n.backend - 100));
            ns
        });
        Look {
            top: Box::new(move |sent, b| {
                row(b).map_or(20, |i| LIST_TOP + i * ROW_H - state(sent).4)
            }),
            // Past the list's one row in view, what is beside the list.
            hit: Box::new(|sent| match sent.last().unwrap()["params"]["y"].as_i64() {
                Some(y) if y > 500 && !(LIST_TOP..LIST_TOP + ROW_H).contains(&y) => 1,
                _ => INNER,
            }),
            ..look
        }
    }

    fn dec24() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 24).unwrap()
    }

    #[tokio::test(start_paused = true)]
    async fn a_chain_steer_takes_its_own_symbol_button_the_class_and_the_row_then_opens_the_expiry()
    {
        let (cdp, log) = rig(chain_steer("AAPL", None)).await;
        page(&cdp)
            .steer_chain("SPY", Some(dec24()), || true)
            .await
            .unwrap();
        // Its symbol (never the chart's 11), Equities, the row, Dec 24.
        assert_eq!(pressed(&log), [41, 93, 98, 48]);
        let downs: String = (keys(&log).into_iter())
            .filter(|(t, _)| t == "keyDown")
            .map(|(_, k)| k)
            .collect();
        assert_eq!(downs, "spy", "no Enter, no Escape");
    }

    #[tokio::test(start_paused = true)]
    async fn the_open_expiry_is_closed_before_another_opens_and_left_when_asked() {
        let (cdp, log) = rig(chain_steer("SPY", Some(44))).await;
        page(&cdp)
            .steer_chain("SPY", Some(dec24()), || true)
            .await
            .unwrap();
        assert_eq!(pressed(&log), [44, 48], "Dec 21 closed, Dec 24 opened");

        let (cdp, log) = rig(chain_steer("SPY", Some(48))).await;
        assert!(
            !page(&cdp)
                .steer_chain("SPY", Some(dec24()), || true)
                .await
                .unwrap(),
            "already showing returns false"
        );
        assert!(pressed(&log).is_empty(), "already showing");

        let (cdp, log) = rig(chain_steer("SPY", None)).await;
        let jan15 = NaiveDate::from_ymd_opt(2027, 1, 15).unwrap();
        assert!(
            page(&cdp)
                .steer_chain("SPY", Some(jan15), || true)
                .await
                .unwrap(),
            "steered returns true"
        );
        assert_eq!(pressed(&log), [49], "scrolled to, past the rows drawn");

        let (cdp, log) = rig(chain_steer("SPY", Some(49))).await;
        let dec21 = NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
        for date in [Some(dec21), None] {
            page(&cdp).steer_chain("SPY", date, || true).await.unwrap();
        }
        assert_eq!(pressed(&log), [49, 44], "back up to Dec 21, then kept");

        let (cdp, log) = rig(chain_scrolled("SPY", Some(49), 1)).await;
        let steered = page(&cdp).steer_chain("SPY", Some(dec21), || true).await;
        assert_eq!(steered, Ok(true));
        assert_eq!(pressed(&log), [49, 44], "Jan 15 closed from below the view");

        // Drawn again between the tree's read and its rows' boxes.
        let boxes =
            |sent: &[Value]| (sent.iter().filter(|m| m["method"] == "DOM.getBoxModel")).count();
        let (cdp, log) = rig(Look {
            boxed: Box::new(move |sent, _| boxes(sent) > 3),
            ..chain_steer("SPY", None)
        })
        .await;
        let steered = page(&cdp).steer_chain("SPY", Some(dec24()), || true).await;
        assert_eq!(steered, Ok(true));
        assert_eq!(pressed(&log), [48]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_chain_steer_with_no_expiry_keeps_an_open_one_else_opens_the_nearest() {
        let (cdp, log) = rig(chain_steer("AAPL", None)).await;
        assert!(page(&cdp).steer_chain("SPY", None, || true).await.unwrap());
        assert_eq!(pressed(&log), [41, 93, 98, 44], "Dec 21");

        let (cdp, log) = rig(chain_steer("SPY", Some(48))).await;
        assert!(!page(&cdp).steer_chain("SPY", None, || true).await.unwrap());
        assert!(pressed(&log).is_empty(), "Dec 24 kept");
    }

    #[tokio::test(start_paused = true)]
    async fn a_chain_steer_misses_on_a_hidden_page_or_an_expiry_not_listed() {
        let (cdp, log) = rig(chain_steer("AAPL", None)).await;
        assert_eq!(
            page(&cdp).steer_chain("SPY", Some(dec24()), || false).await,
            Err(Miss::NotThere(VISIBLE))
        );
        assert_eq!(pressed(&log), [41, 93]);
        assert_eq!(keys(&log).last().unwrap().1, "Escape");

        let (cdp, log) = rig(chain_steer("SPY", Some(44))).await;
        assert_eq!(
            page(&cdp).steer_chain("SPY", Some(dec24()), || false).await,
            Err(Miss::NotThere(VISIBLE))
        );
        assert!(pressed(&log).is_empty(), "the open one kept");

        let (cdp, log) = rig(chain_steer("SPY", None)).await;
        let dec25 = NaiveDate::from_ymd_opt(2026, 12, 25).unwrap();
        assert_eq!(
            page(&cdp).steer_chain("SPY", Some(dec25), || true).await,
            Err(Miss::NotThere(EXPIRY))
        );
        assert!(pressed(&log).is_empty());
    }

    /// Under an open expiry the chain's symbol button and its expiry are clickable; its row's cells, the Bid and Ask
    /// buttons named by price among them, and a watchlist row of the same name are not.
    #[test]
    fn a_steered_chains_symbol_and_expiry_are_clickable_and_its_rows_are_not() {
        let ns = chain_view("SPY", Some(48), false, "");
        let at = |b: i64| ns.iter().find(|n| n.backend == b).unwrap();
        assert_eq!(open_expiry(&ns).map(|n| n.backend), Some(48));
        for b in [41, 48] {
            assert!(clickable(at(b), &ns), "{}", at(b).name);
        }
        // The price cells, the Bid and Ask buttons, the watchlist's QQQ.
        for b in [45, 47, 46, 53, 52] {
            assert!(!clickable(at(b), &ns), "{}", at(b).name);
        }
        assert_eq!(chain_symbol(&ns).map(|n| n.backend), Some(41));
        assert!(open_expiry(&chain_view("SPY", None, false, "")).is_none());
        // Dec 21 above the open Dec 24 is collapsed: the next accordion follows it.
        assert_eq!(
            open_expiry(&chain_view("SPY", Some(44), false, "")).map(|n| n.backend),
            Some(44)
        );
    }

    /// Legend's layout tabs: the one in front named `Untitled layout 2` (and its variant holding its Delete layout
    /// button), a textbox in its place once double-clicked, and the tab named for what is put in once Enter is sent
    /// with its `\r`.
    fn renaming() -> Look {
        renaming_with(true)
    }

    /// [`renaming`], its name field focused or not as it opens.
    fn renaming_with(focused_field: bool) -> Look {
        Look::of(move |sent| {
            let doubled = (sent.iter())
                .any(|m| m["params"]["type"] == "mousePressed" && m["params"]["clickCount"] == 2);
            let text = (sent.iter())
                .rev()
                .filter(|m| m["method"] == "Input.insertText")
                .find_map(|m| m["params"]["text"].as_str());
            let entered = (sent.iter()).any(|m| {
                m["params"]["key"] == "Enter"
                    && m["params"]["type"] == "keyDown"
                    && m["params"]["text"] == "\r"
            });
            let mut ns = within(&["root", "chart"], chart(UNLINKED, "SPY"));
            let name = match text {
                Some(text) if entered => text,
                _ => "Untitled layout 2",
            };
            if doubled && !entered {
                ns.push(Node {
                    focused: focused_field,
                    ..node("textbox", LAYOUT_NAME, 6)
                });
            } else {
                ns.push(node("button", name, 4));
            }
            ns.push(node(
                "button",
                &format!("{name} Layout Glyph Delete layout"),
                5,
            ));
            ns.push(node("button", "spx", 7));
            ns
        })
    }

    #[tokio::test(start_paused = true)]
    async fn a_layout_is_renamed_by_double_clicking_its_tab_and_putting_the_name_in_as_text() {
        let (cdp, log) = rig(renaming()).await;
        page(&cdp)
            .rename_layout("Untitled layout 2", "Taji")
            .await
            .unwrap();
        let pressed: Vec<Value> = aimed(&log);
        assert_eq!(
            pressed,
            [json!(4)],
            "the tab named as listed; never its Delete variant"
        );
        let counts: Vec<Value> = (of(&log, "Input.dispatchMouseEvent").iter())
            .filter(|p| p["type"] != "mouseMoved")
            .map(|p| json!([p["type"], p["clickCount"]]))
            .collect();
        assert_eq!(
            counts,
            [
                json!(["mousePressed", 1]),
                json!(["mouseReleased", 1]),
                json!(["mousePressed", 2]),
                json!(["mouseReleased", 2])
            ]
        );
        assert_eq!(of(&log, "Input.insertText"), [json!({"text": "Taji"})]);
        let downs: Vec<(String, String)> = (keys(&log).into_iter())
            .filter(|(kind, _)| kind != "keyUp")
            .collect();
        assert_eq!(
            downs,
            [
                ("rawKeyDown".into(), "a".into()),
                ("keyDown".into(), "Enter".into())
            ],
            "select all, then Enter: no Shift"
        );
        let enter = of(&log, "Input.dispatchKeyEvent")
            .into_iter()
            .find(|p| p["type"] == "keyDown" && p["key"] == "Enter")
            .unwrap();
        assert_eq!(
            enter["text"], "\r",
            "Legend commits the name only on a keyDown carrying it"
        );

        // A name field that opens unfocused takes no key and no text.
        let (cdp, log) = rig(renaming_with(false)).await;
        assert_eq!(
            page(&cdp).rename_layout("Untitled layout 2", "Taji").await,
            Err(Miss::NotThere(LAYOUT_NAME))
        );
        assert!(keys(&log).is_empty());
        assert!(of(&log, "Input.insertText").is_empty());

        // A name no tab shows: nothing is pressed, and no Escape (it would not close the field).
        let (cdp, log) = rig(renaming()).await;
        assert_eq!(
            page(&cdp).rename_layout("Untitled layout 3", "Taji").await,
            Err(Miss::NotThere(LAYOUT_TAB))
        );
        assert!(of(&log, "Input.dispatchMouseEvent").is_empty());
        assert!(keys(&log).is_empty());
        assert_eq!(page(&cdp).insert_text("Taji\n").await, Err(Miss::Refused));
    }

    /// A layout tab or `Done` whose name another button shares is never clicked.
    #[tokio::test(start_paused = true)]
    async fn a_name_two_buttons_share_is_not_clicked() {
        let twice = Look::of(|sent| {
            let mut ns = (renaming().tree)(sent);
            ns.push(node("button", "Untitled layout 2", 8));
            ns
        });
        let (cdp, log) = rig(twice).await;
        assert_eq!(
            page(&cdp).rename_layout("Untitled layout 2", "Taji").await,
            Err(Miss::Refused)
        );
        assert!(of(&log, "Input.dispatchMouseEvent").is_empty());

        let done_twice = Look::of(|sent| {
            let mut ns = (chain_build().tree)(sent);
            if ns.iter().any(named("button", DONE)) {
                ns.push(node("button", DONE, 65));
            }
            ns
        });
        let (cdp, log) = rig(done_twice).await;
        assert_eq!(page(&cdp).add_chain().await, Err(Miss::Refused));
        assert_eq!(pressed(&log), [5, 6, 40, 9, 43, 63], "never Done");
    }

    #[tokio::test(start_paused = true)]
    async fn a_double_click_takes_only_the_tab_named_as_listed_and_never_one_naming_delete() {
        let (cdp, log) = rig(renaming()).await;
        let p = page(&cdp);
        for (n, listed) in [
            (
                node("button", "Untitled layout 2 Layout Glyph Delete layout", 5),
                "Untitled layout 2 Layout Glyph Delete layout",
            ),
            (node("button", "Delete", 5), "Delete"),
            (node("button", "spx", 7), "Untitled layout 2"),
            (node("button", "Untitled layout 2", 4), ""),
            (node("textbox", "Untitled layout 2", 4), "Untitled layout 2"),
            (node("button", "Buy", 4), "Buy"),
        ] {
            assert_eq!(
                p.double_click_tab(&n, listed).await,
                Err(Miss::Refused),
                "{}",
                n.name
            );
        }
        assert!(methods(&log).is_empty());
    }

    /// Taji's page beside, when `link` names its link colour, the asset insights widget as the real page nests it: a
    /// header button named for its link, symbol and `Settings`, those three buttons inside it, and a body beside the
    /// header holding its tabs, a headline as a link and as a button, and a related symbol's chip. A watchlist row,
    /// the chain's symbol and the chip read `AAPL` as its symbol button does.
    pub(crate) fn snapshotted(link: Option<&str>) -> Vec<Node> {
        let mut ns = chained(true, UNLINKED, EXPIRY_IV);
        ns.extend(within(
            &["root", "watchlist"],
            vec![node("button", "AAPL", 52)],
        ));
        let Some(link) = link else {
            return ns;
        };
        ns.extend(within(
            &["root", "snap", "snap-head"],
            vec![node("button", &format!("{link} AAPL {SETTINGS}"), 79)],
        ));
        ns.extend(within(
            &["root", "snap", "snap-head", "79"],
            vec![
                node("button", link, 80),
                node("button", "AAPL", 81),
                node("button", SETTINGS, 82),
            ],
        ));
        ns.extend(within(
            &["root", "snap", "snap-body"],
            vec![
                node("tab", SUMMARY, 83),
                node("tab", "Volatility", 84),
                node("tab", FUNDAMENTALS, 85),
                node("link", "Apple tops estimates Example Wire", 86),
                node("button", "Apple tops estimates Example Wire", 87),
                node("button", "AAPL", 88),
            ],
        ));
        ns
    }

    #[test]
    fn the_snapshots_symbol_button_is_its_own_and_a_second_snapshot_has_none() {
        let ns = snapshotted(Some("Green"));
        assert_eq!(
            snapshot_scope(&ns),
            Some(&["root".to_string(), "snap".to_string()][..])
        );
        assert_eq!(snapshot_symbol(&ns).map(|n| n.backend), Some(81));
        assert_eq!(snapshot_link(&ns).map(|n| n.backend), Some(80));
        assert_eq!(symbol_button(&ns, 0).map(|(_, s)| s.backend), Ok(SYMBOL));
        assert_eq!(
            chain_scope(&ns),
            Some(&["root".to_string(), "chain".to_string()][..])
        );
        assert!(snapshot_scope(&snapshotted(None)).is_none());

        let mut two = ns.clone();
        two.extend(within(
            &["root", "snap2"],
            vec![
                node("button", UNLINKED, 100),
                node("button", "MSFT", 101),
                node("tab", SUMMARY, 102),
                node("tab", FUNDAMENTALS, 103),
            ],
        ));
        assert!(snapshot_scope(&two).is_none());
        assert!(snapshot_symbol(&two).is_none());
    }

    /// Only the asset insights widget's link and symbol buttons are clickable inside it: never its header, `Settings`,
    /// tabs, headlines or chips, nor a same-named button in another widget.
    #[test]
    fn only_the_snapshots_link_and_symbol_buttons_are_clickable() {
        let ns = snapshotted(Some("Green"));
        let at = |b: i64| ns.iter().find(|n| n.backend == b).unwrap();
        assert!(clickable(&node("button", ADD_SNAPSHOT, 7), &ns));
        for b in [80, 81] {
            assert!(clickable(at(b), &ns), "{}", at(b).name);
        }
        for b in [79, 82, 83, 84, 85, 86, 87, 88, 52, 50] {
            assert!(!clickable(at(b), &ns), "{}", at(b).name);
        }
        let mut two = ns.clone();
        two.extend(within(
            &["root", "snap2"],
            vec![
                node("button", UNLINKED, 100),
                node("tab", SUMMARY, 102),
                node("tab", FUNDAMENTALS, 103),
            ],
        ));
        assert!(!clickable(at(80), &two) && !clickable(at(81), &two));
    }

    /// The node each mouse press landed on, the last whose box was read, and when.
    pub(crate) fn presses_on(log: &Log) -> Vec<(Instant, i64)> {
        let mut boxed = 0;
        let mut on = Vec::new();
        for (at, m) in log.lock().unwrap().iter() {
            if m["method"] == "DOM.getBoxModel" {
                boxed = m["params"]["backendNodeId"].as_i64().unwrap();
            }
            if m["params"]["type"] == "mousePressed" {
                on.push((*at, boxed));
            }
        }
        on
    }

    fn pressed(log: &Log) -> Vec<i64> {
        presses_on(log).into_iter().map(|(_, b)| b).collect()
    }

    /// The page through a snapshot's add, by presses: Add Widgets, its asset insights entry, the widget's `Green` link
    /// button, `Secondary Foreground Unlinked`.
    pub(crate) fn snapshot_build() -> Look {
        Look::of(|sent| {
            let presses = (sent.iter())
                .filter(|m| m["params"]["type"] == "mousePressed")
                .count();
            let mut ns = snapshotted(match presses {
                0 | 1 => None,
                2 | 3 => Some("Green"),
                _ => Some(UNLINKED),
            });
            match presses {
                1 => ns.push(node("button", ADD_SNAPSHOT, 7)),
                3 => ns.push(node("menuitem", UNLINK, 9)),
                _ => {}
            }
            ns
        })
    }

    #[tokio::test(start_paused = true)]
    async fn a_snapshot_is_added_through_add_widgets_then_unlinked() {
        let (cdp, log) = rig(snapshot_build()).await;
        page(&cdp).add_snapshot().await.unwrap();
        assert_eq!(pressed(&log), [5, 7, 80, 9]);
        assert!(keys(&log).is_empty());
    }

    /// The page with the asset insights widget, by presses: `Green` until its link button and the unlink item are
    /// pressed (when `linked`), then its search once its symbol button is; typed, the search lists an ETF (97) and a
    /// pair (98) under `BTC` until a class (92 to 96) is pressed, then that class's alone.
    fn snapshot_steer(linked: bool) -> Look {
        Look::of(move |sent| {
            let presses = (sent.iter())
                .filter(|m| m["params"]["type"] == "mousePressed")
                .count();
            let unlinking = if linked { 2 } else { 0 };
            let mut ns = snapshotted(Some(if presses < unlinking {
                "Green"
            } else {
                UNLINKED
            }));
            if linked && presses == 1 {
                ns.push(node("menuitem", UNLINK, 9));
            }
            if presses > unlinking {
                ns.push(search_box(90));
                ns.extend(popped(
                    (classes().iter())
                        .map(|c| node("button", &c.name, c.backend + 50))
                        .collect(),
                ));
            }
            if !sent.iter().any(|m| m["params"]["type"] == "keyDown") {
                return ns;
            }
            let class = (sent.iter().rev())
                .filter(|m| m["method"] == "DOM.getBoxModel")
                .find_map(|m| m["params"]["backendNodeId"].as_i64())
                .filter(|b| (92..97).contains(b));
            let etf = node("menuitem", "BTC Example Bitcoin ETF", 97);
            let pair = node("menuitem", "BTC Bitcoin", 98);
            match class {
                Some(95) => ns.push(pair),
                Some(93) => ns.push(etf),
                _ => ns.extend([etf, pair]),
            }
            ns
        })
    }

    #[tokio::test(start_paused = true)]
    async fn a_snapshot_steer_unlinks_it_then_takes_its_own_symbol_button_the_class_and_the_one_row()
     {
        let (cdp, log) = rig(snapshot_steer(true)).await;
        page(&cdp)
            .steer_snapshot("BTC/USD:CXBITS", || true)
            .await
            .unwrap();
        // Link, unlink, its symbol (never the chart's 11), Crypto, the pair.
        assert_eq!(pressed(&log), [80, 9, 81, 95, 98]);
        let downs: String = (keys(&log).into_iter())
            .filter(|(t, _)| t == "keyDown")
            .map(|(_, k)| k)
            .collect();
        assert_eq!(downs, "btc", "no Enter, no Escape");

        let (cdp, log) = rig(snapshot_steer(false)).await;
        page(&cdp).steer_snapshot("BTC", || true).await.unwrap();
        assert_eq!(pressed(&log), [81, 93, 97], "Equities, then the ETF");

        let (cdp, log) = rig(snapshot_steer(false)).await;
        assert_eq!(
            page(&cdp).steer_snapshot("BTC", || false).await,
            Err(Miss::NotThere(VISIBLE))
        );
        assert_eq!(pressed(&log), [81, 93]);
        assert_eq!(keys(&log).last().unwrap().1, "Escape");

        let (cdp, log) = rig(Look::of(|_| snapshotted(None))).await;
        assert_eq!(
            page(&cdp).steer_snapshot("AAPL", || true).await,
            Err(Miss::NotThere(SNAPSHOT_LINK))
        );
        assert!(pressed(&log).is_empty());
    }

    /// Taji's chart, a slot's watchlist with its own `Add symbol` (50), and the futures widget: its chooser (60), its
    /// `Add symbol` (61) and, once added, the `/MNQ` row (70), whose remove (71) shows once the mouse has moved; the
    /// search and its class buttons once the futures `Add symbol` is pressed, the continuous row (80) and a contract
    /// month (81) once typed, under Futures alone.
    fn futures_page() -> Look {
        Look::of(|sent| {
            let pressed: Vec<i64> = (sent.iter().enumerate())
                .filter(|(_, m)| m["params"]["type"] == "mousePressed")
                .filter_map(|(i, _)| {
                    (sent[..i].iter().rev())
                        .find(|m| m["method"] == "DOM.getBoxModel")
                        .and_then(|m| m["params"]["backendNodeId"].as_i64())
                })
                .collect();
            let mut ns = within(&["root", "chart"], chart(UNLINKED, "/MESH27"));
            ns.extend(within(
                &["root", "wl"],
                vec![
                    node("button", "Taji", 49),
                    node("button", ADD_SYMBOL, 50),
                    node("button", "AAPL", 51),
                ],
            ));
            ns.extend(within(
                &["root", "wf", "head"],
                vec![
                    node("button", FUTURES_LIST, 60),
                    node("button", ADD_SYMBOL, 61),
                ],
            ));
            let removed = pressed.contains(&72);
            if pressed.contains(&80) && !removed {
                ns.extend(within(
                    &["root", "wf", "rows", "mnq"],
                    vec![
                        node("gridcell", "1", 69),
                        node("gridcell", "/MNQH27", 70),
                        node("gridcell", "21,000.00", 73),
                    ],
                ));
                if sent.iter().any(|m| m["params"]["type"] == "mouseMoved") {
                    ns.extend(within(
                        &["root", "wf", "rows", "mnq"],
                        vec![
                            node("button", "Trade", 74),
                            node("button", "More row actions", 71),
                        ],
                    ));
                }
                if pressed.contains(&71) {
                    ns.push(node("menuitem", "Remove", 72));
                }
            }
            if pressed.contains(&61) && !pressed.contains(&80) {
                ns.push(search_box(40));
                ns.extend(popped(classes()));
                if pressed.contains(&44) {
                    ns.push(node("menuitem", "/MNQ Micro E-mini Nasdaq-100", 80));
                    ns.push(node(
                        "menuitem",
                        "/MNQH27 Micro E-mini Nasdaq-100 Mar 2027",
                        81,
                    ));
                }
            }
            ns
        })
    }

    /// A future's row (`gridcell`) that reads its root and description is hovered, its `More row actions` opened, and
    /// `Remove` pressed.
    #[tokio::test(start_paused = true)]
    async fn a_futures_row_named_with_its_description_is_removed() {
        let look = Look::of(|sent| {
            let pressed: Vec<i64> = (sent.iter().enumerate())
                .filter(|(_, m)| m["params"]["type"] == "mousePressed")
                .filter_map(|(i, _)| {
                    (sent[..i].iter().rev())
                        .find(|m| m["method"] == "DOM.getBoxModel")
                        .and_then(|m| m["params"]["backendNodeId"].as_i64())
                })
                .collect();
            let mut ns = within(&["root", "chart"], chart(UNLINKED, "/MESH27"));
            ns.extend(within(
                &["root", "wf", "head"],
                vec![
                    node("button", FUTURES_LIST, 60),
                    node("button", ADD_SYMBOL, 61),
                ],
            ));
            if !pressed.contains(&73) {
                let mut row = vec![node("gridcell", "/RTY E-mini Russell 2000 Index", 70)];
                if sent.iter().any(|m| m["params"]["type"] == "mouseMoved") {
                    row.push(node("button", "More row actions", 71));
                }
                ns.extend(within(&["root", "wf", "rows", "rty"], row));
                ns.extend(within(
                    &["root", "wf", "rows", "mes"],
                    vec![node("gridcell", "/MES Micro E-mini S&P 500", 72)],
                ));
                if pressed.contains(&71) {
                    ns.push(node("menuitem", "Remove", 73));
                }
            }
            ns
        });
        let (cdp, log) = rig(look).await;
        page(&cdp).remove_row("/RTY").await.unwrap();
        assert_eq!(
            boxed(&log),
            [70, 71, 73],
            "its row hovered, More row actions opened, Remove pressed"
        );
    }

    /// A second `Remove` menu item (the user's own watchlist menu, open too) makes the choice Taji's to refuse: neither
    /// is pressed, and Escape closes the menu.
    #[tokio::test(start_paused = true)]
    async fn remove_row_refuses_when_two_remove_items_show() {
        let look = Look::of(|sent| {
            let pressed: Vec<i64> = (sent.iter().enumerate())
                .filter(|(_, m)| m["params"]["type"] == "mousePressed")
                .filter_map(|(i, _)| {
                    (sent[..i].iter().rev())
                        .find(|m| m["method"] == "DOM.getBoxModel")
                        .and_then(|m| m["params"]["backendNodeId"].as_i64())
                })
                .collect();
            let mut ns = within(&["root", "chart"], chart(UNLINKED, "/MESH27"));
            ns.extend(within(
                &["root", "wf", "head"],
                vec![
                    node("button", FUTURES_LIST, 60),
                    node("button", ADD_SYMBOL, 61),
                ],
            ));
            let mut row = vec![node("gridcell", "/MNQ Micro E-mini Nasdaq-100", 70)];
            if sent.iter().any(|m| m["params"]["type"] == "mouseMoved") {
                row.push(node("button", "More row actions", 71));
            }
            ns.extend(within(&["root", "wf", "rows", "mnq"], row));
            if pressed.contains(&71) {
                ns.push(node("menuitem", "Remove", 73));
            }
            ns.push(node("menuitem", "Remove", 90));
            ns
        });
        let (cdp, log) = rig(look).await;
        assert_eq!(page(&cdp).remove_row("/MNQ").await, Err(Miss::Refused));
        assert_eq!(boxed(&log), [70, 71], "neither Remove is pressed");
        assert_eq!(keys(&log).first().map(|k| k.1.as_str()), Some("Escape"));
    }

    fn boxed(log: &Log) -> Vec<i64> {
        aimed(log).iter().filter_map(Value::as_i64).collect()
    }

    /// A future's row is added in Taji's futures widget alone: its own `Add symbol`, the root typed, Futures, then the
    /// continuous row, never a contract month or another watchlist's `Add symbol`; an already-drawn row takes no click;
    /// removing hovers the gridcell, opens `More row actions`, and clicks `Remove`.
    #[tokio::test(start_paused = true)]
    async fn a_futures_row_is_added_and_removed_in_its_own_widget() {
        let (cdp, log) = rig(futures_page()).await;
        page(&cdp).add_row("/MNQ", || true).await.unwrap();
        assert_eq!(presses(&log), 3, "Add symbol, Futures, the row");
        assert_eq!(boxed(&log), [61, 44, 80], "never the slot's Add symbol");
        let downs: String = (keys(&log).into_iter())
            .filter(|(t, _)| t == "keyDown")
            .map(|(_, k)| k)
            .collect();
        assert_eq!(downs, "/mnq");

        // Adding a row that is already drawn in the widget succeeds with no click.
        page(&cdp).add_row("/MNQ", || true).await.unwrap();
        assert_eq!(presses(&log), 3, "already drawn: no extra click");

        page(&cdp).remove_row("/MNQ").await.unwrap();
        assert_eq!(presses(&log), 5);
        assert_eq!(
            boxed(&log)[3..],
            [70, 71, 72],
            "its row hovered, More row actions opened, Remove pressed"
        );

        let (cdp, log) = rig(futures_page()).await;
        let r = page(&cdp).add_row("/MNQ", || false).await;
        assert_eq!(r, Err(Miss::NotThere(VISIBLE)));
        assert_eq!(presses(&log), 2, "the row not clicked");
        assert_eq!(keys(&log).last().unwrap().1, "Escape");

        let (cdp, log) = rig(Look::of(|_| {
            within(&["root", "chart"], chart(UNLINKED, "/MESH27"))
        }))
        .await;
        assert_eq!(
            page(&cdp).add_row("/MNQ", || true).await,
            Err(Miss::NotThere(FUTURES_WIDGET))
        );
        assert_eq!(presses(&log), 0);
    }

    /// The futures widget's `Add symbol` and `More row actions` are clickable in it alone, its `Remove` menuitem and
    /// list chooser item are clickable, and its chooser is never taken as one a slot's widget fell to.
    #[test]
    fn the_futures_widgets_controls_are_clickable_in_it_alone() {
        let mut ns = within(&["root", "chart"], chart(UNLINKED, "SPY"));
        ns.extend(within(
            &["root", "wl"],
            vec![node("button", "foo", 49), node("button", ADD_SYMBOL, 50)],
        ));
        ns.extend(within(
            &["root", "wf"],
            vec![
                node("button", FUTURES_LIST, 60),
                node("button", ADD_SYMBOL, 61),
                node("button", "More row actions", 71),
            ],
        ));
        let at = |b: i64| ns.iter().find(|n| n.backend == b).unwrap();
        assert!(clickable(at(61), &ns));
        assert!(clickable(at(71), &ns));
        assert!(!clickable(at(50), &ns), "a slot's Add symbol");
        assert!(
            !clickable(&node("button", "More row actions", 72), &ns),
            "outside the widget"
        );
        assert!(clickable(&node("menuitem", "Remove", 73), &ns));
        assert!(clickable(&node("menuitemradio", FUTURES_LIST, 62), &ns));
        let lists = ["Taji", "Taji 2", "foo", FUTURES_LIST].map(String::from);
        assert_eq!(fallen(&ns, "Taji", &lists).map(|n| n.backend), Some(49));
        ns.retain(|n| n.backend != 49);
        assert!(
            fallen(&ns, "Taji", &lists).is_none(),
            "never the futures widget's"
        );
    }

    /// Chrome answering `DOM.getBoxModel` with `-32000` (a control with no layout box) is a click miss, never window
    /// drift (seen live 2026-12-21 on a futures-row add retry).
    #[tokio::test(start_paused = true)]
    async fn a_missing_box_model_is_a_miss_not_drift() {
        let (out, mut rx) = mpsc::channel::<String>(16);
        let (tx, inp) = mpsc::channel(16);
        let (cdp, _ev) = Cdp::new(out, inp);
        tokio::spawn(async move {
            let _ev = _ev;
            while let Some(line) = rx.recv().await {
                let m: Value = serde_json::from_str(&line).unwrap();
                let reply = match m["method"].as_str().unwrap() {
                    "Target.createTarget" => json!({"id": m["id"], "result": {"targetId": "T1"}}),
                    "Target.attachToTarget" => {
                        json!({"id": m["id"], "result": {"sessionId": "S1"}})
                    }
                    "DOM.getBoxModel" => json!({
                        "id": m["id"],
                        "error": {"code": -32000, "message": "Could not compute box model."}
                    }),
                    _ => json!({"id": m["id"], "result": {}}),
                };
                tx.send(reply.to_string()).await.unwrap();
            }
        });
        cdp.call(
            Method::TargetCreateTarget,
            json!({"url": "about:blank"}),
            None,
        )
        .await
        .unwrap();
        cdp.call(
            Method::TargetAttachToTarget,
            json!({"targetId": "T1"}),
            None,
        )
        .await
        .unwrap();
        let btn = node("button", ADD_WIDGETS, 99);
        let r = page(&cdp).press(&btn, std::slice::from_ref(&btn)).await;
        assert_eq!(r, Err(Miss::NotThere(NO_BOX)));
    }
}

#[cfg(test)]
mod hit_tests {
    use super::tests::*;
    use super::*;
    use tokio::sync::mpsc;

    #[tokio::test(start_paused = true)]
    async fn no_node_at_the_location_is_a_miss_not_drift() {
        let look = Look::of(|_| Vec::new());
        let (out, mut rx) = mpsc::channel::<String>(16);
        let (tx, inp) = mpsc::channel(16);
        let (cdp, _ev) = Cdp::new(out, inp);
        tokio::spawn(async move {
            let _ev = _ev;
            while let Some(line) = rx.recv().await {
                let m: Value = serde_json::from_str(&line).unwrap();
                let method = m["method"].as_str().unwrap();
                let reply = match method {
                    "Target.createTarget" => json!({"id": m["id"], "result": {"targetId": "T1"}}),
                    "Target.attachToTarget" => {
                        json!({"id": m["id"], "result": {"sessionId": "S1"}})
                    }
                    "DOM.getNodeForLocation" => json!({
                        "id": m["id"],
                        "error": {"code": -32000, "message": "No node found at given location"}
                    }),
                    _ => {
                        let r = look
                            .answer(method, &m["params"], &[])
                            .unwrap_or_else(|| json!({}));
                        json!({"id": m["id"], "result": r})
                    }
                };
                tx.send(reply.to_string()).await.unwrap();
            }
        });
        cdp.call(
            Method::TargetCreateTarget,
            json!({"url": "about:blank"}),
            None,
        )
        .await
        .unwrap();
        cdp.call(
            Method::TargetAttachToTarget,
            json!({"targetId": "T1"}),
            None,
        )
        .await
        .unwrap();
        let btn = node("button", ADD_WIDGETS, 99);
        let r = Page {
            cdp: &cdp,
            session: "S1",
        }
        .press(&btn, std::slice::from_ref(&btn))
        .await;
        assert_eq!(r, Err(Miss::NotThere("a hit target for the control")));
    }
}
