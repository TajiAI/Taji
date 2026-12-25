//! `trading/book`: one book across every account of a stage, read off each
//! row's own `trading/<acct>/…` nodes and the `link.accounts` rows, built on
//! ask; the loop frames `trading/book` after a frame on what it reads
//! ([`moves`]). Every figure is decimal text as the venue nodes carry
//! it, summed in `Decimal`, dollars alone: a row kept in another currency joins
//! neither equity's total nor cash's and is named in both ([`Unstated`]); its
//! P&L and risk are its instruments', in dollars. Buying power is each account's
//! alone: no total states it, since no one account can spend the sum.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::str::FromStr;

use rust_decimal::Decimal;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use taji_brokerage::trips::RoundTrip;
use taji_brokerage::{Margin, Money, Subject};
use taji_trading::{
    AccountBook, AccountFills, ArmWord, Fill, HeldOrder, MarkState, Order, Orders, PlacedOrder,
    Position, RefreshFailure, RoundTrips, StopCover, VenueOrder,
};

use super::to_wire;
use crate::entitlements::link::AccountState;
use crate::tree::{bound, word};

/// Which accounts a book spans: `paper` every row that is not live, the sim's
/// included. No stage spans both: paper money never adds to live.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    Live,
    Paper,
}

impl Stage {
    #[must_use]
    pub fn of(word: &str) -> Option<Self> {
        match word {
            "live" => Some(Self::Live),
            "paper" => Some(Self::Paper),
            _ => None,
        }
    }

    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::Paper => "paper",
        }
    }
}

/// One book across every account of a stage.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Book {
    pub stage: Stage,
    /// The ET midnight every "today" figure starts at: the first row's `day.since_utc`. A coin's day starts at 16:00 ET of the previous NYSE session's date.
    pub since_utc: i64,
    /// One per row of the stage, in link order.
    pub accounts: Vec<BookAccount>,
    pub totals: BookTotals,
    /// One per item any row holds, by symbol.
    pub positions: Vec<BookPosition>,
    /// Who placed it: one group per seat owner, then `manual` (the user and every agent), then `venue`.
    pub placed: Vec<Placed>,
}

/// One row of the book: its `link.accounts` members, then its own figures off its `account` node, each `null` on a row with no book here (unbound, connecting, locked, failed).
#[derive(Debug, Serialize, JsonSchema)]
pub struct BookAccount {
    /// The handle, `<venue>_<paper|live>_<last four>` lowercase (`taji_sim` for the in-process book).
    pub id: String,
    /// The venue's own word, `sim` for the in-process book.
    pub brokerage: String,
    /// Whether the account trades real money; `false` on a paper row and the sim.
    pub live: bool,
    /// What the user reads the account as.
    pub alias: String,
    /// The last four of the venue's own account number.
    pub tail: String,
    /// The venue's own word for the kind of account, empty where it has none.
    pub kind: String,
    pub arm: ArmWord,
    pub state: AccountState,
    /// Whether `state` is `bound`.
    pub bound: bool,
    /// Why the row is not bound, `null` when it is.
    pub reason: Option<String>,
    /// The classes the row's venue declares it trades.
    pub classes: Vec<String>,
    /// Whether the router may choose the row for an order that names no account.
    pub approved: bool,
    /// The capital the row's strategies in force set aside (`link.accounts[].allocated_usd`), dollars.
    pub allocated_usd: Decimal,
    /// The ISO code `equity`, `cash`, `buying_power` and `margin` are kept in, off the same `money`; absent where the venue states none, read as dollars.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    /// The account's equity off its `account` node's `money`; `null` until the venue first answers.
    pub equity: Option<Decimal>,
    /// The cash off the same `money`; `null` where the venue states none.
    pub cash: Option<Decimal>,
    /// This account's alone: no one account can spend a sum.
    pub buying_power: Option<Decimal>,
    /// `margin.used` over `equity` × 100, to two places.
    pub margin_used_pct: Option<Decimal>,
    /// The venue's own, as the `account` node carries it.
    pub margin: Option<Margin>,
    pub day: Option<AccountDay>,
    /// The dollars every row of ours' stops put at risk, the venue's and the levels Taji holds alike; `null` where no row of ours has both a basis and a stop.
    pub open_risk: Option<Decimal>,
    /// How many positions it holds.
    pub positions: Option<usize>,
    /// Its `equity` over `totals.equity` × 100, to two places; `null` on a row not kept in dollars.
    pub share_pct: Option<Decimal>,
    /// The stalest of its positions' marks.
    pub liveness: Option<MarkState>,
    /// When the node was read, an ISO 8601 UTC time.
    pub as_of: Option<String>,
    pub refresh_failed: Option<RefreshFailure>,
}

/// An account's day since ET midnight (a coin's from 16:00 ET of the previous NYSE session's date).
#[derive(Debug, Serialize, JsonSchema)]
pub struct AccountDay {
    /// Today's P&L: what closed, the open rows and the fees made together; `null` with no fill, fee or open row.
    pub pnl: Option<Decimal>,
    /// `pnl` over the equity the day started on; `null` until the venue answers its equity, and on a row not kept in dollars.
    pub pct: Option<Decimal>,
    /// What today's executions booked against the average cost each met, gross of fees.
    pub realized: Option<Decimal>,
    /// Executions that closed a lot whose basis is not stated, plus held rows with no prior close.
    pub unpriced: Option<u64>,
}

/// Each figure the sum over the rows that state it, `equity` and `cash` over those that state dollars; `null` where none does.
#[derive(Debug, Serialize, JsonSchema)]
pub struct BookTotals {
    /// How many rows the stage has.
    pub accounts: usize,
    /// How many items are held.
    pub positions: usize,
    /// The rows' equities summed; the rows that state none are `unstated.equity`.
    pub equity: Option<Decimal>,
    /// The rows' cash summed; the rows that state none are `unstated.cash`.
    pub cash: Option<Decimal>,
    /// Today's P&L of the rows that state it, summed; the others are `unstated.day_pnl`.
    pub day_pnl: Option<Decimal>,
    /// The `day_pnl` of the rows stating both over the equity their day started on.
    pub day_pct: Option<Decimal>,
    /// What today's executions booked, summed over the rows that state it; the others are `unstated.realized_today`.
    pub realized_today: Option<Decimal>,
    /// The rows' open P&L summed; the rows with a position that states none are `unstated.unrealized`.
    pub unrealized: Option<Decimal>,
    /// The dollars every row of ours' stops put at risk, summed over the rows that state it; the others are `unstated.open_risk`.
    pub open_risk: Option<Decimal>,
    /// The capital the rows' strategies in force set aside, dollars; `null` on a book with no rows.
    pub capital_allocated_usd: Option<Decimal>,
    pub unstated: Unstated,
}

/// The handles each total leaves out.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Unstated {
    /// The rows `totals.equity` sums none of, one not kept in dollars among them.
    pub equity: Vec<String>,
    /// The rows `totals.cash` sums none of.
    pub cash: Vec<String>,
    /// The rows `totals.day_pnl` sums none of.
    pub day_pnl: Vec<String>,
    /// The rows `totals.open_risk` sums none of.
    pub open_risk: Vec<String>,
    /// The rows `totals.realized_today` sums none of.
    pub realized_today: Vec<String>,
    /// A row with a position that states none.
    pub unrealized: Vec<String>,
}

/// One item held in any row of the book, its legs merged.
#[derive(Debug, Serialize, JsonSchema)]
pub struct BookPosition {
    /// The item, `<kind>:<key>`.
    pub item: String,
    /// The instrument's id, the book's key for marks and feeds.
    pub symbol: String,
    /// The legs' signed sum.
    pub net: Decimal,
    /// The legs' quantity-weighted average; `null` where a leg states none or the legs are on opposite sides.
    pub basis: Option<Decimal>,
    /// The freshest leg's mark.
    pub mark: Option<Decimal>,
    /// The freshest leg's mark time, an ISO 8601 UTC time.
    pub as_of: Option<String>,
    // The stalest leg's, as the sums span every leg.
    pub liveness: Option<MarkState>,
    /// The legs' sum; `null` where any leg's is: a partial sum would understate.
    pub unrealized: Option<Decimal>,
    /// The legs' sum; `null` where any leg's is.
    pub day_pnl: Option<Decimal>,
    /// What today's closing fills on it booked across the rows: `0` with none, `null` where one booked none.
    pub realized_today: Option<Decimal>,
    /// The legs' sum.
    pub stopped: Decimal,
    /// The legs' sizes summed unsigned, what `stopped` is read against: opposite legs net below it.
    pub gross: Decimal,
    /// How many legs.
    pub accounts: usize,
    /// One per row holding it, in link order.
    pub legs: Vec<Holding>,
}

/// One row's hold on an item.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Holding {
    /// The row's handle.
    pub account: String,
    /// Signed, long positive.
    pub net: Decimal,
    /// What the open position cost; `null` on a lot whose basis Taji cannot state.
    pub basis: Option<Decimal>,
    /// The row's newest price for it, `liveness` says how current; `null` where nothing priced it.
    pub mark: Option<Decimal>,
    /// In dollars; `null` where it is not known.
    pub unrealized: Option<Decimal>,
    /// The row's part of its account's `day.pnl`; `null` where it has no mark or multiplier, or a part held into the day has no prior close.
    pub day_pnl: Option<Decimal>,
    /// `(mark − basis) / basis × 100`, signed by the side held; `null` without both.
    pub pct: Option<Decimal>,
    pub liveness: Option<MarkState>,
    /// What today's closing fills of this row on it booked: `0` with none, `null` where one booked none.
    pub realized_today: Option<Decimal>,
    /// The quantity its stops cover, never above `net`.
    pub stopped: Decimal,
    pub stops: Vec<StopCover>,
    /// The desk whose seat owns it, `null` on any other owner.
    pub desk_id: Option<String>,
    /// Who owns it: `human`, `agent:<id>` or `seat:<desk>/<name>`; `null` on a venue-held row.
    pub owner: Option<String>,
    /// Its `owner`, else `venue` (Taji did not place it).
    pub placed_by: String,
    /// The venue holds it and Taji did not place it.
    pub venue_held: bool,
    /// A venue-held row an unresolved order of ours names.
    pub unconfirmed: bool,
}

/// The legs one owner placed.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Placed {
    /// The seat's desk, `null` on `manual` and `venue`.
    pub desk_id: Option<String>,
    /// `seat:<desk>/<name>`, `manual` or `venue`.
    pub by: String,
    pub legs: Vec<PlacedLeg>,
    /// `null` where any leg's is.
    pub unrealized: Option<Decimal>,
    /// What that owner's closing fills today booked.
    pub realized_today: Option<Decimal>,
}

/// A position leg under the owner that placed it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct PlacedLeg {
    /// The item, `<kind>:<key>`.
    pub item: String,
    /// The instrument's id, the book's key for marks and feeds.
    pub symbol: String,
    /// The handle of the row holding it.
    pub account: String,
    /// Signed, long positive.
    pub net: Decimal,
}

/// A fill and the account that took it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct BookFill {
    /// The handle of the row that took it.
    pub account: String,
    #[serde(flatten)]
    pub fill: Fill,
}

/// Every account's fills, ascending by `at`, from ET midnight unless `from` names a bound.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Fills(pub Vec<BookFill>);

/// Every account's round trips, newest first by `last_at`.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Trades {
    /// Cut to `limit`.
    pub rows: Vec<BookTrade>,
    /// How many matched, before the cut.
    pub rows_total: usize,
}

/// A round trip and the account it was made in.
#[derive(Debug, Serialize, JsonSchema)]
pub struct BookTrade {
    #[serde(flatten)]
    pub trip: RoundTrip,
    /// The handle of the row that made it.
    pub account: String,
    /// The instrument as an item, `<kind>:<key>`.
    pub item: String,
    /// Its `owner`, else `venue` (Taji did not place it).
    pub placed_by: String,
}

/// Every account's working orders, in link order.
#[derive(Debug, Serialize, JsonSchema)]
pub struct BookOrders {
    pub rows: Vec<BookOrder>,
    /// How many there were.
    pub rows_total: usize,
}

/// A working order and the account it works in: an order of ours and one
/// Taji holds already name theirs.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum BookOrder {
    Placed(Box<PlacedOrder>),
    Held(Box<HeldOrder>),
    Venue(Box<BookVenueOrder>),
}

/// An order the venue holds that Taji did not place, and the account it works in.
#[derive(Debug, Serialize, JsonSchema)]
pub struct BookVenueOrder {
    /// The handle of the row it works in.
    pub account: String,
    #[serde(flatten)]
    pub order: VenueOrder,
}

/// The 400's words for a bad book query: a `stage` that is not one, and
/// `trades`' `limit` as every `trades` node takes it.
#[must_use]
pub fn query_error(node: &str, query: &str) -> Option<&'static str> {
    if word(query, "stage").is_some_and(|stage| Stage::of(stage).is_none()) {
        return Some("stage is live or paper");
    }
    (node == "trading/book/trades")
        .then(|| crate::tree::trading_limit(query).err())
        .flatten()
}

/// `true` for a path the book answers: `trading/book` and its three lists.
#[must_use]
pub fn is_book(node: &str) -> bool {
    let path = node.split_once('?').map_or(node, |(path, _)| path);
    matches!(
        path,
        "trading/book" | "trading/book/trades" | "trading/book/orders" | "trading/book/fills"
    )
}

/// The path the book's frame names, whatever stage a read of it asks.
pub const NODE: &str = "trading/book";

/// Whether a frame on `path` moves what the book reads: a row's `account`
/// (which frames on a held mark's tick too), `orders` or `fills` and the
/// nodes under them, `trading/exits` (the stops Taji holds), `link` (the
/// rows) and `ui/stage` (the stage a query names none of).
#[must_use]
pub fn moves(path: &str) -> bool {
    if matches!(path, "link" | "ui/stage" | "trading/exits") || path.starts_with("link/") {
        return true;
    }
    path.strip_prefix("trading/")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(account, tail)| {
            account != "book"
                && matches!(tail.split('/').next(), Some("account" | "orders" | "fills"))
        })
}

/// What a book node answers.
enum Body {
    Book(Box<Book>),
    Trades(Trades),
    Fills(Fills),
    Orders(BookOrders),
}

/// The body at `node` (with its query), off `link` and `read` (a
/// `trading/<acct>/…` read); the window's `stage` where the query names none.
/// `None` for a path [`is_book`] refuses, a query [`query_error`] refuses or a
/// link row that is not the shape the overlay writes.
#[must_use]
pub fn read(
    node: &str,
    link: &Value,
    stage: Stage,
    read: &dyn Fn(&str) -> Option<Value>,
) -> Option<Value> {
    Some(match body(node, link, stage, read)? {
        Body::Book(book) => to_wire(book),
        Body::Trades(trades) => to_wire(trades),
        Body::Fills(fills) => to_wire(fills),
        Body::Orders(orders) => to_wire(orders),
    })
}

fn body(
    node: &str,
    link: &Value,
    stage: Stage,
    read: &dyn Fn(&str) -> Option<Value>,
) -> Option<Body> {
    let (path, query) = node.split_once('?').unwrap_or((node, ""));
    if !is_book(path) || query_error(path, query).is_some() {
        return None;
    }
    let stage = match word(query, "stage") {
        Some(word) => Stage::of(word)?,
        None => stage,
    };
    let rows = rows(stage, link)?;
    match path {
        "trading/book" => Some(Body::Book(Box::new(book(stage, &rows, read)))),
        "trading/book/trades" => trades(&rows, read, query).map(Body::Trades),
        "trading/book/orders" => Some(Body::Orders(orders(&rows, read, query))),
        _ => fills(&rows, read, query).map(Body::Fills),
    }
}

/// One line about a book node.
#[must_use]
pub fn describe(
    node: &str,
    link: &Value,
    stage: Stage,
    read_node: &dyn Fn(&str) -> Option<Value>,
) -> Option<String> {
    Some(match body(node, link, stage, read_node)? {
        Body::Book(book) => format!(
            "{} book · {} accounts · equity {} · {} positions",
            book.stage.word(),
            book.accounts.len(),
            book.totals
                .equity
                .map_or_else(|| "unstated".to_string(), |equity| equity.to_string()),
            book.positions.len(),
        ),
        Body::Fills(fills) => format!("{} fills across the book", fills.0.len()),
        Body::Trades(trades) => format!("{} trades across the book", trades.rows_total),
        Body::Orders(orders) => format!("{} orders across the book", orders.rows_total),
    })
}

/// A `link.accounts` row, the members the book reads.
#[derive(Deserialize)]
struct Row {
    id: String,
    brokerage: String,
    live: bool,
    alias: String,
    tail: String,
    kind: String,
    arm: ArmWord,
    state: AccountState,
    bound: bool,
    reason: Option<String>,
    classes: Vec<String>,
    approved: bool,
    allocated_usd: Decimal,
}

/// The stage's `link.accounts` rows, in link order; `None` on one of the
/// stage that is not the shape the overlay writes.
fn rows(stage: Stage, link: &Value) -> Option<Vec<Row>> {
    link["accounts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| (row["live"] == true) == (stage == Stage::Live))
        .map(|row| serde_json::from_value::<Row>(row.clone()).ok())
        .collect()
}

/// A venue's decimal text as a figure; `None` for none or text that is not one.
fn figure(text: Option<&str>) -> Option<Decimal> {
    Decimal::from_str(text?).ok()
}

/// A decimal figure normalized, as every computed figure is stated.
fn plain(figure: Option<Decimal>) -> Option<Decimal> {
    figure.map(|d| d.normalize())
}

/// Σ over the figures stated; `None` when none is. Every `None` beside a
/// stated one is the caller's to name.
fn sum(figures: impl IntoIterator<Item = Option<Decimal>>) -> Option<Decimal> {
    figures.into_iter().flatten().reduce(|a, b| a + b)
}

/// Σ, `None` when any part is: a partial sum would understate.
fn whole(figures: impl IntoIterator<Item = Option<Decimal>>) -> Option<Decimal> {
    figures
        .into_iter()
        .try_fold(Decimal::ZERO, |total, part| Some(total + part?))
}

/// `part` over `of`, as a percentage to two places; `None` over zero.
fn pct(part: Option<Decimal>, of: Option<Decimal>) -> Option<Decimal> {
    let of = of.filter(|of| !of.is_zero())?;
    Some((part? / of * Decimal::ONE_HUNDRED).round_dp(2))
}

/// Midnight America/New_York of `now`, Unix seconds: the day every "today"
/// figure starts, as the account node's `day.since_utc` states it.
fn day_start(now: jiff::Timestamp) -> i64 {
    now.in_tz("America/New_York")
        .ok()
        .and_then(|now| now.start_of_day().ok())
        .map_or(0, |midnight| midnight.timestamp().as_second())
}

/// Who placed a row: its `owner`, else `venue` (Taji did not place it).
fn placed_by(owner: Option<&str>) -> String {
    owner.unwrap_or("venue").to_string()
}

/// The "Who placed it" group of an owner: each seat its own,
/// `manual` the user and every agent (and Taji's own flattens, which only
/// close), `venue` no owner.
fn group_of(owner: Option<&str>) -> String {
    match owner {
        Some(owner) if owner.starts_with("seat:") => owner.to_string(),
        Some(_) => "manual".to_string(),
        None => "venue".to_string(),
    }
}

fn desk_of(owner: &str) -> Option<&str> {
    Some(owner.strip_prefix("seat:")?.split_once('/')?.0)
}

/// Each row with what `read` answers for its `account` node (`None` on a row
/// with no book here: not bound, connecting, locked, failed).
struct Held<'a> {
    row: &'a Row,
    account: Option<AccountBook>,
    fills: Vec<Fill>,
}

impl Held<'_> {
    fn equity(&self) -> Option<Decimal> {
        Decimal::from_str(&self.money()?.equity).ok()
    }

    fn money(&self) -> Option<&Money> {
        self.account.as_ref()?.money.as_ref()
    }

    /// `figure` where a total can sum it: the venue keeps the row in dollars.
    fn dollars(&self, figure: Option<Decimal>) -> Option<Decimal> {
        figure.filter(|_| self.money().is_some_and(Money::in_dollars))
    }

    fn equity_usd(&self) -> Option<Decimal> {
        self.dollars(self.equity())
    }

    fn cash_usd(&self) -> Option<Decimal> {
        self.dollars(self.cash())
    }

    fn cash(&self) -> Option<Decimal> {
        figure(self.money()?.cash.as_deref())
    }

    fn day_pnl(&self) -> Option<Decimal> {
        self.account.as_ref()?.day.pnl
    }

    fn realized(&self) -> Option<Decimal> {
        Some(self.account.as_ref()?.day.realized)
    }

    fn open_risk(&self) -> Option<Decimal> {
        self.account.as_ref()?.open_risk
    }

    fn unrealized(&self) -> Option<Decimal> {
        sum(self
            .account
            .as_ref()?
            .positions
            .iter()
            .map(|p| p.unrealized))
    }

    fn stated_unrealized(&self) -> bool {
        self.account
            .as_ref()
            .is_some_and(|node| node.positions.iter().all(|p| p.unrealized.is_some()))
    }
}

/// A node that is not the shape its row serves is a kernel defect: that
/// account's figures read `null` and the rest of the book still answers.
fn held<'a>(rows: &'a [Row], read: &dyn Fn(&str) -> Option<Value>) -> Vec<Held<'a>> {
    rows.iter()
        .map(|row| {
            let account = read(&format!("trading/{}/account", row.id))
                .and_then(|node| serde_json::from_value::<AccountBook>(node).ok());
            let fills = (account.as_ref())
                .and_then(|_| read(&format!("trading/{}/fills", row.id)))
                .and_then(|fills| serde_json::from_value::<AccountFills>(fills).ok())
                .map(|fills| fills.0)
                .unwrap_or_default();
            Held {
                row,
                account,
                fills,
            }
        })
        .collect()
}

/// ET midnight: the first row's `day.since_utc`, else computed.
fn since_of(held: &[Held]) -> i64 {
    held.iter()
        .find_map(|h| Some(h.account.as_ref()?.day.since_utc))
        .unwrap_or_else(|| day_start(taji_types::clock::now()))
}

/// Whether `fill` is of the day starting at ET midnight `since`: a coin's
/// starts at 16:00 ET of the previous session's date ([`taji_trading::quotes::day_start`]).
fn is_today(fill: &Fill, since: i64) -> bool {
    let at = jiff::Timestamp::from_second(since).expect("a Timestamp's second");
    fill.at >= taji_trading::quotes::day_start(fill.instrument.class(), at)
}

/// Σ `realized` over the closing fills of today, `0` when none closed and
/// `None` when one that closed booked none.
fn realized_since<'a>(fills: impl IntoIterator<Item = &'a Fill>, since: i64) -> Option<Decimal> {
    fills
        .into_iter()
        .filter(|fill| is_today(fill, since))
        .filter(|fill| fill.closed.is_some_and(|closed| !closed.is_zero()))
        .try_fold(Decimal::ZERO, |total, fill| Some(total + fill.realized?))
}

/// `GET /read/trading/book`.
fn book(stage: Stage, rows: &[Row], read: &dyn Fn(&str) -> Option<Value>) -> Book {
    let held = held(rows, read);
    let since = since_of(&held);
    let equity = sum(held.iter().map(Held::equity_usd));
    // The day's start over the rows stating both, as each row's own `pct` is.
    let started = sum(held.iter().map(|h| Some(h.equity_usd()? - h.day_pnl()?)));
    let paired = sum(held.iter().map(|h| {
        h.equity_usd()?;
        h.day_pnl()
    }));
    let accounts: Vec<BookAccount> = held.iter().map(|h| account_row(h, equity)).collect();
    let positions = merged(&held, since);
    Book {
        stage,
        since_utc: since,
        accounts,
        totals: BookTotals {
            accounts: held.len(),
            positions: positions.len(),
            equity: plain(equity),
            cash: plain(sum(held.iter().map(Held::cash_usd))),
            day_pnl: plain(sum(held.iter().map(Held::day_pnl))),
            day_pct: plain(pct(paired, started)),
            realized_today: plain(sum(held.iter().map(Held::realized))),
            unrealized: plain(sum(held.iter().map(Held::unrealized))),
            open_risk: plain(sum(held.iter().map(Held::open_risk))),
            capital_allocated_usd: plain(sum(held.iter().map(|h| Some(h.row.allocated_usd)))),
            unstated: Unstated {
                equity: unstated(&held, Held::equity_usd),
                cash: unstated(&held, Held::cash_usd),
                day_pnl: unstated(&held, Held::day_pnl),
                open_risk: unstated(&held, Held::open_risk),
                realized_today: unstated(&held, Held::realized),
                unrealized: held
                    .iter()
                    .filter(|h| !h.stated_unrealized())
                    .map(|h| h.row.id.clone())
                    .collect(),
            },
        },
        positions,
        placed: placed(&held, since),
    }
}

/// The handles of the rows that state no `figure`.
fn unstated<'a>(held: &[Held<'a>], figure: impl Fn(&Held<'a>) -> Option<Decimal>) -> Vec<String> {
    held.iter()
        .filter(|h| figure(h).is_none())
        .map(|h| h.row.id.clone())
        .collect()
}

/// One account's row: its `link.accounts` fields, then its own figures off
/// its `account` node, each `null` with no node.
fn account_row(h: &Held, total_equity: Option<Decimal>) -> BookAccount {
    let node = h.account.as_ref();
    let money = h.money();
    let equity = h.equity();
    let margin = node.and_then(|n| n.margin.clone());
    let used = margin
        .as_ref()
        .and_then(|m| Decimal::from_str(m.used.as_deref()?).ok());
    let row = h.row;
    BookAccount {
        id: row.id.clone(),
        brokerage: row.brokerage.clone(),
        live: row.live,
        alias: row.alias.clone(),
        tail: row.tail.clone(),
        kind: row.kind.clone(),
        arm: row.arm,
        state: row.state,
        bound: row.bound,
        reason: row.reason.clone(),
        classes: row.classes.clone(),
        approved: row.approved,
        allocated_usd: row.allocated_usd,
        currency: money.and_then(|m| m.currency.clone()),
        equity: plain(equity),
        cash: plain(h.cash()),
        buying_power: plain(figure(money.and_then(|m| m.buying_power.as_deref()))),
        margin_used_pct: plain(pct(used, equity)),
        margin,
        day: node.map(|n| AccountDay {
            pnl: n.day.pnl,
            pct: n.day.pct,
            realized: Some(n.day.realized),
            unpriced: u64::try_from(n.day.unpriced).ok(),
        }),
        open_risk: h.open_risk(),
        positions: node.map(|n| n.positions.len()),
        share_pct: plain(pct(h.equity_usd(), total_equity)),
        liveness: node.and_then(|n| stalest(n.positions.iter().filter_map(|p| p.liveness))),
        as_of: node.and_then(|n| n.as_of.clone()),
        refresh_failed: node.and_then(|n| n.refresh_failed.clone()),
    }
}

/// The stalest of `marks` that has a staleness.
fn stalest(marks: impl Iterator<Item = MarkState>) -> Option<MarkState> {
    marks
        .filter(|l| l.staleness() > 0)
        .max_by_key(|l| l.staleness())
}

/// The stalest leg's state, a disconnected leg outranking all; legs none of
/// which rank keep their own state rather than reading as none.
fn stalest_leg(marks: impl Iterator<Item = MarkState>) -> Option<MarkState> {
    marks.max_by_key(|l| match l {
        MarkState::Disconnected => u8::MAX,
        l => l.staleness(),
    })
}

/// The positions merged by `item` across the accounts, sorted by symbol, each
/// with every account's leg in link order.
fn merged(held: &[Held], since: i64) -> Vec<BookPosition> {
    let mut items: Vec<(&str, Vec<(&Held, &Position)>)> = Vec::new();
    let mut found: HashMap<&str, usize> = HashMap::new();
    for h in held {
        let Some(node) = h.account.as_ref() else {
            continue;
        };
        for p in &node.positions {
            match found.get(p.item.as_str()) {
                Some(&at) => items[at].1.push((h, p)),
                None => {
                    found.insert(&p.item, items.len());
                    items.push((&p.item, vec![(h, p)]));
                }
            }
        }
    }
    // Each item's fills beside the handle of the row that took them, gathered
    // once: a scan of every fill per item is items × fills.
    let mut fills: HashMap<&str, Vec<(&str, &Fill)>> = HashMap::new();
    for h in held {
        for fill in &h.fills {
            fills.entry(&fill.item).or_default().push((&h.row.id, fill));
        }
    }
    let mut merged: Vec<BookPosition> = items
        .into_iter()
        .map(|(item, legs)| {
            let fills = fills.get(item).map_or(&[][..], Vec::as_slice);
            position(item, &legs, fills, since)
        })
        .collect();
    merged.sort_by(|a, b| a.symbol.cmp(&b.symbol));
    merged
}

fn position(
    item: &str,
    legs: &[(&Held, &Position)],
    fills: &[(&str, &Fill)],
    since: i64,
) -> BookPosition {
    let net: Decimal = legs.iter().map(|(_, p)| p.net).sum();
    let one_side = legs
        .iter()
        .all(|(_, p)| p.net.is_sign_negative() == net.is_sign_negative());
    let cost = whole(legs.iter().map(|(_, p)| Some(p.net * p.basis?)));
    let basis = cost
        .filter(|_| one_side && !net.is_zero())
        .map(|cost| cost / net);
    // The freshest leg's mark: the latest `as_of`, else the first marked.
    let freshest = legs
        .iter()
        .filter(|(_, p)| p.mark.is_some())
        .max_by_key(|(_, p)| {
            p.as_of
                .as_deref()
                .and_then(|at| at.parse::<jiff::Timestamp>().ok())
                .map(jiff::Timestamp::as_second)
        })
        .map(|(_, p)| *p);
    // Each leg's stopped is capped at its own size, so their sum is read
    // against the gross held, never the net: opposite legs net below it.
    let stopped: Decimal = legs.iter().map(|(_, p)| p.stopped).sum();
    let gross: Decimal = legs.iter().map(|(_, p)| p.net.abs()).sum();
    BookPosition {
        item: item.to_string(),
        symbol: legs[0].1.symbol.clone(),
        net: net.normalize(),
        basis: plain(basis),
        mark: freshest.and_then(|p| p.mark),
        as_of: freshest.and_then(|p| p.as_of.clone()),
        liveness: stalest_leg(legs.iter().filter_map(|(_, p)| p.liveness)),
        unrealized: plain(whole(legs.iter().map(|(_, p)| p.unrealized))),
        day_pnl: plain(whole(legs.iter().map(|(_, p)| p.day_pnl))),
        realized_today: plain(realized_since(fills.iter().map(|(_, fill)| *fill), since)),
        stopped: stopped.normalize(),
        gross: gross.normalize(),
        accounts: legs.len(),
        legs: legs
            .iter()
            .map(|(h, p)| Holding {
                account: h.row.id.clone(),
                net: p.net,
                basis: p.basis,
                mark: p.mark,
                unrealized: p.unrealized,
                day_pnl: p.day_pnl,
                pct: p.pct,
                liveness: p.liveness,
                realized_today: plain(realized_since(
                    fills
                        .iter()
                        .filter(|(account, _)| *account == h.row.id)
                        .map(|(_, fill)| *fill),
                    since,
                )),
                stopped: p.stopped,
                stops: p.stops.clone(),
                desk_id: p.desk_id.clone(),
                owner: p.owner.clone(),
                placed_by: placed_by(p.owner.as_deref()),
                venue_held: p.venue_held,
                unconfirmed: p.unconfirmed,
            })
            .collect(),
    }
}

/// "Who placed it": each seat's legs, then `manual`'s, then `venue`'s,
/// with their open P&L and what today's fills of theirs booked.
fn placed(held: &[Held], since: i64) -> Vec<Placed> {
    /// A group's key, its legs, their unrealized and today's fills.
    type Group<'a> = (String, Vec<PlacedLeg>, Vec<Option<Decimal>>, Vec<&'a Fill>);
    fn group(groups: &mut Vec<Group<'_>>, key: String) -> usize {
        if let Some(at) = groups.iter().position(|(k, ..)| *k == key) {
            return at;
        }
        groups.push((key, Vec::new(), Vec::new(), Vec::new()));
        groups.len() - 1
    }
    let mut groups: Vec<Group> = Vec::new();
    for h in held {
        for p in h.account.iter().flat_map(|n| &n.positions) {
            let at = group(&mut groups, group_of(p.owner.as_deref()));
            groups[at].1.push(PlacedLeg {
                item: p.item.clone(),
                symbol: p.symbol.clone(),
                account: h.row.id.clone(),
                net: p.net,
            });
            groups[at].2.push(p.unrealized);
        }
        for fill in h.fills.iter().filter(|fill| is_today(fill, since)) {
            let at = group(&mut groups, group_of(fill.owner.as_deref()));
            groups[at].3.push(fill);
        }
    }
    let rank = |key: &str| match key {
        "manual" => 1,
        "venue" => 2,
        _ => 0,
    };
    groups.sort_by(|a, b| (rank(&a.0), &a.0).cmp(&(rank(&b.0), &b.0)));
    groups
        .into_iter()
        .map(|(by, legs, unrealized, fills)| Placed {
            desk_id: desk_of(&by).map(str::to_string),
            unrealized: plain(if legs.is_empty() {
                None
            } else {
                whole(unrealized)
            }),
            realized_today: plain(realized_since(fills, since)),
            by,
            legs,
        })
        .collect()
}

/// A list row's `item` and `symbol` against the query's `account` and `item`:
/// each narrows when named, `item` matching the row's item or its symbol.
fn wanted(query: &str, account: &str, item: Option<&str>, symbol: Option<&str>) -> bool {
    let want = word(query, "item").map(taji_trading::unescape);
    word(query, "account").is_none_or(|want| want == account)
        && want.is_none_or(|want| item == Some(want.as_str()) || symbol == Some(want.as_str()))
}

/// `GET /read/trading/book/trades`: every account's round trips, newest
/// first by `last_at`, each with its `account` and `placed_by`.
fn trades(rows: &[Row], read: &dyn Fn(&str) -> Option<Value>, query: &str) -> Option<Trades> {
    let limit = crate::tree::trading_limit(query).ok()?;
    let (from, to) = (bound(query, "from")?, bound(query, "to")?);
    let mut trades: Vec<BookTrade> = Vec::new();
    for row in rows {
        let Some(node) = read(&format!("trading/{}/trades?limit=10000", row.id)) else {
            continue;
        };
        // A node that is not the shape its row serves is a kernel defect: the
        // account's trades are left out and the rest still answer.
        let Ok(RoundTrips { rows: trips, .. }) = serde_json::from_value(node) else {
            continue;
        };
        for trip in trips {
            let item = Subject::Instrument(trip.instrument.clone()).to_string();
            let inside = from.is_none_or(|from| trip.last_at >= from)
                && to.is_none_or(|to| trip.last_at <= to);
            if inside && wanted(query, &row.id, Some(&item), Some(&trip.symbol)) {
                trades.push(BookTrade {
                    placed_by: placed_by(trip.owner.as_deref()),
                    trip,
                    account: row.id.clone(),
                    item,
                });
            }
        }
    }
    trades.sort_by_key(|trade| Reverse(trade.trip.last_at));
    let rows_total = trades.len();
    trades.truncate(limit);
    Some(Trades {
        rows: trades,
        rows_total,
    })
}

/// `GET /read/trading/book/orders`: every account's working orders, each
/// with its `account`, in link order. A node that is not the shape its row
/// serves is a kernel defect: that account's orders are left out.
fn orders(rows: &[Row], read: &dyn Fn(&str) -> Option<Value>, query: &str) -> BookOrders {
    let orders: Vec<BookOrder> = rows
        .iter()
        .filter_map(|row| {
            let node = read(&format!("trading/{}/orders?working=1", row.id))?;
            let orders: Orders = serde_json::from_value(node).ok()?;
            Some(
                (orders.rows.into_iter())
                    .filter(|order| wanted(query, &row.id, order.item().as_deref(), order.symbol()))
                    .map(|order| match order {
                        Order::Placed(order) => BookOrder::Placed(order),
                        Order::Held(order) => BookOrder::Held(order),
                        Order::Venue(order) => BookOrder::Venue(Box::new(BookVenueOrder {
                            account: row.id.clone(),
                            order: *order,
                        })),
                    }),
            )
        })
        .flatten()
        .collect();
    BookOrders {
        rows_total: orders.len(),
        rows: orders,
    }
}

/// `GET /read/trading/book/fills`: every account's fills, each with its
/// `account`, ascending by `at`, from ET midnight where `from` names none.
fn fills(rows: &[Row], read: &dyn Fn(&str) -> Option<Value>, query: &str) -> Option<Fills> {
    let held = held(rows, read);
    let from = bound(query, "from")?.unwrap_or_else(|| since_of(&held));
    let to = bound(query, "to")?;
    let mut fills: Vec<BookFill> = held
        .into_iter()
        .flat_map(|h| {
            let account = h.row.id.clone();
            h.fills.into_iter().map(move |fill| BookFill {
                account: account.clone(),
                fill,
            })
        })
        .filter(|row| wanted(query, &row.account, Some(&row.fill.item), None))
        .filter(|row| row.fill.at >= from && to.is_none_or(|to| row.fill.at <= to))
        .collect();
    fills.sort_by_key(|row| row.fill.at);
    Some(Fills(fills))
}

#[cfg(test)]
pub(crate) mod tests;
