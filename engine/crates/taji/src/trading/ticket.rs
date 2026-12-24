//! The ticket: the draft's face, and the gate speaking before the click.
//!
//! Every string the ticket node carries is authored here; a client renders it
//! verbatim. What the page shows and what the click arms
//! are the same [`HumanOrder`](taji_trading::HumanOrder), read off the draft
//! without minting an intent id.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use schemars::JsonSchema;
use serde::Serialize;
use taji_brokerage::calendar::equity_session;
use taji_brokerage::capabilities::{EquitySession, ProtectionCapability};
use taji_brokerage::facts::Ticks;
use taji_brokerage::intent::{
    self, Instrument, NetPrice, OptionRight, OrderKind, Side, Tif, TifWord, Trail,
};
use taji_brokerage::preview::FillPreview;
use taji_brokerage::residency::holds_a_pair;
use taji_brokerage::spread::NetQuote;
use taji_brokerage::{DataProduct, InstrumentClass, Preview, StreamAsk, Subject, Update};
use taji_trading::accounts::Brokerage;
use taji_trading::hub::{Feed, HistoryPlane, net_quote};
use taji_trading::instrument::{of_item, snap, tick_at};
use taji_trading::route::AssetFacts;
use taji_trading::{
    Actor, BreakKind, BreakRow, Draft, EXTENDED_BRACKET, Exec, ExitBy, Funds, HumanOrder, PaneRef,
    Size, Track, TradingModel, Verdict, default_pair, distance, exit_by, funds_pct, next_pair_qty,
    reward_risk, stop_distance, trail_line,
};
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use uuid::Uuid;

use crate::study::compare::IdeaCompare;
use crate::trading::config;
use crate::trading::stakes::sized_at;
use crate::wire::{OrderType, TicketRoute};

/// The verbatim line under an agent draft, the mock's `trade.agent.verbatim`.
/// Not paraphrasable.
const VERBATIM: &str = "The agent stages through the same catalog your click uses; sending waits for you or an approval.";

/// What the ticket holds between pushes. The draft itself lives in the model;
/// this is only the advisory render and the token that keeps it honest.
#[derive(Debug, Default)]
pub struct TicketState {
    /// The last verdict the gate rendered, or `None` while the first is in
    /// flight.
    pub verdict: Option<Result<Verdict, String>>,
    /// An option draft's `preview_order` beside that verdict: its payoff, a
    /// spread's net and natural too.
    pub preview: Option<Result<Preview, String>>,
    /// The facts the row's venue served on the traded item at that render,
    /// which the face's route weighs.
    pub asset: AssetFacts,
    /// The draft's rev at the last [`Self::reset`]: a draft changed under it
    /// is a tracked re-price.
    pub rev: Uuid,
    /// A tracked re-price since the gate was last re-asked.
    repriced: bool,
    /// When a re-price last re-asked the gate.
    asked: Option<Instant>,
    /// The render the face may show. Bumped by every edit.
    token: u64,
    in_flight: bool,
    /// A render landed since the last re-quote: ticks drained before it are
    /// older than its net.
    landed: bool,
}

impl TicketState {
    /// A field changed. Returns the token to evaluate under, or `None` when a
    /// render is already in flight — the debounce keeps exactly one on the
    /// wire, and [`Self::landed`] re-issues for the edits that arrived while it
    /// was out.
    pub fn touched(&mut self) -> Option<u64> {
        self.token += 1;
        (!self.in_flight).then(|| {
            self.in_flight = true;
            self.token
        })
    }

    /// A render landed. Keeps it only when it is the current one; returns the
    /// token to re-issue under when a later edit is still unanswered.
    pub fn landed(
        &mut self,
        token: u64,
        verdict: Result<Verdict, String>,
        preview: Option<Result<Preview, String>>,
        asset: AssetFacts,
    ) -> Option<u64> {
        self.in_flight = false;
        if token == self.token {
            self.verdict = Some(verdict);
            self.preview = preview;
            self.asset = asset;
            self.landed = true;
            return None;
        }
        self.in_flight = true;
        Some(self.token)
    }

    /// Forget the last render — a fresh draft, `rev`, has not been answered for yet.
    pub fn reset(&mut self, rev: Uuid) {
        self.rev = rev;
        self.verdict = None;
        self.preview = None;
        self.asset = AssetFacts::default();
        self.token += 1;
    }

    /// Whether a render is out.
    #[must_use]
    pub fn busy(&self) -> bool {
        self.in_flight
    }

    /// The landed preview's market figures re-set off `net`, as
    /// `preview_order` sets them: `net`, `natural` and `fill`. The rest, the
    /// verdict and the venue's estimate included, stays the last render's;
    /// `payoff` is off the draft's own net, so no quote moves it. `false`
    /// where no preview with a net has landed, or its net is newer.
    fn requoted(&mut self, kind: &OrderKind, net: NetQuote) -> bool {
        let Some(Ok(preview)) = &mut self.preview else {
            return false;
        };
        if preview.net.is_none_or(|landed| net.ts < landed.ts) {
            return false;
        }
        preview.fill = FillPreview::on_net(kind, &net);
        preview.natural = Some(net.ask);
        preview.net = Some(net);
        true
    }
}

/// The least time between two re-quotes a draft's moving quotes ask for.
pub const REQUOTE: Duration = Duration::from_millis(250);

/// The least time between two re-asks of the gate a tracking draft's
/// re-prices cause (each is a venue preview).
pub const REEVALUATE: Duration = Duration::from_secs(5);

/// Why a tracked price holds while its hold has no two-sided row.
pub const NO_QUOTE: &str = "no quote to track";

/// An open draft's hold on its quotes stream, the hub's one `/ws/market`
/// serves ([`quoted`]'s item), its newest net, and the ladder its price
/// moves on.
pub struct DraftQuotes {
    item: Subject,
    held: Result<Feed, String>,
    net: Option<NetQuote>,
    /// The newest row's vendor says it is delayed.
    delayed: bool,
    moved: bool,
    last: Option<Instant>,
    /// Why the tracked price holds; `None` while it follows or nothing tracks.
    why: Option<String>,
    repriced: Option<Instant>,
    /// [`ladder`]'s until the venue's read ([`stated`]) answers, then the venue's.
    ticks: Option<Ticks>,
    stated: Option<oneshot::Receiver<Option<Ticks>>>,
}

impl DraftQuotes {
    fn open(
        plane: &dyn HistoryPlane,
        item: Subject,
        ticks: Option<Ticks>,
        stated: oneshot::Receiver<Option<Ticks>>,
    ) -> Self {
        let ask = StreamAsk {
            product: DataProduct::Quotes,
            symbols: vec![item.clone()],
            timeframe: None,
            since_utc: None,
            session: Some(EquitySession::H24),
            words: BTreeMap::new(),
        };
        let held = plane
            .stream(&ask, &taji_trading::hub::quote_policy())
            .map_err(|refused| crate::wire::data::stream_refusal_words(&refused));
        if let Err(why) = &held {
            log::info!("{item} streams nothing: {why}");
        }
        Self {
            item,
            held,
            net: None,
            delayed: false,
            moved: false,
            last: None,
            why: None,
            repriced: None,
            ticks,
            stated: Some(stated),
        }
    }

    /// `draft`'s tracking face where it tracks: its anchor and why its price
    /// holds, [`NO_QUOTE`] where this hold is not `draft`'s own.
    #[must_use]
    pub fn track(&self, draft: &Draft) -> Option<TrackFace> {
        let anchor = draft.track?;
        let held = if quoted(draft).as_ref() == Some(&self.item) {
            self.why.clone()
        } else {
            Some(NO_QUOTE.to_string())
        };
        Some(TrackFace { anchor, held })
    }

    /// The ladder `draft`'s price moves on: this hold's where it is
    /// `draft`'s own, else [`ladder`]'s.
    #[must_use]
    pub fn ticks(&self, draft: &Draft) -> Option<Ticks> {
        if quoted(draft).as_ref() == Some(&self.item) {
            self.ticks.clone()
        } else {
            ladder(draft)
        }
    }

    /// The newest net a tracked price follows, or why it cannot before the
    /// seat is asked: the stream refused or lapsed, no two-sided row, or a
    /// delayed row under a `live` draft (the rule `rest_at_mid` applies to
    /// an indicative mid).
    fn usable(&self, live: bool) -> Result<NetQuote, String> {
        match (&self.held, self.net) {
            (Err(why), _) => Err(why.clone()),
            (_, None) => Err(NO_QUOTE.to_string()),
            _ if live && self.delayed => {
                Err("a live order does not track a delayed quote".to_string())
            }
            (_, Some(net)) => Ok(net),
        }
    }

    /// Takes the venue's ladder once its read answers: whether it changed.
    fn restate(&mut self) -> bool {
        let Some(read) = &mut self.stated else {
            return false;
        };
        match read.try_recv() {
            Ok(ticks) => {
                self.stated = None;
                let changed = ticks != self.ticks;
                self.ticks = ticks;
                changed
            }
            Err(oneshot::error::TryRecvError::Empty) => false,
            Err(oneshot::error::TryRecvError::Closed) => {
                self.stated = None;
                false
            }
        }
    }

    /// A lone instrument's newest quote where this holds `draft`'s own;
    /// `None` for a spread, whose face is its preview's net.
    #[must_use]
    pub fn quote(&self, draft: &Draft) -> Option<NetQuote> {
        (draft.legs.is_empty() && quoted(draft).as_ref() == Some(&self.item))
            .then_some(self.net)
            .flatten()
    }

    /// Drains the stream's rows into its newest net.
    fn drain(&mut self) {
        let Ok(feed) = &mut self.held else {
            return;
        };
        for update in feed.drain() {
            match update {
                Update::Quote(row) => {
                    self.moved = true;
                    self.net = net_quote(&row);
                    self.delayed = row.delayed == Some(true);
                }
                Update::Lapsed { reason, .. } => {
                    self.held = Err(reason);
                    return;
                }
                // Unpriced until the next row.
                Update::Shut { .. } => {
                    self.moved = true;
                    self.net = None;
                }
                Update::Refused(missing) => {
                    self.held = Err(taji_trading::hub::reason(&missing.error).to_string());
                    return;
                }
                _ => {}
            }
        }
    }
}

/// Taji's table ladder for `draft`'s price: a spread's net ladder off its
/// first leg ([`taji_brokerage::facts::Facts::net_ticks_of`]), else its item's; `None` where the table holds none.
#[must_use]
pub fn ladder(draft: &Draft) -> Option<Ticks> {
    match draft.legs.first() {
        Some(leg) => taji_brokerage::facts::Facts::table(&leg.instrument).net_ticks_of(&draft.legs),
        None => of_item(&draft.symbol)?.facts.ticks,
    }
}

/// `model`'s venue's own ladder for `draft`'s price ([`TradingModel::facts`],
/// as a price refusal reads them): a spread's net ladder off its first leg's
/// ([`taji_brokerage::facts::Facts::net_ticks_of`]), else its instrument's. Read once, off the caller's turn.
fn stated(model: &TradingModel, draft: &Draft, tokio: &Handle) -> oneshot::Receiver<Option<Ticks>> {
    let (tx, rx) = oneshot::channel();
    let instrument = match (draft.legs.first(), &draft.symbol) {
        (Some(leg), _) => leg.instrument.clone(),
        (None, Subject::Instrument(instrument)) => instrument.clone(),
        // `quoted` holds no other draft.
        (None, _) => return rx,
    };
    let (model, legs) = (model.clone(), draft.legs.clone());
    tokio.spawn(async move {
        let facts = model.facts(instrument, model.venue_provider()).await;
        let ticks = if legs.is_empty() {
            facts.ticks
        } else {
            facts.net_ticks_of(&legs)
        };
        let _ = tx.send(ticks);
    });
    rx
}

/// The item a draft quotes as: a spread's legs' `spread:` item, whatever
/// each opens or closes, a lone instrument its own; `None` for any other
/// draft.
fn quoted(draft: &Draft) -> Option<Subject> {
    if draft.legs.is_empty() {
        return matches!(draft.symbol, Subject::Instrument(_)).then(|| draft.symbol.clone());
    }
    Some(Subject::Spread(
        (draft.legs.iter())
            .map(|leg| intent::Leg {
                effect: None,
                ..leg.clone()
            })
            .collect(),
    ))
}

/// What a re-quote turn moved, an account at most once in each.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Requoted {
    /// The accounts whose face is re-pushed.
    pub faces: Vec<String>,
    /// The accounts whose gate a tracked re-price re-asks.
    pub reask: Vec<String>,
}

/// The accounts whose open ticket was re-quoted, no vendor asked: its
/// quotes stream moved since the last render landed, no render is out (its
/// answer is newer), and [`REQUOTE`] has passed since the last. A lone
/// instrument's face reads its hold's newest quote ([`DraftQuotes::quote`]); a
/// spread's re-quotes where its newest row is priced ([`net_quote`]) and no
/// older than the landed net, and only its market figures move
/// ([`TicketState::requoted`]). `held` keeps one [`DraftQuotes`] per staged
/// draft; a ticket placed, cleared or closed (the window's close is
/// `draft/clear`) has no draft on its model, so its hold is dropped, which
/// detaches the upstream. A hold opens with the table's ladder and reads its
/// venue's on `tokio` ([`stated`]); the face re-pushes when that changes it.
///
/// A tracking draft is re-priced off its hold every turn, an evaluation out
/// or not, at most once per [`REQUOTE`] ([`retrack`]); its re-prices re-ask
/// the gate at most once per [`REEVALUATE`] and never while a render is out.
pub fn requote(
    models: &[TradingModel],
    held: &mut BTreeMap<String, DraftQuotes>,
    tickets: &mut BTreeMap<String, TicketState>,
    plane: &dyn HistoryPlane,
    tokio: &Handle,
    now: Instant,
) -> Requoted {
    let open: BTreeMap<String, (&TradingModel, Draft, Subject, OrderKind)> = models
        .iter()
        .filter_map(|model| {
            let draft = model.draft()?;
            let item = quoted(&draft)?;
            // The order's kind alone: a composed intent would mint an id each turn.
            let kind = draft.order(model.account()).kind;
            Some((model.account().to_string(), (model, draft, item, kind)))
        })
        .collect();
    held.retain(|account, quotes| {
        open.get(account)
            .is_some_and(|(.., item, _)| *item == quotes.item)
    });
    let mut requoted = Requoted::default();
    for (account, (model, draft, item, kind)) in open {
        let lone = !matches!(item, Subject::Spread(_));
        let quotes = (held.entry(account.clone())).or_insert_with(|| {
            DraftQuotes::open(plane, item, ladder(&draft), stated(model, &draft, tokio))
        });
        let restated = quotes.restate();
        // A relaunch restores a draft before any edit seats its state.
        let ticket = tickets.entry(account.clone()).or_default();
        if std::mem::take(&mut ticket.landed) {
            quotes.moved = false;
        }
        quotes.drain();
        let tracked = if draft.track.is_some() {
            retrack(model, &draft, quotes, ticket, now)
        } else {
            quotes.why = None;
            false
        };
        if ticket.repriced
            && !ticket.busy()
            && (ticket.asked).is_none_or(|at| now.saturating_duration_since(at) >= REEVALUATE)
        {
            ticket.repriced = false;
            ticket.asked = Some(now);
            requoted.reask.push(account.clone());
        }
        if refaced(quotes, ticket, lone, &kind, now) || tracked || restated {
            requoted.faces.push(account);
        }
    }
    requoted
}

/// One tracking turn of `draft`: re-priced off `quotes` where [`REQUOTE`]
/// has passed since its last re-price, else why it holds. Whether its face
/// moved: a re-price, or why it holds changed.
fn retrack(
    model: &TradingModel,
    draft: &Draft,
    quotes: &mut DraftQuotes,
    ticket: &mut TicketState,
    now: Instant,
) -> bool {
    let mut repriced = false;
    let why = match quotes.usable(draft.live) {
        Err(why) => Some(why),
        Ok(_)
            if (quotes.repriced).is_some_and(|at| now.saturating_duration_since(at) < REQUOTE) =>
        {
            quotes.why.clone()
        }
        Ok(net) => match model.retrack(draft.rev, &net, quotes.ticks.as_ref()) {
            Ok(moved) => {
                if moved {
                    (quotes.repriced, ticket.repriced, repriced) = (Some(now), true, true);
                }
                None
            }
            Err(refusal) => Some(refusal.to_string()),
        },
    };
    let changed = why != quotes.why;
    quotes.why = why;
    repriced || changed
}

/// Whether the face re-quotes off `quotes` this turn, by [`requote`]'s rule.
fn refaced(
    quotes: &mut DraftQuotes,
    ticket: &mut TicketState,
    lone: bool,
    kind: &OrderKind,
    now: Instant,
) -> bool {
    if !quotes.moved
        || ticket.busy()
        || quotes
            .last
            .is_some_and(|last| now.saturating_duration_since(last) < REQUOTE)
    {
        return false;
    }
    if lone {
        // Its face reads the hold's quote, `null` while its source is shut.
        quotes.moved = false;
        quotes.last = Some(now);
        return true;
    }
    let Some(net) = quotes.net else {
        return false;
    };
    quotes.moved = false;
    quotes.last = Some(now);
    ticket.requoted(kind, net)
}

/// Why a draft's pairs do not all go to the venue with its entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unsent {
    /// The words why the row cannot send them.
    Dropped(String),
    /// The words the place is refused `held_exits` with: Taji holds them.
    Held(String),
}

/// [`taji_trading::route::drops`] for `staged` on `account`'s row, then
/// `held`: over shares the row already holds a plan anchors on them, so the
/// model's place refuses the bracket. No row sends a pair's crypto bracket.
/// A draft with no pairs drops nothing. Then the legs the row leaves Taji to
/// hold ([`Draft::held_pairs`]).
#[must_use]
pub fn drops(
    staged: &Draft,
    cap: &ProtectionCapability,
    account: &str,
    held: bool,
) -> Option<Unsent> {
    if staged.pairs.is_empty() {
        return None;
    }
    if staged.symbol.class() == Some(InstrumentClass::Crypto) {
        return Some(Unsent::Dropped(format!(
            "{account} does not send a crypto bracket"
        )));
    }
    taji_trading::route::drops(
        account,
        holds_a_pair(cap.native_bracket),
        staged.inferred.exec.word(),
        staged.tif.tif_word().wire(),
        !staged.entry_session().is_regular(),
    )
    .or_else(|| held.then(|| format!("a bracket rides an entry on a flat {}", staged.symbol)))
    .map(Unsent::Dropped)
    .or_else(|| staged.held_pairs(account, cap).map(Unsent::Held))
}

/// What `trading/<acct>/ticket` reads: the staged draft's face, what the
/// window's ticket draws, or nothing staged.
#[derive(Serialize, JsonSchema)]
#[serde(untagged)]
pub enum Ticket {
    Order(Box<OrderTicket>),
    Spread(Box<SpreadTicket>),
    Unstaged(Unstaged),
}

/// A row with nothing staged.
#[derive(Serialize, JsonSchema)]
pub struct Unstaged {
    /// `false`.
    pub staged: bool,
}

impl Ticket {
    #[must_use]
    pub fn unstaged() -> Self {
        Self::Unstaged(Unstaged { staged: false })
    }

    /// `origin` and the comparison the draft names on an agent draft's proposal; a hand's draft, or nothing staged, unchanged.
    #[must_use]
    pub fn with_proposal(
        mut self,
        origin: Vec<crate::badge::Sourced>,
        instruments: Option<IdeaCompare>,
    ) -> Self {
        let face = match &mut self {
            Self::Order(ticket) => &mut ticket.face,
            Self::Spread(ticket) => &mut ticket.face,
            Self::Unstaged(_) => return self,
        };
        let staged = staged_row(&face.kind);
        if let Some(actor) = &mut face.actor
            && actor.pane.is_none()
        {
            actor.origin = origin;
            actor.instruments = instruments.map(|compare| StagedCompare {
                staged: staged.and_then(|(item, pays)| {
                    let row = compare.rows.iter().position(|row| {
                        row.pays == pays
                            && (row.symbol.as_deref())
                                .and_then(|symbol| taji_brokerage::parse_item(symbol).ok())
                                .is_some_and(|symbol| symbol == item)
                    });
                    row.and_then(|row| u32::try_from(row).ok())
                }),
                compare,
            });
        }
        self
    }
}

/// The item a comparison row names for the draft `kind` sends, and how that row pays: an
/// order's instrument, bracketed; a spread's legs' one underlying, settled.
fn staged_row(kind: &OrderKind) -> Option<(Subject, crate::study::compare::IdeaPays)> {
    use crate::study::compare::IdeaPays;
    match kind {
        OrderKind::Order { instrument, .. } => {
            Some((Subject::Instrument(instrument.clone()), IdeaPays::Bracket))
        }
        OrderKind::Spread { legs, .. } => {
            let mut under =
                (legs.iter()).map(|leg| Subject::Instrument(leg.instrument.clone()).underlying());
            let first = under.next()??;
            under
                .all(|item| item.as_ref() == Some(&first))
                .then_some((first, IdeaPays::Spread))
        }
    }
}

/// A one-instrument draft's face.
#[derive(Serialize, JsonSchema)]
pub struct OrderTicket {
    #[serde(flatten)]
    pub face: TicketFace,
    /// The symbol's tick and multiplier, as the chart's `view` carries them.
    pub instrument: Option<crate::tree::InstrumentSpec>,
    /// The header's own numbers unformatted (what a drag needs) and the ticket's figures beside them, `null` unknown.
    pub prices: Figures,
    /// The instrument's bid, ask and mid at `ts`, its quotes stream's newest two-sided row, re-pushed as it ticks; `null` before that row or while its source is shut.
    pub quote: Option<NetQuote>,
    /// `quote`'s ask − bid; `null` without a `quote`.
    pub spread: Option<Decimal>,
    /// `prices.entry` against the side of `quote` the order trades at, a buy's ask and a sell's bid, in whole ticks of the instrument's ladder between them: `Ask`, `Ask − 34`, `Bid + 2`; `null` without a `quote` or a tick Taji knows.
    pub price_against: Option<String>,
    /// A stop limit's limit the same way; `null` off a stop limit.
    pub limit_against: Option<String>,
}

/// A spread draft's face: one combo price, the legs in place of pairs, no budget or bracket.
#[derive(Serialize, JsonSchema)]
pub struct SpreadTicket {
    #[serde(flatten)]
    pub face: TicketFace,
    pub prices: NetPrices,
    /// What `orders/option/preview` previews of the draft at the last evaluation (with no quote, `payoff` off the draft's net and Taji's multiplier), its refusal, or `null` until it lands; a re-quote re-sets `net`, `natural` and `fill`.
    pub preview: Option<TicketPreview>,
}

/// A spread draft's last evaluated preview, or why there is none.
#[derive(Serialize, JsonSchema)]
#[serde(untagged)]
pub enum TicketPreview {
    Previewed(Box<Preview>),
    Refused(PreviewRefusal),
}

/// Why the last evaluation answered no preview.
#[derive(Serialize, JsonSchema)]
pub struct PreviewRefusal {
    /// The preview route's own refusal words.
    pub error: String,
}

/// What every face carries; every string is authored here and drawn verbatim.
#[derive(Serialize, JsonSchema)]
pub struct TicketFace {
    /// `true`.
    pub staged: bool,
    /// The staged draft's, which its Send names to `draft/place`.
    pub rev: Uuid,
    /// `<symbol> · <BUY|SELL> · <TYPE> <price>`, the price at the instrument's precision; a spread's `<symbol> · SPREAD · <DEBIT|CREDIT|EVEN> <net>`.
    pub header: String,
    pub class: Option<InstrumentClass>,
    /// The order `draft/place` sends, which the window's live Confirm previews at `trading/orders/<class>/preview`.
    pub kind: OrderKind,
    /// The entry's word; a spread's `limit`.
    pub order_type: crate::wire::OrderType,
    /// A trailing stop's trail as stated and `line`, its trigger at the spot; `null` otherwise.
    pub trail: Option<TrailFace>,
    /// The ladder the price, a spread's net, moves on: what the row's venue states for the contract once its read answers, Taji's table until then; `null` where neither knows one.
    pub ticks: Option<Ticks>,
    /// The side of its quote the price, a spread's net, follows, and whether it holds; `null` while it does not track.
    pub track: Option<TrackFace>,
    /// `routed: <acct>`, the handle alone beside a refused route.
    pub account: String,
    /// What `trading/orders/<class>/route` answers for this draft named to this row over the facts the last evaluation read from its venue, or its refusal: the live-intent rule and the venue's certain refusals (a price at or under 0, an off-tick price, an off-step or under-minimum qty, an order under the minimum, a time in force the class does not take, fractional on a whole-share name) read before the click.
    pub route: crate::wire::TicketRoute,
    /// An agent's proposal; `null` on the hand's.
    pub actor: Option<Proposal>,
    pub controls: Controls,
    /// Every figure with the basis it was derived from: `Quantity`; `Risk to stop` Σ qtyᵢ·|anchor − stopᵢ| (a spread's Σ qtyᵢ·|stopᵢ − net|·multiplier in dollars, none without a multiplier); `Reward to take`; `R multiple`; `Cost` qty × price × point value (none without a point value; a future's is `Notional`, no margin guessed; a pair's names its dollars); `Breakeven` a single leg's strike ± premium; `Tick` dollars per tick at the anchor's rung, per contract or share; `Notional` an equity's at its limit, else its stop, else the price seen. A pair's units print as the draft carries them.
    pub stats: Vec<Stat>,
    /// The rows the risk gate answered: `[label, value, the row's key or ""]`; a spread's a row per tranche `exits` `<n> combo[s] · stop <stop> <word> · take <take> <word>` (no take, no ` · take`); under a `notice` its `session` row `regular — bracket works from <open>` (`notice`'s `<open>`).
    pub gate: Vec<(&'static str, String, &'static str)>,
    pub disposition: Disposition,
    /// The bracket row, and what the click actually sends, or where the venue does not take every leg with the entry the words `draft/place` is refused `held_exits` with; a spread's `+1 <contract> · −1 <contract>`.
    pub legs: String,
    /// While the clock is outside the regular session, `<open>` the next regular open as `Mon 09:30 ET` (the date beside the weekday when it is more than six days away, `Mon Dec 28 09:30 ET`): for an extended-hours entry carrying pairs, which goes in the regular session, `<venue> can't attach take-profit/stop-loss to extended-hours orders. This bracket goes live at the open, <open>.`; for a stop or a stop limit on an equity or an option sent in the regular session, `<venue> holds this stop until the open, <open>; it can't trigger before then.`; for a limit, a market or a spread sent there, `<venue> takes this order in the regular session only. It queues for the open, <open>.`, or `It queues for the open, <open>.` alone where the draft chose the regular session. Then, while Taji's record of the account and its venue disagree on the drafted instrument (an open break, a crypto fee's excepted), after a space, `Taji shows <expected> <symbol>, <venue> shows <actual>. Your order still goes to <venue>; the position and P&L shown here may be off until they agree.` (an order break's: `Taji's book and <venue> disagree on <symbol>. Your order still goes to <venue>; ...`). Else `null`. A spread's is the session one, then, with exits, after a space, `Taji holds this spread's exits itself, at every venue, and only while Taji runs; <venue> rests the entry only.`
    pub notice: Option<String>,
    /// What the click sends: `Send bracket — <Buy|Sell> <qty> <symbol> <type> <price> · TP <take> · SL <stop>` (`· <n> exits` for several pairs, `· from <open>` under a `notice`, `notice`'s `<open>`), `Send — <qty> <symbol> <TYPE>` without pairs, `Replace — …` in place of either for a draft that `replaces` an order (`Replace — <Buy|Sell> <qty> <symbol> <TYPE>` without pairs), `Cannot send — <drops>; clear the pairs` while `drops` is not `null`; a spread's `Send — <n> combo[s] <symbol> <debit|credit|even> <net>`, suffixed ` · SL <stop>` and ` · TP <take>` for one tranche, ` · <n> exits` for several.
    pub send: String,
    /// `null`, or the words why this row cannot send the pairs (`<acct> does not send a crypto bracket`, `<acct> does not send bracket`, `a bracket's entry is market, limit, stop or stop limit`, `a bracket is day or gtc`, the extended-hours words, `a bracket rides an entry on a flat <symbol>` over shares the row holds; first true wins).
    pub drops: Option<String>,
    /// The word on the button that drops the draft: `Discard`.
    pub discard: &'static str,
    /// False while `drops` is not `null`, once the gate refused, and while `route` is a refusal.
    pub can_send: bool,
}

/// A tracking draft's anchor and whether its price follows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct TrackFace {
    /// The side of the quote the price follows.
    pub anchor: Track,
    /// `null` while the price follows its quote, else why it holds: `no quote to track`, `a live order does not track a delayed quote`, `a plan is written over this entry`, the quotes stream's refusal words, or the seat's refusal words.
    pub held: Option<String>,
}

/// A trailing stop's trail: `amount` or `percent`, as stated.
#[derive(Serialize, JsonSchema)]
pub struct TrailFace {
    /// The trail in price units; absent when it was stated as a percent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount: Option<f64>,
    /// The trail in percent; absent when it was stated as an amount.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub percent: Option<f64>,
    /// The trigger's price at the spot, `null` where it cannot be placed.
    pub line: Option<Decimal>,
}

/// The header's own numbers, unformatted: the entry and pairs a drag needs and
/// the figures the ticket shows beside them, `null` unknown.
#[derive(Serialize, JsonSchema)]
pub struct Figures {
    /// The draft's entry price.
    pub entry: Decimal,
    /// `qty` after the split.
    pub pairs: Vec<PairFigures>,
    /// The share one more pair would take.
    pub next_pair_qty: Decimal,
    /// The pair an exit switched on starts at, 75 and 25 ticks off the anchor, `take_by`/`stop_by` over the draft's whole qty; `null` on a symbol whose tick Taji does not know.
    pub defaults: Option<DefaultPair>,
    /// The percent of buying power the size spends.
    pub funds_pct: Option<Decimal>,
}

/// One exit pair's prices and share after the split, and its figures.
#[derive(Serialize, JsonSchema)]
pub struct PairFigures {
    /// The take price; `null` for a runner, a pair with no take.
    pub take: Option<Decimal>,
    /// The stop price.
    pub stop: Decimal,
    /// The pair's share of the draft's quantity.
    pub qty: Decimal,
    /// |take − anchor| ÷ |anchor − stop|, two decimals; `null` a runner's.
    pub reward_risk: Option<Decimal>,
    /// Off the anchor: whole ticks, the rest two decimals, `usd` over the pair's share.
    pub take_by: Option<ExitBy>,
    pub stop_by: ExitBy,
}

/// The exit pair a switched-on exit starts at.
#[derive(Serialize, JsonSchema)]
pub struct DefaultPair {
    /// The take price, 75 ticks off the anchor and snapped to the instrument's tick.
    pub take: Option<Decimal>,
    /// The stop price, 25 ticks off the anchor and snapped to the instrument's tick.
    pub stop: Decimal,
    pub take_by: Option<ExitBy>,
    pub stop_by: ExitBy,
}

/// A spread's prices: its net, and no pairs.
#[derive(Serialize, JsonSchema)]
pub struct NetPrices {
    /// The combo's net price, signed; `null` while the draft has none.
    pub entry: Option<Decimal>,
    /// Always empty.
    pub pairs: Vec<PairFigures>,
}

/// An agent's or a plugin pane's draft's provenance line.
#[derive(Serialize, JsonSchema)]
pub struct Proposal {
    /// `PROPOSAL · agent`, or `STAGED · <who>'s pane`, `<who>` being `<plugin>@<version>` for a written plugin and `<plugin> <version>` for an installed one.
    pub chip: String,
    /// The reason the agent gave; empty for a pane.
    pub rationale: String,
    /// The fixed line shown under the draft, not paraphrased: the agent's, or `<who>'s pane staged this; sending is yours.`
    pub verbatim: String,
    /// Each Desk custom the agent that staged this draft, and each agent that edited it since, had read by then, oldest first, as `GET /read/approvals`' `origin` lists them, each badge as of that stage or edit; `[]` for none.
    pub origin: Vec<crate::badge::Sourced>,
    /// The comparison the agent's stage named (`draft/stage`'s `compare`), kept through edits until one names `side`; `null` with none, and once the kernel no longer keeps it.
    pub instruments: Option<StagedCompare>,
    /// The plugin whose pane staged this draft; `null` for the agent's.
    pub pane: Option<PaneRef>,
}

/// A kept instrument comparison, and the row of it this draft trades.
#[derive(Serialize, JsonSchema)]
pub struct StagedCompare {
    #[serde(flatten)]
    pub compare: IdeaCompare,
    /// The row this draft trades: an order's by `symbol`, a spread's by its legs' underlying; `null` where none matches.
    pub staged: Option<u32>,
}

/// The ticket's chips.
#[derive(Serialize, JsonSchema)]
pub struct Controls {
    pub budgets: Vec<BudgetChip>,
    /// The draft's risk budget, `""` with none.
    pub budget: String,
    /// `DAY`, `GTC`, and `IOC` always disabled.
    pub tif: Vec<Chip>,
    /// `REGULAR`, `EXTENDED`, `24H`, posting the lower-case word.
    pub session: Vec<Chip>,
    /// The session "Fill order outside RTH" sends: `24h` at night, else `extended`.
    pub outside_rth: EquitySession,
    /// The take and stop toggles.
    pub exits: Toggle,
    /// `Bid`, `Mid`, `Ask` posting `bid`, `mid`, `ask` as `track`, `on` the one the price follows, never disabled; `[]` on a draft that is neither a limit nor a spread.
    pub track: Vec<Chip>,
}

/// One control chip: `value` is the word it posts back on change.
#[derive(Serialize, JsonSchema)]
pub struct Chip {
    /// The chip's face.
    pub label: String,
    /// The word it posts back on change.
    pub value: String,
    /// Whether the draft currently has this value.
    pub on: bool,
    /// Whether the chip cannot be picked; `reason` says why when it is the session's.
    pub disabled: bool,
    /// Why it is disabled, where the session and pairs would meet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
}

/// One risk budget chip.
#[derive(Serialize, JsonSchema)]
pub struct BudgetChip {
    /// The budget in dollars as drawn, `$<n>`.
    pub label: String,
    /// The budget in dollars, the number the chip posts back.
    pub value: String,
    /// Whether the draft's risk budget is this one.
    pub on: bool,
}

/// A control that is on or off with a reason.
#[derive(Serialize, JsonSchema)]
pub struct Toggle {
    /// Whether the take and stop cannot be switched on.
    pub disabled: bool,
    /// Why it is disabled.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
}

/// One figure, its value and what it was derived from.
#[derive(Serialize, JsonSchema)]
pub struct Stat {
    pub label: StatLabel,
    /// The figure formatted for display: dollars, points, `<n>R` or a count.
    pub value: String,
    /// What the figure was derived from, in words.
    pub basis: String,
}

/// Which figure a stat row is.
#[derive(Clone, Copy, Serialize, JsonSchema)]
pub enum StatLabel {
    Quantity,
    #[serde(rename = "Risk to stop")]
    RiskToStop,
    #[serde(rename = "Reward to take")]
    RewardToTake,
    #[serde(rename = "R multiple")]
    RMultiple,
    Cost,
    /// A future's in place of `Cost`, and an equity's at the price seen.
    Notional,
    /// Dollars per tick at the anchor's rung, per contract or share.
    Tick,
    /// A single leg's strike ± premium.
    Breakeven,
}

fn stat(label: StatLabel, value: String, basis: impl Into<String>) -> Stat {
    Stat {
        label,
        value,
        basis: basis.into(),
    }
}

/// The gate's chip.
#[derive(Serialize, JsonSchema)]
pub struct Disposition {
    /// The chip's words: `REFUSED · <reason>` (the gate's, else the route's refusal), `ADVISORY · ASKING`, `ADVISORY · UNANSWERED` or `ADVISORY · CLEAR`.
    pub chip: String,
    pub tone: Tone,
    /// What the gate's answer means for the click.
    pub note: String,
}

/// How the gate's chip reads.
#[derive(Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    Mute,
    Bad,
    Ok,
}

/// The whole face. `route` is what `trading/orders/<class>/route` answers for
/// this draft named to its row, or the refusal; `drops` is [`drops`] for that
/// row; `funds` is `TradingModel::funds` for the draft's symbol; `now` is
/// the instant the clock's session and the next open are read at; `preview` a spread's last evaluated one; `broken`
/// [`TradingModel::broken`] for the draft's symbol; `quote` [`DraftQuotes::quote`] for the draft;
/// `track` [`DraftQuotes::track`]; `ticks` [`DraftQuotes::ticks`], or [`ladder`] with no hold.
/// `None` for an order with no entry, which no draft composes.
#[must_use]
#[allow(
    clippy::too_many_arguments,
    reason = "each is a separate read the face is built from"
)]
pub fn payload(
    order: &HumanOrder,
    staged: &Draft,
    size: Size,
    verdict: Option<&Result<Verdict, String>>,
    route: TicketRoute,
    drops: Option<Unsent>,
    funds: &Funds,
    now: jiff::Timestamp,
    preview: Option<&Result<Preview, String>>,
    broken: Option<&BreakRow>,
    quote: Option<NetQuote>,
    track: Option<TrackFace>,
    ticks: Option<Ticks>,
) -> Option<Ticket> {
    let per_point = funds.per_point;
    let face = face(&order.kind)?;
    if !order.kind.legs().is_empty() {
        return Some(spread_payload(
            order, staged, verdict, route, now, face, preview, track, ticks,
        ));
    }
    let (clock, open) = (equity_session(now), taji_trading::next_open_words(now));
    let header = header(&face, &staged.symbol);
    let Face {
        instrument,
        qty,
        exec_word,
        price,
        ..
    } = face;
    let (instrument, item) = (instrument.as_str(), &staged.symbol);
    let (drops, held) = match drops {
        Some(Unsent::Dropped(words)) => (Some(words), None),
        Some(Unsent::Held(words)) => (None, Some(words)),
        None => (None, None),
    };
    let whole = drops.is_none();
    let waits = (staged.waits_for_open(clock) && whole).then_some(open.as_str());
    let trail = match staged.inferred.exec {
        Exec::Trail(trail @ (Trail::Amount(_) | Trail::Percent(_))) => Some(TrailFace {
            amount: match trail {
                Trail::Amount(a) => Some(a.to_f64().unwrap_or(0.0)),
                _ => None,
            },
            percent: match trail {
                Trail::Percent(p) => Some(p.to_f64().unwrap_or(0.0)),
                _ => None,
            },
            line: trail_line(item, staged.inferred.side, staged.spot, trail),
        }),
        _ => None,
    };
    let send = match &drops {
        Some(words) => format!("Cannot send — {words}; clear the pairs"),
        None if !staged.pairs.is_empty() => {
            bracket_send(staged, item, qty, exec_word, price, waits)
        }
        None if staged.replaces.is_some() => format!(
            "Replace — {} {} {instrument} {exec_word}",
            side_case(staged.inferred.side),
            shares(qty)
        ),
        // A pair's units already name its base: `4,050.22276225 DOGE`, not `… DOGE DOGE/USD`.
        None if item.class() == Some(InstrumentClass::Crypto) => {
            format!("Send — {} {exec_word}", sized(qty, item))
        }
        None => format!("Send — {} {instrument} {exec_word}", sized(qty, item)),
    };
    Some(Ticket::Order(Box::new(OrderTicket {
        face: TicketFace {
            staged: true,
            rev: staged.rev,
            header,
            class: item.class(),
            kind: order.kind.clone(),
            order_type: OrderType::of(staged.inferred.exec),
            trail,
            ticks: ticks.clone(),
            track,
            account: routed_account(&route, &order.account),
            disposition: disposition(verdict, &route, &sized(size.qty, item)),
            // The gate or the venue has already refused, or the send would carry
            // less than the draft shows: the face withdraws the act rather than
            // offering a click that does something else.
            can_send: whole && sendable(verdict, &route),
            route,
            actor: actor_face(&staged.actor),
            controls: controls(staged, clock),
            stats: stats(&order.kind, staged, size, qty, order.ref_price, per_point),
            gate: gate_rows(order, staged, waits),
            legs: legs(staged, drops.as_deref(), held.as_deref()),
            notice: notice(staged, &order.account, whole, broken, now),
            send,
            drops,
            discard: "Discard",
        },
        instrument: Some(crate::tree::instrument_spec(item)),
        prices: figures(staged, funds),
        spread: quote.map(|q| q.ask - q.bid),
        price_against: against(
            ticks.as_ref(),
            staged.inferred.side,
            staged.price,
            quote.as_ref(),
        ),
        limit_against: (staged.limit)
            .and_then(|limit| against(ticks.as_ref(), staged.inferred.side, limit, quote.as_ref())),
        quote,
    })))
}

/// The ticket's line on an order as it is sent, `whole` whether its row takes every pair: when the venue
/// first works it, where that is not now, then a spread's exits Taji holds or its instrument's open break.
fn notice(
    staged: &Draft,
    account: &str,
    whole: bool,
    broken: Option<&BreakRow>,
    now: jiff::Timestamp,
) -> Option<String> {
    let (clock, open) = (equity_session(now), taji_trading::next_open_words(now));
    let venue = venue_name(account);
    let queues = whole && staged.queues_for_open(clock);
    let session = if !staged.legs.is_empty() {
        queues.then(|| {
            format!(
                "{venue} takes this order in the regular session only. It queues for the open, {open}."
            )
        })
    } else if whole && staged.waits_for_open(clock) {
        Some(format!(
            "{venue} can't attach take-profit/stop-loss to extended-hours orders. \
             This bracket goes live at the open, {open}."
        ))
    } else {
        queues.then(|| match staged.inferred.exec {
            Exec::Stp | Exec::StpLmt => format!(
                "{venue} holds this stop until the open, {open}; it can't trigger before then."
            ),
            // The person chose the regular session: the venue is not the reason.
            _ if staged.session == Some(EquitySession::Regular) => {
                format!("It queues for the open, {open}.")
            }
            _ => format!(
                "{venue} takes this order in the regular session only. \
                 It queues for the open, {open}."
            ),
        })
    };
    let beside = if staged.legs.is_empty() {
        broken.map(|row| break_notice(row, &staged.symbol.key(), account))
    } else {
        (!staged.exits.is_empty()).then(|| {
            format!(
                "Taji holds this spread's exits itself, at every venue, and only while Taji runs; {venue} rests the entry only."
            )
        })
    };
    match (session, beside) {
        (Some(s), Some(b)) => Some(format!("{s} {b}")),
        (s, b) => s.or(b),
    }
}

/// `price` against `quote`'s side `side` trades at, in whole ticks of
/// `ladder` (the face's) between them: `Ask`, `Ask − 34`, `Bid + 2`; `None`
/// without that quote or a known ladder.
fn against(
    ladder: Option<&Ticks>,
    side: Side,
    price: Decimal,
    quote: Option<&NetQuote>,
) -> Option<String> {
    let (word, at) = match side {
        Side::Buy => ("Ask", quote?.ask),
        Side::Sell => ("Bid", quote?.bid),
    };
    let ticks = ticks_between(ladder?, at, price);
    Some(match ticks.cmp(&Decimal::ZERO) {
        std::cmp::Ordering::Equal => word.to_string(),
        std::cmp::Ordering::Less => format!("{word} − {}", -ticks),
        std::cmp::Ordering::Greater => format!("{word} + {ticks}"),
    })
}

/// Whole ticks from `from` to `to`, signed, each rung's span counted in its
/// own increment, so a price across a band (an equity's $1, an option's $3)
/// counts both grids.
fn ticks_between(ladder: &Ticks, from: Decimal, to: Decimal) -> Decimal {
    let (lo, hi) = (from.min(to), from.max(to));
    let ends = (ladder.0.iter().skip(1).map(|rung| Some(rung.from))).chain([None]);
    let span: Decimal = (ladder.0.iter().zip(ends))
        .map(|(rung, end)| {
            let (start, stop) = (lo.max(rung.from), end.map_or(hi, |end| hi.min(end)));
            if stop > start {
                (stop - start) / rung.increment
            } else {
                Decimal::ZERO
            }
        })
        .sum();
    let whole =
        span.round_dp_with_strategy(0, rust_decimal::RoundingStrategy::MidpointAwayFromZero);
    if to < from { -whole } else { whole }
}

/// Neither the gate nor the venue's route refuses the order.
fn sendable(verdict: Option<&Result<Verdict, String>>, route: &TicketRoute) -> bool {
    !matches!(verdict, Some(Ok(Verdict::Refused(_)))) && !matches!(route, TicketRoute::Refused(_))
}

/// The account's venue as a person names it.
fn venue_name(account: &str) -> &'static str {
    Brokerage::of_handle(account).map_or("This venue", Brokerage::name)
}

/// What an open break on the drafted instrument means for the figures, and that the order is unaffected.
pub(super) fn break_notice(row: &BreakRow, symbol: &str, account: &str) -> String {
    let venue = Brokerage::of_handle(account).map_or("the venue", Brokerage::name);
    let tail = format!(
        "Your order still goes to {venue}; the position and P&L shown here may be off until they agree."
    );
    match row.kind {
        BreakKind::OrderMissing => format!("Taji's book and {venue} disagree on {symbol}. {tail}"),
        _ => format!(
            "Taji shows {} {symbol}, {venue} shows {}. {tail}",
            row.expected, row.actual
        ),
    }
}

/// A refused route claims no route: the line names the row alone.
fn routed_account(route: &TicketRoute, account: &str) -> String {
    match route {
        TicketRoute::Refused(_) => account.to_string(),
        TicketRoute::Routed(_) => format!("routed: {account}"),
    }
}

/// The face's own numbers, each off `taji_trading`'s one rule.
fn figures(staged: &Draft, funds: &Funds) -> Figures {
    let anchor = staged.anchor();
    let item = &staged.symbol;
    let tick = tick_at(item, anchor);
    let by = |at: Decimal, qty: Decimal| exit_by(at, anchor, tick, qty, funds);
    Figures {
        entry: staged.price,
        pairs: (staged.pairs.iter().zip(staged.pair_qtys()))
            .map(|(p, qty)| PairFigures {
                take: p.take,
                stop: p.stop,
                qty,
                reward_risk: reward_risk(anchor, p.take, p.stop),
                take_by: p.take.map(|t| by(t, qty)),
                stop_by: by(p.stop, qty),
            })
            .collect(),
        next_pair_qty: next_pair_qty(staged),
        defaults: tick.map(|tick| {
            let pair = default_pair(anchor, staged.inferred.side, tick);
            let (take, stop) = (pair.take.map(|t| snap(item, t)), snap(item, pair.stop));
            // An exit switched off shows these distances; turning the stop on
            // starts the size in risk at `stop_by`'s dollars.
            DefaultPair {
                take,
                stop,
                take_by: take.map(|t| by(t, staged.qty)),
                stop_by: by(stop, staged.qty),
            }
        }),
        funds_pct: funds
            .per_point
            .zip(funds.buying_power)
            .and_then(|(pp, bp)| funds_pct(staged.qty, anchor, pp, bp)),
    }
}

/// A spread draft's face, in [`payload`]'s keys.
#[allow(
    clippy::too_many_arguments,
    reason = "each is a separate read the face is built from"
)]
fn spread_payload(
    order: &HumanOrder,
    staged: &Draft,
    verdict: Option<&Result<Verdict, String>>,
    route: TicketRoute,
    now: jiff::Timestamp,
    face: Face,
    preview: Option<&Result<Preview, String>>,
    track: Option<TrackFace>,
    ticks: Option<Ticks>,
) -> Ticket {
    let header = spread_header(&face);
    let Face {
        instrument,
        qty,
        exec_word,
        price,
        tif,
        ..
    } = face;
    let combos = combos_of(qty);
    let exits: &[intent::Tranche] = match &order.kind {
        OrderKind::Spread { exits, .. } => exits,
        OrderKind::Order { .. } => &[],
    };
    let word = exec_word.to_lowercase();
    let legs = order
        .kind
        .legs()
        .iter()
        .map(|leg| {
            let sign = match leg.side {
                Side::Buy => "+",
                Side::Sell => "−",
            };
            format!("{sign}{} {}", leg.ratio, leg.instrument.id())
        })
        .collect::<Vec<_>>()
        .join(" · ");
    let mut gate = vec![
        ("symbol", instrument.clone(), ""),
        ("legs", legs.clone(), ""),
        ("quantity", combos.clone(), ""),
        ("net", format!("{exec_word}{}", at_2dp(price)), ""),
    ];
    for t in exits {
        let take = t
            .take
            .map_or(String::new(), |p| format!(" · take {p:.2} {word}"));
        gate.push((
            "exits",
            format!(
                "{} · stop {:.2} {word}{take}",
                combos_of(t.qty),
                t.stop.price
            ),
            "",
        ));
    }
    let mut stats = vec![stat(StatLabel::Quantity, shares(qty), combos.clone())];
    let multiplier = order
        .kind
        .legs()
        .first()
        .and_then(|leg| taji_brokerage::facts::Facts::table(&leg.instrument).multiplier);
    if !exits.is_empty()
        && let Some(m) = multiplier
        && let Some(price) = price
        && let Some(risk) = exits.iter().try_fold(Decimal::ZERO, |sum, t| {
            sum.checked_add(product(&[t.qty, (t.stop.price - price).abs(), m])?)
        })
    {
        let basis = exits
            .iter()
            .map(|t| {
                format!(
                    "{} × {:.2} × {} to stop {:.2}",
                    combos_of(t.qty),
                    (t.stop.price - price).abs(),
                    m.normalize(),
                    t.stop.price
                )
            })
            .collect::<Vec<_>>()
            .join(" + ");
        stats.push(stat(StatLabel::RiskToStop, usd(risk.round_dp(2)), basis));
    }
    let suffix = match exits {
        [] => String::new(),
        [t] => {
            let take = t.take.map_or(String::new(), |p| format!(" · TP {p:.2}"));
            format!(" · SL {:.2}{take}", t.stop.price)
        }
        several => format!(" · {} exits", several.len()),
    };
    gate.extend([
        ("time in force", tif_word(tif), ""),
        ("account", order.account.clone(), ""),
        ("source", format!("{:?}", staged.actor.source()), ""),
    ]);
    Ticket::Spread(Box::new(SpreadTicket {
        face: TicketFace {
            staged: true,
            rev: staged.rev,
            header,
            class: Some(order.kind.class()),
            kind: order.kind.clone(),
            order_type: OrderType::Limit,
            trail: None,
            ticks,
            track,
            account: routed_account(&route, &order.account),
            disposition: disposition(verdict, &route, &combos),
            can_send: sendable(verdict, &route),
            route,
            actor: actor_face(&staged.actor),
            controls: controls(staged, equity_session(now)),
            stats,
            gate,
            send: format!(
                "Send — {combos} {instrument} {word}{}{suffix}",
                at_2dp(price)
            ),
            legs,
            notice: notice(staged, &order.account, true, None, now),
            drops: None,
            discard: "Discard",
        },
        prices: NetPrices {
            entry: price,
            pairs: Vec::new(),
        },
        preview: preview.map(|preview| match preview {
            Ok(preview) => TicketPreview::Previewed(Box::new(preview.clone())),
            Err(error) => TicketPreview::Refused(PreviewRefusal {
                error: error.clone(),
            }),
        }),
    }))
}

/// An order in one line, as the ticket words it: its header, then its
/// quantity and time in force (`RKLB · BUY · LIMIT 12.50 · 100 shares · DAY`).
/// `None` for an order with no entry.
pub(crate) fn words(kind: &OrderKind, item: &Subject) -> Option<String> {
    let face = face(kind)?;
    let (header, qty) = if kind.legs().is_empty() {
        (header(&face, item), sized(face.qty, item))
    } else {
        (spread_header(&face), combos_of(face.qty))
    };
    Some(format!("{header} · {qty} · {}", tif_word(face.tif)))
}

fn header(face: &Face, item: &Subject) -> String {
    format!(
        "{} · {} · {}{}",
        face.instrument,
        side_word(face.side),
        face.exec_word,
        face.price
            .map_or(String::new(), |p| format!(" {}", px(item, p)))
    )
}

fn spread_header(face: &Face) -> String {
    format!(
        "{} · SPREAD · {}{}",
        face.instrument,
        face.exec_word,
        at_2dp(face.price)
    )
}

/// A price after its word, ` 2.15`, to the digits it carries; nothing for an
/// order that rests at none.
fn at_2dp(price: Option<Decimal>) -> String {
    price.map_or(String::new(), |p| {
        format!(" {p:.0$}", p.normalize().scale().max(2) as usize)
    })
}

pub(super) fn combos_of(q: Decimal) -> String {
    format!("{} combo{}", shares(q), plural(q))
}

/// What a noun counted `n` times ends with.
pub(crate) fn plural(n: Decimal) -> &'static str {
    if n == Decimal::ONE { "" } else { "s" }
}

/// `DAY`, `END OF WEEK`; a `Gtd` names its end, `GTD 2026-10-30`.
fn tif_word(tif: Tif) -> String {
    let word = tif.word().replace('_', " ").to_uppercase();
    match tif {
        Tif::Gtd(till) => format!("{word} {till}"),
        _ => word,
    }
}

/// What a bracket's click sends, in one line: `Send bracket — Buy 1 AAPL
/// limit 306.60 · TP 322.86 · SL 290.34` (`Replace —` when it replaces a
/// working order), `· N exits` for several pairs, and `· from <open>`
/// (`Mon 09:30 ET`) when the extended-hours entry waits for the open.
fn bracket_send(
    staged: &Draft,
    item: &Subject,
    qty: Decimal,
    exec_word: &str,
    price: Option<Decimal>,
    waits: Option<&str>,
) -> String {
    let side = side_case(staged.inferred.side);
    let verb = if staged.replaces.is_some() {
        "Replace"
    } else {
        "Send bracket"
    };
    let at = price.map_or(String::new(), |p| format!(" {}", px(item, p)));
    let exits = match staged.pairs.as_slice() {
        [pair] => {
            let take = pair
                .take
                .map_or(String::new(), |t| format!(" · TP {}", px(item, t)));
            format!("{take} · SL {}", px(item, pair.stop))
        }
        pairs => format!(" · {} exits", pairs.len()),
    };
    let from = waits.map_or(String::new(), |open| format!(" · from {open}"));
    let instrument = item.key();
    format!(
        "{verb} — {side} {} {instrument} {}{at}{exits}{from}",
        shares(qty),
        exec_word.to_lowercase(),
    )
}

/// Why a chip the venue does not send is disabled.
const NOT_SENT: &str = "this venue does not send that for this instrument";

/// One control chip. `value` is the word the chip posts back on `change`, which
/// is the same word [`taji_trading::TifChip`] / [`taji_brokerage::EquitySession`]
/// reads (a session chip's is lower-case).
fn chip(label: &str, on: bool) -> Chip {
    Chip {
        label: label.into(),
        value: label.into(),
        on,
        disabled: false,
        reason: None,
    }
}

/// A session chip posts the lower-case word the wire takes.
fn session_chip(label: &str, on: bool) -> Chip {
    Chip {
        value: label.to_lowercase(),
        ..chip(label, on)
    }
}

fn side_case(side: Side) -> &'static str {
    match side {
        Side::Buy => "Buy",
        Side::Sell => "Sell",
    }
}

fn side_word(side: Side) -> &'static str {
    match side {
        Side::Buy => "BUY",
        Side::Sell => "SELL",
    }
}

/// What the header, the send line and the gate table read off an order of any
/// class.
pub(crate) struct Face {
    pub(crate) instrument: String,
    pub(crate) side: Side,
    pub(crate) qty: Decimal,
    pub(crate) exec_word: &'static str,
    /// `None` for an order that rests at no price (market, trailing, on-close…).
    pub(crate) price: Option<Decimal>,
    tif: Tif,
}

pub(crate) fn face(kind: &OrderKind) -> Option<Face> {
    let (side, (word, price)) = match kind {
        OrderKind::Order { side, .. } => (*side, exec_face(kind.entry()?)),
        // A spread's legs carry their sides; its net's word says which way it pays.
        OrderKind::Spread { net, .. } => match net {
            NetPrice::Debit(px) => (Side::Buy, ("DEBIT", Some(*px))),
            NetPrice::Credit(px) => (Side::Sell, ("CREDIT", Some(*px))),
            NetPrice::Even => (Side::Buy, ("EVEN", Some(Decimal::ZERO))),
        },
    };
    Some(Face {
        instrument: super::underlying(kind),
        side,
        qty: kind.qty(),
        exec_word: word,
        price,
        tif: kind.tif(),
    })
}

/// What `qty` counts on `instrument`: a pair's in its base (`DOGE`).
fn unit(qty: Decimal, item: &Subject) -> String {
    match (item, item.class()) {
        (_, Some(InstrumentClass::Equity)) => format!("share{}", plural(qty)),
        (
            _,
            Some(InstrumentClass::Future | InstrumentClass::FutureOption | InstrumentClass::Option),
        ) => format!("contract{}", plural(qty)),
        (Subject::Instrument(Instrument::Crypto { pair }), _) => {
            pair.split('/').next().unwrap_or(pair).to_string()
        }
        _ => String::new(),
    }
}

/// `price` at `instrument`'s precision: its tick's decimals, else two, a
/// pair's as many as it carries.
pub(crate) fn px(item: &Subject, price: Decimal) -> String {
    let snapped = snap(item, price);
    let digits = match of_item(item).and_then(|spec| spec.tick()) {
        Some(tick) => tick.scale(),
        None => snapped.normalize().scale().max(2),
    };
    format!("{snapped:.0$}", digits as usize)
}

/// What one unit of distance costs, after a distance figure: " per share",
/// " pts × $2 per contract", or " pts per contract" with no known point value.
fn per_unit(item: &Subject, per_point: Option<Decimal>) -> String {
    match (unit(Decimal::ONE, item).as_str(), per_point) {
        ("share", _) => " per share".to_string(),
        ("contract", Some(pp)) => format!(" pts × ${} per contract", pp.normalize()),
        ("contract", None) => " pts per contract".to_string(),
        _ => " per unit".to_string(),
    }
}

/// A quantity with its unit, grouped.
pub(crate) fn sized(qty: Decimal, item: &Subject) -> String {
    match unit(qty, item).as_str() {
        "" => shares(qty),
        unit => format!("{} {unit}", shares(qty)),
    }
}

/// The shape and the price it rests at; `None` for a shape that rests at none.
fn exec_face(exec: &intent::Exec) -> (&'static str, Option<Decimal>) {
    match exec {
        intent::Exec::Limit(p) => ("LIMIT", Some(*p)),
        intent::Exec::Stop(p) => ("STOP", Some(*p)),
        intent::Exec::Market => ("MARKET", None),
        intent::Exec::StopLimit { stop, .. } => ("STOP LIMIT", Some(*stop)),
        intent::Exec::TrailingStop(_) => ("TRAILING STOP", None),
        intent::Exec::Moc => ("MOC", None),
        intent::Exec::Moo => ("MOO", None),
        intent::Exec::Loo(p) => ("LOO", Some(*p)),
        intent::Exec::Loc(p) => ("LOC", Some(*p)),
        intent::Exec::TrailingStopLimit { .. } => ("TRAILING STOP LIMIT", None),
        intent::Exec::Mit(p) => ("MIT", Some(*p)),
        intent::Exec::Lit { trigger, .. } => ("LIT", Some(*trigger)),
        intent::Exec::Mtl => ("MTL", None),
        intent::Exec::Auction(p) => ("AUCTION", Some(*p)),
        intent::Exec::Vol { .. } => ("VOL", None),
    }
}

fn actor_face(actor: &Actor) -> Option<Proposal> {
    match actor {
        Actor::Human => None,
        Actor::Agent { rationale, .. } => Some(Proposal {
            chip: "PROPOSAL · agent".into(),
            rationale: rationale.clone(),
            verbatim: VERBATIM.into(),
            origin: Vec::new(),
            instruments: None,
            pane: None,
        }),
        Actor::Pane(pane) => {
            let who = pane.who();
            Some(Proposal {
                chip: format!("STAGED · {who}'s pane"),
                rationale: String::new(),
                verbatim: format!("{who}'s pane staged this; sending is yours."),
                origin: Vec::new(),
                instruments: None,
                pane: Some(pane.clone()),
            })
        }
    }
}

fn controls(staged: &Draft, clock: EquitySession) -> Controls {
    let budgets = config::RISK_BUDGETS
        .iter()
        .map(|b| BudgetChip {
            label: format!("${b}"),
            value: b.to_string(),
            on: staged.risk_budget == Some(Decimal::new(*b, 0)),
        })
        .collect();
    let (session, paired) = (staged.entry_session(), !staged.pairs.is_empty());
    let sessions = &staged.orders.sessions;
    let off_hours = |chip: Chip, sent: bool| Chip {
        disabled: paired || !sent,
        reason: if paired {
            Some(EXTENDED_BRACKET)
        } else {
            (!sent).then_some(NOT_SENT)
        },
        ..chip
    };
    let tif = |label: &str, word: TifWord, on: bool| {
        let sent = staged.orders.tifs.contains(&word);
        Chip {
            disabled: !sent,
            reason: (!sent).then_some(NOT_SENT),
            ..chip(label, on)
        }
    };
    // The take and stop toggles: no pair rides an asked off-hours session.
    let bracket = staged.session.is_some_and(|s| !s.is_regular());
    Controls {
        budgets,
        budget: staged
            .risk_budget
            .map(|b| b.normalize().to_string())
            .unwrap_or_default(),
        // IOC renders disabled rather than vanishing, so the ticket says what it
        // does not do.
        tif: vec![
            tif("DAY", TifWord::Day, staged.tif == Tif::Day),
            tif("GTC", TifWord::Gtc, staged.tif == Tif::Gtc),
            Chip {
                disabled: true,
                ..chip("IOC", false)
            },
        ],
        session: vec![
            session_chip("REGULAR", session == EquitySession::Regular),
            off_hours(
                session_chip("EXTENDED", session == EquitySession::Extended),
                sessions.extended,
            ),
            off_hours(
                session_chip("24H", session == EquitySession::H24),
                sessions.h24,
            ),
        ],
        // What "Fill order outside RTH" asks for: a session holding the hour.
        outside_rth: if clock == EquitySession::H24 {
            EquitySession::H24
        } else {
            EquitySession::Extended
        },
        exits: Toggle {
            disabled: bracket,
            reason: bracket.then_some(EXTENDED_BRACKET),
        },
        track: if staged.legs.is_empty() && staged.inferred.exec != Exec::Lmt {
            Vec::new()
        } else {
            [
                ("Bid", Track::Bid),
                ("Mid", Track::Mid),
                ("Ask", Track::Ask),
            ]
            .into_iter()
            .map(|(label, track)| Chip {
                value: label.to_lowercase(),
                ..chip(label, staged.track == Some(track))
            })
            .collect()
        },
    }
}

/// Every figure with the basis it was derived from, and no figure without one.
fn stats(
    kind: &OrderKind,
    staged: &Draft,
    size: Size,
    qty: Decimal,
    ref_price: Decimal,
    per_point: Option<Decimal>,
) -> Vec<Stat> {
    let item = &staged.symbol;
    let class = item.class();
    let mut rows = vec![stat(
        StatLabel::Quantity,
        shares(qty),
        quantity_basis(staged, size, item, per_point),
    )];

    let anchor = staged.anchor();
    let qtys = staged.pair_qtys();
    // Σ qtyᵢ × |anchor − priceᵢ| over the pairs holding a price there, with the
    // terms it summed as its basis.
    let per = per_unit(item, per_point);
    // A distance is in points until a point value turns it into dollars.
    let figure = |v: Decimal| match per_point {
        Some(pp) => product(&[v, pp]).map(|dollars| usd(dollars.round_dp(2))),
        None => Some(format!("{v:.2} pts")),
    };
    let summed = |price: fn(&taji_trading::ExitPair) -> Option<Decimal>, to: &str| {
        let terms: Vec<(Decimal, Decimal, Decimal)> = staged
            .pairs
            .iter()
            .zip(&qtys)
            .filter_map(|(p, q)| price(p).map(|px| (*q, distance(anchor, px), px)))
            .collect();
        if terms.is_empty() {
            return None;
        }
        let total = terms.iter().try_fold(Decimal::ZERO, |sum, (q, d, _)| {
            sum.checked_add(product(&[*q, *d])?)
        })?;
        let basis = terms
            .iter()
            .map(|(q, d, at)| match per_point {
                // A future's risk reads per contract: points × dollars a point × contracts.
                Some(pp) if class == Some(InstrumentClass::Future) => format!(
                    "{} pt × ${} × {} to {to} {}",
                    d.normalize(),
                    pp.normalize(),
                    sized(*q, item),
                    grouped(&px(item, *at))
                ),
                _ => format!("{} × {:.2}{per} to {to} {at:.2}", shares(*q), d.round_dp(2)),
            })
            .collect::<Vec<_>>()
            .join(" + ");
        Some((total.round_dp(2), basis))
    };
    let risk = summed(|p| Some(p.stop), "stop");
    if let Some((risk, basis)) = &risk
        && let Some(value) = figure(*risk)
    {
        rows.push(stat(StatLabel::RiskToStop, value, basis.clone()));
    }
    let reward = summed(|p| p.take, "take");
    if let Some((reward, basis)) = &reward
        && let Some(value) = figure(*reward)
    {
        rows.push(stat(StatLabel::RewardToTake, value, basis.clone()));
    }
    let (risk, reward) = (risk.map(|r| r.0), reward.map(|r| r.0));

    if let (Some(risk), Some(reward)) = (risk, reward)
        && let Some(r) = reward.checked_div(risk)
    {
        rows.push(stat(
            StatLabel::RMultiple,
            format!("{:.2}R", r.to_f64().unwrap_or(0.0)),
            "reward ÷ risk — re-derives while unsent",
        ));
    }

    if let Some(pp) = per_point
        && let Some(cost) = product(&[qty, staged.anchor(), pp])
    {
        let price = staged.anchor();
        let basis = match (class, staged.notional) {
            (Some(InstrumentClass::Crypto), Some(notional)) if size.derived => format!(
                "{} → {} at {}",
                usd(notional),
                sized(qty, item),
                grouped(&px(item, price))
            ),
            (Some(InstrumentClass::Crypto), _) => {
                format!("{} × {}", sized(qty, item), grouped(&px(item, price)))
            }
            (Some(InstrumentClass::Option), _) => format!(
                "{} × {} × {} shares",
                sized(qty, item),
                grouped(&px(item, price)),
                pp.normalize()
            ),
            _ => format!(
                "{} × {} × ${} per point",
                sized(qty, item),
                grouped(&px(item, price)),
                pp.normalize()
            ),
        };
        rows.push(stat(
            // A future's cost is margin, which Taji does not know; its exposure is.
            if class == Some(InstrumentClass::Future) {
                StatLabel::Notional
            } else {
                StatLabel::Cost
            },
            usd(cost.round_dp(2)),
            basis,
        ));
    }
    if let (Some(tick), Some(pp)) = (tick_at(item, staged.anchor()), per_point) {
        // A sub-penny tick's dollars keep its digits: `$0.0001`, not `$0.00`.
        let value = (tick * pp).normalize();
        let value = format!(
            "${}",
            grouped(&format!("{value:.0$}", value.scale().max(2) as usize))
        );
        let basis = format!("{value} = {} pt × ${}", tick.normalize(), pp.normalize());
        rows.push(stat(StatLabel::Tick, value, basis));
    }
    // A long or short single leg breaks even its premium past the strike.
    if let Instrument::Option { strike, right, .. } = kind.instrument()
        && kind.legs().len() <= 1
        && class == Some(InstrumentClass::Option)
    {
        let premium = staged.anchor();
        let (sign, at) = match right {
            OptionRight::Call => ("+", strike + premium),
            OptionRight::Put => ("−", strike - premium),
        };
        rows.push(stat(
            StatLabel::Breakeven,
            grouped(&px(item, at)),
            format!("{} strike {sign} {}", strike.normalize(), px(item, premium)),
        ));
    }
    // qty × price is dollars only for a share.
    let own = kind.entry().and_then(sized_at);
    if class == Some(InstrumentClass::Equity)
        && let Some(notional) = product(&[qty, own.unwrap_or(ref_price)])
    {
        let at = own.map_or_else(
            || format!("the {:.2} you saw", ref_price.to_f64().unwrap_or(0.0)),
            |own| px(item, own),
        );
        rows.push(stat(
            StatLabel::Notional,
            usd(notional.round_dp(2)),
            format!("{} × {at}", shares(qty)),
        ));
    }
    rows
}

fn quantity_basis(
    staged: &Draft,
    size: Size,
    item: &Subject,
    per_point: Option<Decimal>,
) -> String {
    let instrument = item.key();
    match (size.derived, staged.risk_budget, stop_distance(staged)) {
        (true, None, _) if let Some(notional) = staged.notional => format!(
            "= {} ÷ {}, to the pair's step",
            usd(notional),
            px(item, staged.anchor())
        ),
        (true, Some(budget), Some(dist)) => {
            let per = per_unit(item, per_point);
            let dist = dist.round_dp(2);
            if per.contains('×') {
                format!("= {} ÷ ({dist:.2}{per}) to the stops", usd(budget))
            } else {
                format!("= {} ÷ {dist:.2}{per} to the stops", usd(budget))
            }
        }
        (false, Some(_), Some(_)) if per_point.is_none() => format!(
            "{} — {instrument}'s point value is not known yet, so the risk budget cannot size it",
            sized(size.qty, item)
        ),
        _ => format!(
            "the clip, {} — set a risk budget and a stop to size by risk",
            sized(taji_trading::clip(item), item)
        ),
    }
}

/// The gate's chip; `sized` the size its clear note names.
fn disposition(
    verdict: Option<&Result<Verdict, String>>,
    route: &TicketRoute,
    sized: &str,
) -> Disposition {
    let (chip, tone, note) = match (verdict, route) {
        (Some(Ok(Verdict::Refused(reason))), _) => (
            format!("REFUSED · {reason}"),
            Tone::Bad,
            "structurally invalid — no click path arms this".to_string(),
        ),
        (_, TicketRoute::Refused(refused)) => (
            format!("REFUSED · {}", refused.reason),
            Tone::Bad,
            "the venue refuses this order; nothing is sent".to_string(),
        ),
        // The gate has not answered yet. Saying so beats showing a stale one.
        (None, _) => (
            "ADVISORY · ASKING".to_string(),
            Tone::Mute,
            "the gate is answering".to_string(),
        ),
        (Some(Err(err)), _) => (
            "ADVISORY · UNANSWERED".to_string(),
            Tone::Mute,
            format!("the gate could not answer: {err}"),
        ),
        (Some(Ok(Verdict::Allowed)), _) => (
            "ADVISORY · CLEAR".to_string(),
            Tone::Ok,
            format!("{sized}, nothing refuses it"),
        ),
    };
    Disposition { chip, tone, note }
}

/// The bracket row, and what the click actually sends: the pairs with the
/// entry, or why not, `drops` or `held` ([`Unsent`]).
fn legs(staged: &Draft, drops: Option<&str>, held: Option<&str>) -> String {
    if staged.pairs.is_empty() {
        return "none — naked entry".to_string();
    }
    if let Some(words) = drops {
        return format!("{words}; clear the pairs");
    }
    let rows = staged
        .pairs
        .iter()
        .zip(staged.pair_qtys())
        .map(|(p, qty)| match p.take {
            Some(t) => format!(
                "take {} · stop {} × {}",
                px(&staged.symbol, t),
                px(&staged.symbol, p.stop),
                shares(qty)
            ),
            None => format!("stop {} × {}", px(&staged.symbol, p.stop), shares(qty)),
        })
        .collect::<Vec<_>>()
        .join("; ");
    if let Some(words) = held {
        return format!("{rows} — {words}");
    }
    let brackets = staged.pairs.iter().filter(|p| p.take.is_some()).count();
    let oto = staged.pairs.len() > brackets;
    let sends = match (brackets, oto) {
        (0, _) => "an OTO".to_string(),
        (1, false) => "one venue bracket".to_string(),
        (1, true) => "one venue bracket and an OTO".to_string(),
        (n, false) => format!("{n} venue brackets"),
        (n, true) => format!("{n} venue brackets and an OTO"),
    };
    format!("{rows} — sent with the entry as {sends}")
}

/// The mock's `trade.ticket.gate` table, read off the order the click arms.
fn gate_rows(
    order: &HumanOrder,
    staged: &Draft,
    waits: Option<&str>,
) -> Vec<(&'static str, String, &'static str)> {
    let Some(Face {
        instrument,
        side,
        qty,
        exec_word,
        price,
        tif,
    }) = face(&order.kind)
    else {
        return Vec::new();
    };
    let (instrument, item) = (instrument.as_str(), &staged.symbol);
    let side_word = side_word(side);
    let stops = if staged.pairs.is_empty() {
        "none".to_string()
    } else {
        staged
            .pairs
            .iter()
            .map(|p| px(item, p.stop))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut rows = vec![
        ("symbol", instrument.to_string(), ""),
        ("side", side_word.to_string(), ""),
        ("quantity", sized(qty, item), ""),
        ("type", exec_word.to_string(), ""),
    ];
    if let Some(price) = price {
        rows.push(("price", px(item, price), ""));
    }
    rows.extend([
        ("stops", stops, ""),
        ("time in force", tif_word(tif), ""),
        (
            "session",
            waits.map_or_else(
                || staged.entry_session().wire().to_string(),
                |open| format!("regular — bracket works from {open}"),
            ),
            "trade.ticket.session.face",
        ),
        ("account", order.account.clone(), ""),
    ]);
    if item.class() == Some(InstrumentClass::Equity)
        && let at = (order.kind.entry().and_then(sized_at)).unwrap_or(order.ref_price)
        && let Some(notional) = product(&[qty, at])
    {
        rows.push(("notional", usd(notional.round_dp(2)), ""));
    }
    rows.push(("source", format!("{:?}", staged.actor.source()), ""));
    rows
}

/// `factors` multiplied, `None` past the Decimal range: a figure that does not
/// fit reads nothing rather than panicking the kernel.
fn product(factors: &[Decimal]) -> Option<Decimal> {
    factors
        .iter()
        .try_fold(Decimal::ONE, |product, factor| product.checked_mul(*factor))
}

pub(crate) fn usd(v: Decimal) -> String {
    let s = format!("{:.2}", v.to_f64().unwrap_or(0.0));
    let (int, frac) = s.split_once('.').unwrap_or((s.as_str(), "00"));
    format!("${}.{frac}", group(int))
}

/// A share count, grouped.
pub(crate) fn shares(v: Decimal) -> String {
    grouped(&v.normalize().to_string())
}

/// A decimal's whole part grouped, its fraction as written.
fn grouped(text: &str) -> String {
    match text.split_once('.') {
        Some((int, frac)) => format!("{}.{frac}", group(int)),
        None => group(text),
    }
}

/// Thousands separators — the mock's `grp`. A six-figure notional is unreadable
/// without them.
fn group(int: &str) -> String {
    let (sign, digits) = int.strip_prefix('-').map_or(("", int), |d| ("-", d));
    let mut out = String::from(sign);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::{Value, json};
    use taji_brokerage::capabilities::NativeBracket;
    use taji_trading::{EXTENDED_BRACKET, ExitPair, size_draft};

    const ACCOUNT: &str = "alpaca_paper_0000";

    /// The face as the wire reads it.
    #[allow(clippy::too_many_arguments, reason = "the builder's own arguments")]
    fn payload(
        order: &HumanOrder,
        staged: &Draft,
        size: Size,
        verdict: Option<&Result<Verdict, String>>,
        route: TicketRoute,
        drops: Option<String>,
        funds: &Funds,
        clock: EquitySession,
    ) -> Value {
        crate::wire::to_wire(
            super::payload(
                order,
                staged,
                size,
                verdict,
                route,
                drops.map(Unsent::Dropped),
                funds,
                at(clock),
                None,
                None,
                None,
                None,
                None,
            )
            .expect("a draft has an entry"),
        )
    }

    /// Why [`super::drops`]'s row cannot send the pairs.
    fn drops(
        staged: &Draft,
        cap: &ProtectionCapability,
        account: &str,
        held: bool,
    ) -> Option<String> {
        match super::drops(staged, cap, account, held)? {
            Unsent::Dropped(words) => Some(words),
            Unsent::Held(_) => None,
        }
    }

    /// An instant the US equities clock reads `clock` at: Tuesday 2026-11-17
    /// at noon, 17:00 or 22:00 ET, each before Wednesday's open.
    fn at(clock: EquitySession) -> jiff::Timestamp {
        let at = match clock {
            EquitySession::Regular => "2026-11-17T17:00:00Z",
            EquitySession::Extended => "2026-11-17T22:00:00Z",
            _ => "2026-11-18T03:00:00Z",
        };
        let at = at.parse().expect("an instant");
        assert_eq!(equity_session(at), clock, "{at}");
        at
    }

    /// A route to [`ACCOUNT`], named.
    fn routed() -> TicketRoute {
        TicketRoute::Routed(taji_trading::route::Route {
            account: ACCOUNT.into(),
            alias: ACCOUNT.into(),
            live: false,
            rule: taji_trading::route::Rule::Named,
            why: "account named".into(),
            fee: None,
            rows: Vec::new(),
        })
    }

    fn d(units: i64, scale: u32) -> Decimal {
        Decimal::new(units, scale)
    }

    /// What `TradingModel::per_point` knows with no venue: a share is $1 a
    /// point, a contract nothing until the venue states it.
    fn known(item: &taji_brokerage::Subject) -> Option<Decimal> {
        (item.class() == Some(InstrumentClass::Equity)).then_some(Decimal::ONE)
    }

    /// A draft as `TradingModel::stage` seats one.
    fn seated(draft: Draft) -> (Draft, Size) {
        let per_point = known(&draft.symbol);
        seated_at(draft, per_point)
    }

    fn seated_at(mut draft: Draft, per_point: Option<Decimal>) -> (Draft, Size) {
        let size = size_draft(&draft, per_point).unwrap();
        draft.qty = size.qty;
        (draft, size)
    }

    fn pair(take: Decimal, stop: Decimal) -> ExitPair {
        ExitPair {
            take: Some(take),
            stop,
            on: None,
        }
    }

    /// A draft with a budget and one pair, staged through the one door.
    fn face(actor: Actor) -> (Draft, Size) {
        let mut draft = Draft::human(
            "equity:AMD".parse().unwrap(),
            d(21240, 2),
            d(21310, 2),
            Side::Buy,
        );
        draft.risk_budget = Some(d(450, 0));
        draft.pairs = vec![pair(d(21410, 2), d(21185, 2))];
        draft.actor = actor;
        seated(draft)
    }

    fn built(staged: &Draft, size: Size, verdict: Option<Result<Verdict, String>>) -> Value {
        built_at(staged, size, verdict, known(&staged.symbol))
    }

    fn built_at(
        staged: &Draft,
        size: Size,
        verdict: Option<Result<Verdict, String>>,
        per_point: Option<Decimal>,
    ) -> Value {
        let order = staged.order(ACCOUNT);
        payload(
            &order,
            staged,
            size,
            verdict.as_ref(),
            routed(),
            None,
            &Funds {
                per_point,
                ..Funds::default()
            },
            EquitySession::Regular,
        )
    }

    /// Each pair's prices and share, what a drag needs; the figures beside
    /// them are [`the_ticket_states_its_figures`]'.
    fn drag(v: &Value) -> Value {
        v["prices"]["pairs"]
            .as_array()
            .expect("pairs")
            .iter()
            .map(|p| json!({"take": p["take"], "stop": p["stop"], "qty": p["qty"]}))
            .collect()
    }

    fn stat(v: &Value, label: &str) -> Value {
        v["stats"]
            .as_array()
            .expect("stats")
            .iter()
            .find(|r| r["label"] == label)
            .cloned()
            .unwrap_or(Value::Null)
    }

    /// The face states its prices apart from the header's sentence, as decimal
    /// strings: a drag needs the prices it was printed from.
    #[test]
    fn the_ticket_states_its_prices() {
        let (staged, size) = face(Actor::Human);
        let v = built(&staged, size, None);

        assert_eq!(v["prices"]["entry"], json!("212.40"));
        assert_eq!(
            drag(&v),
            json!([{"take": "214.10", "stop": "211.85", "qty": "818"}])
        );
        assert_eq!(v["order_type"], "limit");
        assert_eq!(v["drops"], Value::Null);
    }

    /// The ticket's figures are the kernel's: each pair's reward over risk and
    /// distances, the next pair's share, the default pair, the funds the size
    /// spends and a trailing stop's line; unknown money is `null`.
    #[test]
    fn the_ticket_states_its_figures() {
        let mut draft = Draft::human(
            "equity:AAPL".parse().unwrap(),
            d(5000, 2),
            d(5010, 2),
            Side::Buy,
        );
        draft.qty = d(10, 0);
        draft.pairs = vec![pair(d(5075, 2), d(4975, 2))];
        let (staged, size) = seated(draft);
        let funds = Funds {
            per_point: Some(Decimal::ONE),
            equity: Some(d(10_000, 0)),
            buying_power: Some(d(20_000, 0)),
        };
        let face = |staged: &Draft, funds: &Funds| {
            let order = staged.order(ACCOUNT);
            payload(
                &order,
                staged,
                size,
                None,
                routed(),
                None,
                funds,
                EquitySession::Regular,
            )
        };
        let v = face(&staged, &funds);
        let prices = &v["prices"];
        assert_eq!(prices["pairs"][0]["reward_risk"], "3.00", "{prices}");
        assert_eq!(
            prices["pairs"][0]["take_by"],
            json!({"ticks": "75", "pct": "1.50", "usd": "7.50", "balance_pct": "0.08"})
        );
        assert_eq!(
            prices["pairs"][0]["stop_by"],
            json!({"ticks": "25", "pct": "0.50", "usd": "2.50", "balance_pct": "0.03"})
        );
        assert_eq!(prices["next_pair_qty"], "5");
        assert_eq!(
            prices["defaults"],
            json!({"take": "50.75", "stop": "49.75",
                "take_by": {"ticks": "75", "pct": "1.50", "usd": "7.50", "balance_pct": "0.08"},
                "stop_by": {"ticks": "25", "pct": "0.50", "usd": "2.50", "balance_pct": "0.03"}})
        );
        assert_eq!(prices["funds_pct"], "2.50");
        assert_eq!(v["trail"], Value::Null);
        assert_eq!(prices.get("trail"), None, "one trail key: the face's");

        let unknown = face(&staged, &Funds::default());
        assert_eq!(unknown["prices"]["funds_pct"], Value::Null);
        assert_eq!(unknown["prices"]["pairs"][0]["stop_by"]["usd"], Value::Null);
        assert_eq!(unknown["prices"]["defaults"]["stop_by"]["usd"], Value::Null);

        let mut trailing = Draft::human(
            "equity:AAPL".parse().unwrap(),
            d(5000, 2),
            d(5010, 2),
            Side::Sell,
        );
        trailing.inferred.exec = Exec::Trail(Trail::Amount(d(50, 2)));
        trailing.qty = d(10, 0);
        let v = face(&trailing, &funds);
        assert_eq!(v["trail"], json!({"amount": 0.5, "line": "49.60"}));
        assert_eq!(
            (
                &v["prices"]["defaults"]["take"],
                &v["prices"]["defaults"]["stop"]
            ),
            (&json!("49.35"), &json!("50.35"))
        );
        assert_eq!(v["prices"]["next_pair_qty"], "10");
    }

    /// A market order rests at no price, so nothing on its face reads one: no
    /// `0.00` after its word, no `price` row; a limit's header keeps its price.
    #[test]
    fn a_market_order_shows_no_price() {
        let mut draft = Draft::human(
            "equity:AAPL".parse().unwrap(),
            d(5000, 2),
            d(5010, 2),
            Side::Buy,
        );
        draft.qty = d(10, 0);
        let (mut draft, size) = seated(draft);
        let limit = built(&draft, size, None);
        assert_eq!(limit["header"], "AAPL · BUY · LIMIT 50.00");

        draft.inferred.exec = Exec::Mkt;
        let v = built(&draft, size, None);
        assert_eq!(v["header"], "AAPL · BUY · MARKET");
        let rows = v["gate"].as_array().expect("gate");
        assert!(rows.iter().all(|r| r[0] != "price"), "{rows:?}");
        assert!(!v.to_string().contains(" 0.00"), "{v}");

        let order = draft.order(ACCOUNT);
        assert_eq!(
            words(&order.kind, &draft.symbol).as_deref(),
            Some("AAPL · BUY · MARKET · 10 shares · DAY")
        );
    }

    /// One of a thing is one share, one contract, and a coin's name is never bent.
    #[test]
    fn a_count_of_one_is_singular() {
        let said = |qty: i64, item: &str| sized(d(qty, 0), &item.parse().unwrap());
        for (qty, item, words) in [
            (1, "equity:AAPL", "1 share"),
            (10, "equity:AAPL", "10 shares"),
            (1, "option:AAPL261218C00150000", "1 contract"),
            (5, "option:AAPL261218C00150000", "5 contracts"),
            (1, "crypto:DOGE/USD", "1 DOGE"),
        ] {
            assert_eq!(said(qty, item), words);
        }
    }

    /// A pair's size reads as the draft sends it: 1.239 BTC is not 1.23.
    #[test]
    fn a_pairs_size_reads_as_it_is_sent() {
        let mut draft = Draft::human(
            "crypto:BTC/USD".parse().unwrap(),
            d(50_000, 0),
            d(50_010, 0),
            Side::Buy,
        );
        draft.qty = d(1239, 3);
        let (draft, size) = seated_at(draft, Some(Decimal::ONE));
        let order = draft.order(ACCOUNT);
        assert_eq!(
            words(&order.kind, &draft.symbol).as_deref(),
            Some("BTC/USD · BUY · LIMIT 50000.00 · 1.239 BTC · GTC")
        );
        let v = built_at(&draft, size, None, Some(Decimal::ONE));
        assert_eq!(v["send"], "Send — 1.239 BTC LIMIT");
        assert_eq!(stat(&v, "Quantity")["value"], "1.239");
    }

    /// A sub-dollar equity's prices read on its 0.0001 tick in the gate and
    /// legs rows, not rounded to the cent.
    #[test]
    fn a_sub_dollar_equitys_rows_read_its_tick() {
        let mut draft = Draft::human(
            "equity:SNDL".parse().unwrap(),
            d(4567, 4),
            d(4570, 4),
            Side::Buy,
        );
        draft.qty = d(1000, 0);
        draft.pairs = vec![pair(d(5123, 4), d(4012, 4))];
        let (staged, size) = seated(draft);
        let v = built(&staged, size, None);
        let rows = v["gate"].as_array().expect("gate");
        let row = |label: &str| {
            rows.iter()
                .find(|r| r[0] == label)
                .map(|r| r[1].clone())
                .unwrap_or(Value::Null)
        };
        assert_eq!(row("price"), "0.4567", "{rows:?}");
        assert_eq!(row("stops"), "0.4012", "{rows:?}");
        assert_eq!(
            v["legs"],
            "take 0.5123 · stop 0.4012 × 1,000 — sent with the entry as one venue bracket"
        );
    }

    /// A limit away from the last price is worth its own price, in the figures
    /// and the gate's rows alike; a market order the last price seen.
    #[test]
    fn a_limits_notional_is_at_its_own_price() {
        let (limit, spot) = (d(10_000, 2), d(14_318, 2));
        let mut draft = Draft::human("equity:SPY".parse().unwrap(), limit, spot, Side::Buy);
        draft.qty = d(10, 0);
        let (staged, size) = seated(draft);
        let notional = |staged: &Draft| {
            let v = built(staged, size, None);
            let gate = (v["gate"].as_array().expect("gate").iter())
                .find(|row| row[0] == "notional")
                .map(|row| row[1].clone());
            (stat(&v, "Notional"), gate)
        };
        assert_eq!(
            notional(&staged),
            (
                json!({"label": "Notional", "value": "$1,000.00", "basis": "10 × 100.00"}),
                Some(json!("$1,000.00"))
            )
        );
        let mut market = staged;
        market.inferred.exec = Exec::Mkt;
        assert_eq!(
            notional(&market),
            (
                json!({"label": "Notional", "value": "$1,431.80", "basis": "10 × the 143.18 you saw"}),
                Some(json!("$1,431.80"))
            )
        );
    }

    /// A card words a time in force as the user reads it, never its debug form.
    #[test]
    fn a_time_in_force_reads_as_words() {
        let gtd = Tif::Gtd("2026-10-30".parse().expect("a date"));
        assert_eq!(tif_word(gtd), "GTD 2026-10-30");
        assert_eq!(tif_word(Tif::EndOfWeek), "END OF WEEK");
        assert_eq!(tif_word(Tif::Day), "DAY");
    }

    /// A crypto pair has no tick the kernel knows, so no figure counts one: no
    /// default pair, no ticks to an exit; the money figures stand.
    #[test]
    fn a_crypto_ticket_counts_no_ticks() {
        let mut draft = Draft::human(
            "crypto:BTC/USD".parse().unwrap(),
            d(6_000_000, 2),
            d(6_001_000, 2),
            Side::Buy,
        );
        draft.qty = d(1, 2);
        draft.pairs = vec![pair(d(6_010_000, 2), d(5_990_000, 2))];
        let (staged, size) = seated(draft);
        let funds = Funds {
            per_point: Some(Decimal::ONE),
            equity: Some(d(10_000, 0)),
            buying_power: Some(d(20_000, 0)),
        };
        let order = staged.order(ACCOUNT);
        let v = payload(
            &order,
            &staged,
            size,
            None,
            routed(),
            None,
            &funds,
            EquitySession::Regular,
        );
        let prices = &v["prices"];
        assert_eq!(prices["defaults"], Value::Null, "{prices}");
        assert_eq!(
            prices["pairs"][0]["stop_by"],
            json!({"ticks": null, "pct": "0.17", "usd": "1.00", "balance_pct": "0.01"})
        );
        assert_eq!(prices["pairs"][0]["reward_risk"], "1.00");
    }

    /// After the close a market, a stop and a spread wait for the next open as
    /// a limit does, and the ticket says so, naming the day: Monday from a
    /// Friday night.
    #[test]
    fn a_market_a_stop_and_a_spread_staged_after_the_close_say_they_queue() {
        let _vendors = crate::wire::fixture::composed();
        let notice = |draft: &Draft, now: &str| {
            let order = draft.order(ACCOUNT);
            let v = crate::wire::to_wire(
                super::payload(
                    &order,
                    draft,
                    size_draft(draft, None).unwrap(),
                    None,
                    routed(),
                    None,
                    &Funds::default(),
                    now.parse().expect("an instant"),
                    None,
                    None,
                    None,
                    None,
                    None,
                )
                .expect("a draft has an entry"),
            );
            v["notice"].clone()
        };
        let mut market = Draft::human(
            "equity:NIO".parse().unwrap(),
            d(502, 2),
            d(502, 2),
            Side::Sell,
        );
        market.qty = Decimal::ONE;
        market.inferred.exec = Exec::Mkt;
        let tuesday_evening = "2026-11-17T22:00:00Z";
        let friday_night = "2026-11-21T02:00:00Z";
        assert_eq!(
            notice(&market, tuesday_evening),
            "Alpaca takes this order in the regular session only. It queues for the open, Wed 09:30 ET."
        );
        assert_eq!(
            notice(&market, friday_night),
            "Alpaca takes this order in the regular session only. It queues for the open, Mon 09:30 ET."
        );
        assert_eq!(notice(&market, "2026-11-17T17:00:00Z"), Value::Null);
        let mut chosen = market.clone();
        chosen.inferred.exec = Exec::Lmt;
        chosen.session = Some(EquitySession::Regular);
        assert_eq!(
            notice(&chosen, friday_night),
            "It queues for the open, Mon 09:30 ET.",
            "the person chose the regular session, not the venue"
        );
        let mut stop = market.clone();
        stop.inferred.exec = Exec::Stp;
        assert_eq!(
            notice(&stop, friday_night),
            "Alpaca holds this stop until the open, Mon 09:30 ET; it can't trigger before then."
        );
        let leg = |contract: &str, side: Side| intent::Leg {
            instrument: Instrument::of_symbol(contract).expect("an option"),
            side,
            ratio: 1,
            effect: None,
        };
        let mut spread = Draft::human(
            "equity:SPY".parse().unwrap(),
            Decimal::ZERO,
            d(500, 0),
            Side::Buy,
        );
        spread.legs = vec![
            leg("SPY261016P00500000", Side::Sell),
            leg("SPY261016P00495000", Side::Buy),
        ];
        spread.net = Some(NetPrice::Credit(d(50, 2)));
        spread.qty = Decimal::ONE;
        assert_eq!(
            notice(&spread, friday_night),
            "Alpaca takes this order in the regular session only. It queues for the open, Mon 09:30 ET."
        );
        assert_eq!(notice(&spread, "2026-11-17T17:00:00Z"), Value::Null);
    }

    /// A spread draft's face is its combo: the net in the header, the legs in
    /// place of pairs, the send naming the net.
    #[test]
    fn a_spread_draft_faces_its_net_and_legs() {
        let leg = |contract: &str, side: Side| intent::Leg {
            instrument: Instrument::of_symbol(contract).expect("an option"),
            side,
            ratio: 1,
            effect: None,
        };
        let mut draft = Draft::human(
            "equity:AAPL".parse().unwrap(),
            Decimal::ZERO,
            d(19200, 2),
            Side::Buy,
        );
        draft.legs = vec![
            leg("AAPL261016C00190000", Side::Buy),
            leg("AAPL261016C00195000", Side::Sell),
        ];
        draft.net = Some(NetPrice::Debit(d(215, 2)));
        draft.qty = Decimal::ONE;
        let v = built(&draft, size_draft(&draft, None).unwrap(), None);
        assert_eq!(v["header"], "AAPL · SPREAD · DEBIT 2.15");
        assert_eq!(v["class"], "Option");
        assert_eq!(v["legs"], "+1 AAPL261016C00190000 · −1 AAPL261016C00195000");
        assert_eq!(v["send"], "Send — 1 combo AAPL debit 2.15");
        assert_eq!(v["prices"]["entry"], json!("2.15"));
    }

    /// A spread draft's exits face as a gate row per tranche in the net's
    /// word, the risk to their stops in dollars, and the send's SL and TP;
    /// no pairs, so no bracket is drawn.
    #[test]
    fn a_spread_drafts_exits_face_in_the_nets_word() {
        let leg = |contract: &str, side: Side| intent::Leg {
            instrument: Instrument::of_symbol(contract).expect("an option"),
            side,
            ratio: 1,
            effect: None,
        };
        let mut draft = Draft::human(
            "equity:SPY".parse().unwrap(),
            Decimal::ZERO,
            d(500, 0),
            Side::Buy,
        );
        draft.legs = vec![
            leg("SPY261016P00500000", Side::Sell),
            leg("SPY261016P00495000", Side::Buy),
        ];
        draft.net = Some(NetPrice::Credit(d(50, 2)));
        draft.qty = Decimal::ONE;
        draft.exits = vec![pair(d(20, 2), d(100, 2))];
        let v = built(&draft, size_draft(&draft, None).unwrap(), None);
        let rows = v["gate"].as_array().expect("gate");
        assert!(
            rows.contains(&json!([
                "exits",
                "1 combo · stop 1.00 credit · take 0.20 credit",
                ""
            ])),
            "{rows:?}"
        );
        assert_eq!(
            stat(&v, "Risk to stop"),
            json!({"label": "Risk to stop", "value": "$50.00", "basis": "1 combo × 0.50 × 100 to stop 1.00"})
        );
        assert_eq!(
            v["send"],
            "Send — 1 combo SPY credit 0.50 · SL 1.00 · TP 0.20"
        );
        assert_eq!(v["prices"]["pairs"], json!([]));

        draft.qty = d(3, 0);
        draft.exits = vec![
            pair(d(20, 2), d(100, 2)),
            ExitPair {
                take: None,
                stop: d(80, 2),
                on: None,
            },
        ];
        let v = built(&draft, size_draft(&draft, None).unwrap(), None);
        assert!(v["gate"].as_array().unwrap().contains(&json!([
            "exits",
            "1 combo · stop 0.80 credit",
            ""
        ])));
        // 2 × 0.50 × 100 + 1 × 0.30 × 100
        assert_eq!(stat(&v, "Risk to stop")["value"], "$130.00");
        assert_eq!(v["send"], "Send — 3 combos SPY credit 0.50 · 2 exits");
    }

    /// A spread's exits are Taji's at every venue, so the ticket says so before
    /// the send; a spread without exits has nothing to say.
    #[test]
    fn a_spread_with_exits_says_taji_holds_them() {
        let _vendors = crate::wire::fixture::composed();
        let leg = |contract: &str, side: Side| intent::Leg {
            instrument: Instrument::of_symbol(contract).expect("an option"),
            side,
            ratio: 1,
            effect: None,
        };
        let mut draft = Draft::human(
            "equity:SPY".parse().unwrap(),
            Decimal::ZERO,
            d(500, 0),
            Side::Buy,
        );
        draft.legs = vec![
            leg("SPY261016P00500000", Side::Sell),
            leg("SPY261016P00495000", Side::Buy),
        ];
        draft.net = Some(NetPrice::Credit(d(50, 2)));
        draft.qty = Decimal::ONE;
        let notice =
            |draft: &Draft| built(draft, size_draft(draft, None).unwrap(), None)["notice"].clone();
        let bare = notice(&draft);
        draft.exits = vec![pair(d(20, 2), d(100, 2))];
        let held = notice(&draft);
        let words = held.as_str().expect("a notice");
        assert!(
            words.contains(
                "Taji holds this spread's exits itself, at every venue, and only while Taji runs; Alpaca rests the entry only."
            ),
            "{words}"
        );
        assert_ne!(bare, held);
        assert!(
            !bare.as_str().unwrap_or("").contains("Taji holds"),
            "{bare}"
        );
    }

    /// Two pairs split the size evenly, the odd share on pair 1, and the risk
    /// is each pair's own shares to its own stop.
    #[test]
    fn two_pairs_split_the_size_and_sum_their_risk() {
        let mut draft = Draft::human(
            "equity:AMD".parse().unwrap(),
            d(5400, 2),
            d(5500, 2),
            Side::Buy,
        );
        draft.qty = d(101, 0);
        draft.pairs = vec![pair(d(5600, 2), d(5300, 2)), pair(d(5700, 2), d(5200, 2))];
        let (staged, size) = seated(draft);
        let v = built(&staged, size, Some(Ok(Verdict::Allowed)));
        assert_eq!(
            drag(&v),
            json!([
                {"take": "56.00", "stop": "53.00", "qty": "51"},
                {"take": "57.00", "stop": "52.00", "qty": "50"},
            ])
        );
        // 51 × 1.00 + 50 × 2.00
        assert_eq!(stat(&v, "Risk to stop")["value"], "$151.00");
        assert_eq!(
            v["legs"],
            "take 56.00 · stop 53.00 × 51; take 57.00 · stop 52.00 × 50 — sent with the \
             entry as 2 venue brackets"
        );
    }

    /// Why pairs cannot ride a row, first reason first; the legs row says what
    /// the click does then.
    #[test]
    fn the_ticket_names_why_pairs_are_dropped() {
        let (staged, _) = face(Actor::Human);
        let cap = ProtectionCapability {
            native_bracket: NativeBracket::BracketNative,
            bracket_depth: Some(1),
            ..ProtectionCapability::default()
        };
        let at = |f: &dyn Fn(&mut Draft)| {
            let mut draft = staged.clone();
            draft.session = Some(EquitySession::Regular);
            f(&mut draft);
            drops(&draft, &cap, ACCOUNT, false)
        };
        assert_eq!(at(&|_| {}), None);
        assert_eq!(at(&|d| d.inferred.exec = Exec::StpLmt), None);
        assert_eq!(at(&|d| d.inferred.exec = Exec::Stp), None);
        assert_eq!(
            at(&|d| d.tif = Tif::Ioc).as_deref(),
            Some("a bracket is day or gtc")
        );
        for session in [EquitySession::Extended, EquitySession::H24] {
            assert_eq!(
                at(&|d| d.session = Some(session)).as_deref(),
                Some(EXTENDED_BRACKET),
                "{session:?}"
            );
        }
        let mut none = cap;
        none.native_bracket = NativeBracket::None;
        assert_eq!(
            drops(&staged, &none, ACCOUNT, false),
            Some(format!("{ACCOUNT} does not send bracket"))
        );

        let order = staged.order(ACCOUNT);
        let words = Some("a bracket is day or gtc".to_string());
        let v = payload(
            &order,
            &staged,
            size_draft(&staged, Some(Decimal::ONE)).unwrap(),
            None,
            routed(),
            words,
            &Funds {
                per_point: Some(Decimal::ONE),
                ..Funds::default()
            },
            EquitySession::Regular,
        );
        assert_eq!(v["drops"], "a bracket is day or gtc");
        assert_eq!(v["legs"], "a bracket is day or gtc; clear the pairs");
    }

    /// A future has no extended-hours session, so Globex staging a bracket
    /// shows no waiting notice, no "from 09:30 ET", and is not dropped.
    #[test]
    fn a_future_bracket_staged_off_hours_sends_now() {
        let mut draft = Draft::human(
            "future:NQZ26".parse().unwrap(),
            d(2_770_000, 2),
            d(2_771_000, 2),
            Side::Buy,
        );
        draft.qty = d(1, 0);
        draft.pairs = vec![pair(d(2_780_000, 2), d(2_760_000, 2))];
        let (staged, size) = seated_at(draft, Some(d(20, 0)));
        let cap = ProtectionCapability {
            native_bracket: NativeBracket::BracketNative,
            bracket_depth: Some(1),
            ..ProtectionCapability::default()
        };
        let dropped = drops(&staged, &cap, ACCOUNT, false);
        assert_eq!(dropped, None, "nothing is dropped");
        let order = staged.order(ACCOUNT);
        for clock in [EquitySession::Extended, EquitySession::H24] {
            let v = payload(
                &order,
                &staged,
                size,
                None,
                routed(),
                dropped.clone(),
                &Funds {
                    per_point: Some(d(20, 0)),
                    ..Funds::default()
                },
                clock,
            );
            assert_eq!(v["notice"], Value::Null, "{clock:?}");
            assert_eq!(v["can_send"], true, "{clock:?}");
            let send = v["send"].as_str().expect("send");
            assert!(!send.contains("09:30"), "{clock:?}: {send}");
            assert!(
                v["gate"]
                    .as_array()
                    .expect("gate rows")
                    .iter()
                    .all(|r| !r[1].as_str().unwrap_or_default().contains("09:30")),
                "{clock:?}: {}",
                v["gate"]
            );
        }
    }

    /// A bracket staged in the clock's extended hours is sent in the regular
    /// session, and the ticket says so: the notice, the session row, the send
    /// words.
    #[test]
    fn a_clock_extended_bracket_goes_regular_with_a_notice() {
        let _vendors = crate::wire::fixture::composed();
        let (mut staged, size) = face(Actor::Human);
        staged.session = None;
        let cap = ProtectionCapability {
            native_bracket: NativeBracket::BracketNative,
            bracket_depth: Some(1),
            ..ProtectionCapability::default()
        };
        let dropped = drops(&staged, &cap, ACCOUNT, false);
        assert_eq!(dropped, None, "nothing is dropped");
        let order = staged.order(ACCOUNT);
        let v = payload(
            &order,
            &staged,
            size,
            None,
            routed(),
            dropped,
            &Funds {
                per_point: Some(Decimal::ONE),
                ..Funds::default()
            },
            EquitySession::Extended,
        );

        assert_eq!(
            v["notice"],
            "Alpaca can't attach take-profit/stop-loss to extended-hours orders. This bracket goes live at the open, Wed 09:30 ET."
        );
        assert_eq!(v["can_send"], true);
        assert_eq!(
            v["send"],
            "Send bracket — Buy 818 AMD limit 212.40 · TP 214.10 · SL 211.85 · from Wed 09:30 ET"
        );
        let session = v["gate"]
            .as_array()
            .expect("gate rows")
            .iter()
            .find(|r| r[0] == "session")
            .cloned()
            .expect("the session row");
        assert_eq!(session[1], "regular — bracket works from Wed 09:30 ET");
        assert_eq!(order.kind.session(), EquitySession::Regular);
        let chips = v["controls"]["session"].as_array().expect("session chips");
        assert!(
            chips
                .iter()
                .any(|c| c["label"] == "REGULAR" && c["on"] == true),
            "the chips show what is sent: {chips:?}"
        );

        let mut regular = staged.clone();
        regular.session = Some(EquitySession::Regular);
        let order = regular.order(ACCOUNT);
        let v = payload(
            &order,
            &regular,
            size,
            None,
            routed(),
            None,
            &Funds {
                per_point: Some(Decimal::ONE),
                ..Funds::default()
            },
            EquitySession::Regular,
        );
        assert_eq!(
            v["notice"],
            Value::Null,
            "in the regular session, no notice"
        );
        assert_eq!(
            v["send"],
            "Send bracket — Buy 818 AMD limit 212.40 · TP 214.10 · SL 211.85"
        );
    }

    fn break_row(kind: BreakKind) -> BreakRow {
        BreakRow {
            break_id: taji_types::ids::mint("break"),
            instrument: "AMD".into(),
            kind,
            expected: "10".into(),
            actual: "4".into(),
            opened_at: taji_types::clock::now(),
            confirmed: true,
            sightings: 2,
        }
    }

    /// An open break on the drafted instrument is a notice, after a session one; the order still sends.
    #[test]
    fn a_break_on_the_instrument_warns_and_still_sends() {
        let _vendors = crate::wire::fixture::composed();
        let (mut staged, size) = face(Actor::Human);
        staged.session = None;
        let order = staged.order(ACCOUNT);
        let notice = |session, broken: Option<&BreakRow>| {
            let v = crate::wire::to_wire(
                super::payload(
                    &order,
                    &staged,
                    size,
                    None,
                    routed(),
                    None,
                    &Funds {
                        per_point: Some(Decimal::ONE),
                        ..Funds::default()
                    },
                    at(session),
                    None,
                    broken,
                    None,
                    None,
                    None,
                )
                .expect("a draft has an entry"),
            );
            assert_eq!(v["can_send"], true);
            v["notice"].clone()
        };
        let held = "Taji shows 10 AMD, Alpaca shows 4. Your order still goes to Alpaca; \
                    the position and P&L shown here may be off until they agree.";
        let row = break_row(BreakKind::QuantityShort);
        assert_eq!(notice(EquitySession::Regular, Some(&row)), held);
        assert_eq!(notice(EquitySession::Regular, None), Value::Null);
        assert_eq!(
            notice(EquitySession::Extended, Some(&row)),
            format!(
                "Alpaca can't attach take-profit/stop-loss to extended-hours orders. \
                 This bracket goes live at the open, Wed 09:30 ET. {held}"
            )
        );
        assert_eq!(
            notice(
                EquitySession::Regular,
                Some(&break_row(BreakKind::OrderMissing))
            ),
            "Taji's book and Alpaca disagree on AMD. Your order still goes to Alpaca; \
             the position and P&L shown here may be off until they agree."
        );
    }

    /// A bracket staged in the regular session sends now, so nothing says it
    /// waits for the open.
    #[test]
    fn a_clock_regular_bracket_says_nothing_of_the_open() {
        let (mut staged, size) = face(Actor::Human);
        staged.session = None;
        let order = staged.order(ACCOUNT);
        let v = payload(
            &order,
            &staged,
            size,
            None,
            routed(),
            None,
            &Funds {
                per_point: Some(Decimal::ONE),
                ..Funds::default()
            },
            EquitySession::Regular,
        );

        assert_eq!(v["notice"], Value::Null);
        assert_eq!(
            v["send"],
            "Send bracket — Buy 818 AMD limit 212.40 · TP 214.10 · SL 211.85"
        );
        let session = v["gate"]
            .as_array()
            .expect("gate rows")
            .iter()
            .find(|r| r[0] == "session")
            .cloned()
            .expect("the session row");
        assert_eq!(session[1], "regular");
        assert_eq!(order.kind.session(), EquitySession::Regular);
    }

    /// Pairs disable the off-hours session chips, and an asked off-hours
    /// session the exits, each in the words the edit is refused in.
    #[test]
    fn pairs_and_an_off_hours_session_disable_each_other() {
        let (staged, _) = face(Actor::Human);
        let chips =
            crate::wire::to_wire(controls(&staged, EquitySession::Regular))["session"].clone();
        assert_eq!(chips[0]["disabled"], false, "{chips}");
        for off in [&chips[1], &chips[2]] {
            assert_eq!(off["disabled"], true, "{off}");
            assert_eq!(off["reason"], EXTENDED_BRACKET, "{off}");
        }
        assert_eq!(
            crate::wire::to_wire(controls(&staged, EquitySession::Regular))["exits"],
            json!({"disabled": false})
        );

        let mut bare = staged.clone();
        bare.pairs.clear();
        assert!(
            crate::wire::to_wire(controls(&bare, EquitySession::Regular))["session"]
                .as_array()
                .expect("session chips")
                .iter()
                .all(|c| c["disabled"] == false),
            "no pairs, every session"
        );
        for asked in [EquitySession::Extended, EquitySession::H24] {
            bare.session = Some(asked);
            assert_eq!(
                crate::wire::to_wire(controls(&bare, EquitySession::Regular))["exits"],
                json!({"disabled": true, "reason": EXTENDED_BRACKET}),
                "{asked:?}"
            );
        }
    }

    /// "Fill order outside RTH" asks for a session holding the hour it is
    /// placed in: `24h` at night, else `extended`.
    #[test]
    fn outside_rth_asks_for_the_session_holding_the_hour() {
        let (staged, _) = face(Actor::Human);
        for (clock, asked) in [
            (EquitySession::Regular, "extended"),
            (EquitySession::Extended, "extended"),
            (EquitySession::H24, "24h"),
        ] {
            assert_eq!(
                crate::wire::to_wire(controls(&staged, clock))["outside_rth"],
                asked,
                "{clock:?}"
            );
        }
    }

    /// A replacing draft's send says it replaces, and states the whole order.
    #[test]
    fn a_replacing_draft_sends_as_a_replace() {
        let (mut staged, size) = face(Actor::Human);
        staged.session = Some(EquitySession::Regular);
        staged.replaces = Some(uuid::Uuid::nil());
        let send = |staged: &Draft| {
            let order = staged.order(ACCOUNT);
            payload(
                &order,
                staged,
                size,
                None,
                routed(),
                None,
                &Funds {
                    per_point: Some(Decimal::ONE),
                    ..Funds::default()
                },
                EquitySession::Regular,
            )["send"]
                .clone()
        };
        assert_eq!(
            send(&staged),
            "Replace — Buy 818 AMD limit 212.40 · TP 214.10 · SL 211.85"
        );
        staged.pairs.clear();
        assert_eq!(send(&staged), "Replace — Buy 818 AMD LIMIT");
    }

    /// A ticket that would send less than the draft shows cannot send, and its
    /// send words say why.
    #[test]
    fn a_ticket_that_drops_legs_cannot_send() {
        let (staged, size) = face(Actor::Human);
        let order = staged.order(ACCOUNT);
        let v = payload(
            &order,
            &staged,
            size,
            Some(&Ok(Verdict::Allowed)),
            routed(),
            Some("a bracket is day or gtc".to_string()),
            &Funds {
                per_point: Some(Decimal::ONE),
                ..Funds::default()
            },
            EquitySession::Regular,
        );
        assert_eq!(v["can_send"], false);
        assert_eq!(
            v["send"],
            "Cannot send — a bracket is day or gtc; clear the pairs"
        );

        let mut naked = staged.clone();
        naked.pairs.clear();
        naked.inferred.exec = Exec::StpLmt;
        let cap = ProtectionCapability {
            native_bracket: NativeBracket::BracketNative,
            ..ProtectionCapability::default()
        };
        assert_eq!(
            drops(&naked, &cap, ACCOUNT, false),
            None,
            "no pairs, nothing dropped"
        );
    }

    /// The sim seats a pair only once the entry is done, so Taji holds it until
    /// then: the legs row says it in the words the place is refused with, and
    /// Send stays.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_legs_row_says_which_exits_taji_holds() {
        let (_dir, model) = crate::tree::tests::sim_model().await;
        let account = crate::tree::tests::ACCOUNT;
        let spot = d(1260, 2);
        model.mark("RKLB", spot, taji_types::clock::now());
        let mut draft = Draft::human("equity:RKLB".parse().unwrap(), d(1250, 2), spot, Side::Buy);
        draft.session = Some(EquitySession::Regular);
        draft.pairs = vec![pair(d(1350, 2), d(1200, 2))];
        model.stage(draft).expect("the draft stages");
        let staged = model.draft().expect("a draft");
        let Err(taji_trading::TradingError::HeldExits { detail, .. }) =
            model.placing_check(&staged, false)
        else {
            panic!("the sim leaves the pair to Taji until the entry is done");
        };
        let order = staged.order(account);
        let face = super::payload(
            &order,
            &staged,
            size_draft(&staged, Some(Decimal::ONE)).expect("a size"),
            None,
            routed(),
            super::drops(&staged, &model.protection("RKLB"), account, false),
            &Funds::default(),
            at(EquitySession::Regular),
            None,
            None,
            None,
            None,
            None,
        );
        let v = crate::wire::to_wire(face.expect("a draft has an entry"));
        let legs = v["legs"].as_str().expect("legs");
        assert!(legs.starts_with("take 13.50 · stop 12.00 × "), "{legs}");
        assert!(legs.ends_with(&format!(" — {detail}")), "{legs}");
        assert_eq!((&v["drops"], &v["can_send"]), (&Value::Null, &json!(true)));
    }

    /// Each case the legs row once promised a bracket Send refuses, staged on
    /// the sim book as the window stages it: the ticket's `drops` names it.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_ticket_drops_the_pairs_send_refuses() {
        let (_dir, model) = crate::tree::tests::sim_model().await;
        let account = crate::tree::tests::ACCOUNT;
        let spot = d(1260, 2);
        model.mark("RKLB", spot, taji_types::clock::now());
        let staged = |price: Decimal, held: bool| {
            let mut draft = Draft::human("equity:RKLB".parse().unwrap(), price, spot, Side::Buy);
            draft.session = Some(EquitySession::Regular);
            draft.pairs = vec![pair(price + Decimal::ONE, price - d(50, 2))];
            model.stage(draft).expect("the draft stages");
            let draft = model.draft().expect("a draft");
            drops(&draft, &model.protection("RKLB"), account, held)
        };

        assert_eq!(
            staged(d(1250, 2), false),
            None,
            "a limit on a flat book sends its bracket"
        );
        assert_eq!(
            staged(d(1300, 2), false),
            None,
            "a buy over the spot is a stop entry and sends its bracket"
        );
        assert_eq!(
            staged(d(1250, 2), true).as_deref(),
            Some("a bracket rides an entry on a flat equity:RKLB"),
            "over shares the row holds"
        );
    }

    /// The route is the wire's answer for this row, carried as it came.
    #[test]
    fn the_ticket_carries_its_route_verbatim() {
        let (staged, size) = face(Actor::Human);
        let order = staged.order(ACCOUNT);
        let route = TicketRoute::Refused(crate::wire::RouteRefusal {
            error: crate::wire::Code::LiveIntent,
            reason: "a live row needs live: true".into(),
            rows: None,
            holders: None,
        });
        let v = payload(
            &order,
            &staged,
            size,
            None,
            route.clone(),
            None,
            &Funds {
                per_point: Some(Decimal::ONE),
                ..Funds::default()
            },
            EquitySession::Regular,
        );
        assert_eq!(v["route"], crate::wire::to_wire(route));
        assert_eq!(v["account"], ACCOUNT, "a refused route claims no route");

        let v = payload(
            &order,
            &staged,
            size,
            None,
            routed(),
            None,
            &Funds {
                per_point: Some(Decimal::ONE),
                ..Funds::default()
            },
            EquitySession::Regular,
        );
        assert_eq!(v["account"], format!("routed: {ACCOUNT}"));
    }

    /// The TIF chips arm what they say: a draft moved to GTC builds a GTC
    /// intent, and the gate table — the last face before the click — prints it.
    #[test]
    fn a_gtc_draft_arms_a_gtc_order() {
        let (mut staged, size) = face(Actor::Human);
        assert_eq!(staged.tif, Tif::Day, "a fresh draft stands for the day");
        staged.tif = Tif::Gtc;

        let order = staged.order(ACCOUNT);
        assert_eq!(order.kind.tif(), Tif::Gtc, "the chip reached the intent");

        let v = payload(
            &order,
            &staged,
            size,
            Some(&Ok(Verdict::Allowed)),
            routed(),
            None,
            &Funds {
                per_point: Some(Decimal::ONE),
                ..Funds::default()
            },
            EquitySession::Regular,
        );
        let rows = v["gate"].as_array().expect("gate rows");
        let tif_row = rows
            .iter()
            .find(|r| r[0] == "time in force")
            .expect("the gate names the time in force");
        assert_eq!(tif_row[1], "GTC");
        let chips = v["controls"]["tif"].as_array().expect("the tif chips");
        assert_eq!(chips[1]["label"], "GTC");
        assert_eq!(chips[1]["on"], true, "the armed chip is the lit one");
        assert_eq!(chips[0]["on"], false);
        assert_eq!(chips[2]["disabled"], true, "IOC is still not armed");
    }

    /// The session chips arm what they say: a 24H draft builds a `24h`
    /// intent, and the gate table — the last face before the click — prints
    /// the session's wire word.
    #[test]
    fn a_24h_draft_arms_a_24h_order() {
        let (mut staged, size) = face(Actor::Human);
        staged.session = Some(EquitySession::H24);

        let order = staged.order(ACCOUNT);
        assert_eq!(
            order.kind.session(),
            taji_brokerage::EquitySession::H24,
            "the chip reached the intent"
        );

        let v = payload(
            &order,
            &staged,
            size,
            Some(&Ok(Verdict::Allowed)),
            routed(),
            None,
            &Funds {
                per_point: Some(Decimal::ONE),
                ..Funds::default()
            },
            EquitySession::Regular,
        );
        let rows = v["gate"].as_array().expect("gate rows");
        let session_row = rows
            .iter()
            .find(|r| r[0] == "session")
            .expect("the gate names the session");
        assert_eq!(session_row[1], "24h");
        let chips = v["controls"]["session"].as_array().expect("session chips");
        assert_eq!(chips[2]["label"], "24H");
        assert_eq!(chips[2]["value"], "24h");
        assert_eq!(chips[2]["on"], true, "the armed chip is the lit one");
        assert_eq!(chips[0]["on"], false);
        assert_eq!(chips[1]["on"], false);
    }

    /// The mock's `trade.ticket.size`: the share count falls out of the budget
    /// and the stop, and says so.
    #[test]
    fn the_quantity_states_the_arithmetic_that_produced_it() {
        let mut draft = Draft::human(
            "equity:AMD".parse().unwrap(),
            d(5400, 2),
            d(5500, 2),
            Side::Buy,
        );
        draft.risk_budget = Some(d(450, 0));
        draft.pairs = vec![pair(d(5570, 2), d(5345, 2))];
        let (staged, size) = seated(draft);
        let v = built(&staged, size, Some(Ok(Verdict::Allowed)));
        let q = stat(&v, "Quantity");
        assert_eq!(q["value"], "818");
        assert_eq!(q["basis"], "= $450.00 ÷ 0.55 per share to the stops");
        assert_eq!(stat(&v, "Risk to stop")["value"], "$449.90");
        assert_eq!(stat(&v, "Reward to take")["value"], "$1,390.60");
        assert_eq!(stat(&v, "R multiple")["value"], "3.09R");
    }

    /// A figure past the Decimal range reads nothing rather than ending the
    /// kernel: 10^28 shares at 10 times their notional or their 9.00 to each
    /// exit overflowed. The seat now refuses that size, so it is handed in.
    #[test]
    fn a_figure_past_the_decimal_range_reads_nothing() {
        let mut staged = Draft::human("equity:AMD".parse().unwrap(), d(10, 0), d(10, 0), Side::Buy);
        staged.qty = Decimal::from_i128_with_scale(10_i128.pow(28), 0);
        staged.pairs = vec![pair(d(19, 0), d(1, 0))];
        let size = Size {
            qty: staged.qty,
            derived: false,
        };
        let v = built_at(&staged, size, None, None);
        assert_eq!(
            stat(&v, "Quantity")["value"],
            "10,000,000,000,000,000,000,000,000,000"
        );
        for label in ["Risk to stop", "Reward to take", "R multiple", "Notional"] {
            assert_eq!(stat(&v, label), Value::Null, "{label}");
        }
        let gate = v["gate"].as_array().expect("gate rows");
        assert!(gate.iter().all(|row| row[0] != "notional"), "{gate:?}");
    }

    /// Every figure states its basis; no figure without one.
    #[test]
    fn no_figure_appears_without_its_basis() {
        let (staged, size) = face(Actor::Human);
        let v = built(&staged, size, Some(Ok(Verdict::Allowed)));
        for row in v["stats"].as_array().expect("stats") {
            let basis = row["basis"].as_str().unwrap_or_default();
            assert!(!basis.is_empty(), "{row} has a figure and no basis");
        }
    }

    /// The face carries the draft symbol's own tick and multiplier, so the window
    /// sizes a draft whatever chart is focused.
    #[test]
    fn the_ticket_carries_the_symbols_instrument() {
        let (staged, size) = seated(Draft::human(
            "future:MNQZ26".parse().unwrap(),
            d(21000, 0),
            d(21010, 0),
            Side::Buy,
        ));
        let v = built(&staged, size, None);
        assert_eq!(
            v["instrument"],
            json!(crate::tree::instrument_spec(&crate::it("future:MNQZ26")))
        );
        assert_eq!(v["instrument"]["facts"]["multiplier"], "2");
    }

    /// An option draft's instrument is the option's own, its underlying named
    /// (an SPXW option's the `$SPX` index), not its root's equity.
    #[test]
    fn an_option_ticket_carries_the_options_instrument() {
        let (staged, size) = seated(Draft::human(
            "option:SPXW261218C06000000".parse().unwrap(),
            d(10, 0),
            d(10, 0),
            Side::Buy,
        ));
        let v = built(&staged, size, None);
        assert_eq!(
            v["instrument"],
            json!(crate::tree::instrument_spec(&crate::it(
                "option:SPXW261218C06000000"
            )))
        );
        assert_eq!(v["instrument"]["underlying"], "index:$SPX");
    }

    /// A future draft has a face: contracts, and no dollar notional.
    #[test]
    fn a_future_draft_has_a_face_in_contracts() {
        let mut draft = Draft::human(
            "future:MNQZ26".parse().unwrap(),
            d(21000, 0),
            d(30445, 0),
            Side::Buy,
        );
        draft.qty = d(2, 0);
        let (staged, size) = seated(draft);
        let v = built(&staged, size, Some(Ok(Verdict::Allowed)));
        assert_eq!(v["header"], "MNQZ26 · BUY · LIMIT 21000.00");
        assert_eq!(v["send"], "Send — 2 contracts MNQZ26 LIMIT");
        let rows = v["gate"].as_array().expect("gate rows");
        assert!(!rows.is_empty());
        let quantity = rows
            .iter()
            .find(|r| r[0] == "quantity")
            .expect("a quantity row");
        assert_eq!(quantity[1], "2 contracts");
        assert!(!rows.iter().any(|r| r[0] == "notional"), "{rows:?}");
    }

    /// A future ticket names its class, so the page offers it no session.
    /// With no point value known its risk is in points, and the budget sizes
    /// nothing rather than reading points as dollars.
    #[test]
    fn a_future_ticket_without_a_multiplier_counts_points() {
        let mut draft = Draft::human(
            "future:MNQZ26".parse().unwrap(),
            d(21000, 0),
            d(21010, 0),
            Side::Buy,
        );
        draft.risk_budget = Some(d(100, 0));
        draft.pairs = vec![pair(d(21050, 0), d(20990, 0))];
        let (staged, size) = seated(draft);
        assert!(!size.derived);
        let v = built(&staged, size, Some(Ok(Verdict::Allowed)));
        assert_eq!(v["class"], "Future");
        assert_eq!(
            stat(&v, "Risk to stop")["value"],
            format!("{:.2} pts", size.qty * d(10, 0))
        );
        for row in v["stats"].as_array().expect("stats") {
            let basis = row["basis"].as_str().expect("basis");
            assert!(!basis.contains("per share"), "{basis}");
        }
        let basis = stat(&v, "Quantity")["basis"].clone();
        assert!(
            basis
                .as_str()
                .expect("basis")
                .contains("point value is not known"),
            "{basis}"
        );
        assert_eq!(stat(&v, "Cost"), Value::Null, "a cost is never guessed");
    }

    /// With its point value a future states its notional (never a guessed
    /// margin), its risk per contract and what one tick is worth.
    #[test]
    fn a_future_ticket_states_its_notional_and_tick() {
        let mut draft = Draft::human(
            "future:MNQZ26".parse().unwrap(),
            d(24850, 0),
            d(24871, 0),
            Side::Buy,
        );
        draft.qty = d(2, 0);
        draft.pairs = vec![pair(d(24950, 0), d(24800, 0))];
        let (staged, size) = seated_at(draft, Some(d(2, 0)));
        let v = built_at(&staged, size, Some(Ok(Verdict::Allowed)), Some(d(2, 0)));
        assert_eq!(v["header"], "MNQZ26 · BUY · LIMIT 24850.00");
        assert_eq!(
            stat(&v, "Risk to stop"),
            json!({"label": "Risk to stop", "value": "$200.00", "basis": "50 pt × $2 × 2 contracts to stop 24,800.00"})
        );
        assert_eq!(
            stat(&v, "Notional"),
            json!({"label": "Notional", "value": "$99,400.00", "basis": "2 contracts × 24,850.00 × $2 per point"})
        );
        assert_eq!(
            stat(&v, "Tick"),
            json!({"label": "Tick", "value": "$0.50", "basis": "$0.50 = 0.25 pt × $2"})
        );
        assert_eq!(stat(&v, "Cost"), Value::Null);
    }

    /// The face over a live `quote` of `bid`/`ask`, as the wire reads it.
    fn quoted_face(staged: &Draft, size: Size, quote: (Decimal, Decimal)) -> Value {
        quoted_on(staged, size, quote, ladder(staged))
    }

    /// [`quoted_face`] with the face's ladder named.
    fn quoted_on(
        staged: &Draft,
        size: Size,
        (bid, ask): (Decimal, Decimal),
        ticks: Option<Ticks>,
    ) -> Value {
        let order = staged.order(ACCOUNT);
        let quote = NetQuote::new(bid, ask, Some(at(EquitySession::Regular)));
        crate::wire::to_wire(
            super::payload(
                &order,
                staged,
                size,
                Some(&Ok(Verdict::Allowed)),
                routed(),
                None,
                &Funds {
                    per_point: known(&staged.symbol),
                    ..Funds::default()
                },
                at(EquitySession::Regular),
                None,
                None,
                Some(quote),
                None,
                ticks,
            )
            .expect("a draft has an entry"),
        )
    }

    /// Every lone instrument's draft holds its own quotes stream, so its face
    /// reads a live quote; a spread's is its legs'.
    #[test]
    fn a_lone_draft_quotes_as_its_own_instrument() {
        for symbol in [
            "equity:AAPL",
            "future:ESZ26",
            "crypto:BTC/USD",
            "option:AAPL251017C00190000",
        ] {
            let draft = Draft::human(symbol.parse().unwrap(), d(100, 0), d(100, 0), Side::Buy);
            assert_eq!(quoted(&draft), Some(draft.symbol.clone()), "{symbol}");
        }
    }

    /// The face serves the quote's spread and where the price and a stop
    /// limit's limit sit against the side the order trades at, counted on the
    /// instrument's own ladder; without a quote or a known tick, none.
    #[test]
    fn the_face_serves_the_spread_and_where_its_prices_sit() {
        let face = |side: Side, price: Decimal, quote: (Decimal, Decimal)| {
            let draft = Draft::human("equity:AAPL".parse().unwrap(), price, d(34089, 2), side);
            let (staged, size) = seated(draft);
            quoted_face(&staged, size, quote)
        };
        let book = (d(34088, 2), d(34090, 2));
        let v = face(Side::Buy, d(34056, 2), book);
        assert_eq!(
            (&v["spread"], &v["price_against"], &v["limit_against"]),
            (&json!("0.02"), &json!("Ask − 34"), &Value::Null)
        );
        assert_eq!(
            face(Side::Sell, d(34090, 2), book)["price_against"],
            "Bid + 2"
        );
        assert_eq!(face(Side::Buy, d(34090, 2), book)["price_against"], "Ask");
        // Across the $1 band: 0.98 to 1.00 is 200 sub-penny ticks, 1.00 to 1.02 two cents.
        let penny = face(Side::Buy, d(102, 2), (d(97, 2), d(98, 2)));
        assert_eq!(penny["price_against"], "Ask + 202");

        let mut draft = Draft::human(
            "equity:AAPL".parse().unwrap(),
            d(34100, 2),
            d(34089, 2),
            Side::Buy,
        );
        draft.inferred.exec = Exec::StpLmt;
        draft.limit = Some(d(34110, 2));
        let (staged, size) = seated(draft);
        let v = quoted_face(&staged, size, book);
        assert_eq!(
            (&v["price_against"], &v["limit_against"]),
            (&json!("Ask + 10"), &json!("Ask + 20"))
        );

        let (staged, size) = seated(Draft::human(
            "crypto:BTC/USD".parse().unwrap(),
            d(6000012, 2),
            d(6000012, 2),
            Side::Buy,
        ));
        let v = quoted_face(&staged, size, (d(6000010, 2), d(6000013, 2)));
        assert_eq!(
            (&v["spread"], &v["price_against"]),
            (&json!("0.03"), &Value::Null),
            "a pair has no known tick"
        );

        let (staged, size) = seated(Draft::human(
            "equity:AAPL".parse().unwrap(),
            d(34056, 2),
            d(34089, 2),
            Side::Buy,
        ));
        let v = built(&staged, size, Some(Ok(Verdict::Allowed)));
        assert_eq!(
            (&v["spread"], &v["price_against"]),
            (&Value::Null, &Value::Null),
            "no quote"
        );
    }

    /// The face's ladder for an SPX box nets in pennies; its call vertical alone in nickels.
    #[test]
    fn an_spx_box_tracks_on_pennies_and_its_vertical_on_nickels() {
        let leg = |contract: &str, side: Side| intent::Leg {
            instrument: Instrument::of_symbol(contract).expect("an option"),
            side,
            ratio: 1,
            effect: None,
        };
        let mut draft = Draft::human(
            "index:$SPX".parse().unwrap(),
            Decimal::ZERO,
            Decimal::new(6000, 0),
            Side::Buy,
        );
        draft.legs = vec![
            leg("SPXW261218C06000000", Side::Buy),
            leg("SPXW261218C06100000", Side::Sell),
            leg("SPXW261218P06000000", Side::Sell),
            leg("SPXW261218P06100000", Side::Buy),
        ];
        assert_eq!(
            ladder(&draft),
            Some(Ticks::one(Decimal::new(1, 2))),
            "the box"
        );
        draft.legs.truncate(2);
        assert_eq!(
            ladder(&draft),
            Some(Ticks::one(Decimal::new(5, 2))),
            "the vertical"
        );
    }

    /// The distance counts on the ladder the face serves, the venue's, not
    /// the table's: a nickel ladder reads a quarter's gap as five ticks.
    #[test]
    fn the_prices_sit_against_the_quote_on_the_ladder_the_face_serves() {
        let (staged, size) = seated(Draft::human(
            "equity:AAPL".parse().unwrap(),
            d(34075, 2),
            d(34089, 2),
            Side::Buy,
        ));
        let book = (d(34088, 2), d(34090, 2));
        let on = |ticks| quoted_on(&staged, size, book, ticks)["price_against"].clone();
        assert_eq!(on(ladder(&staged)), "Ask − 15", "the table's cent");
        assert_eq!(
            on(Some(Ticks::one(d(5, 2)))),
            "Ask − 3",
            "the venue's nickel"
        );
        assert_eq!(on(None), Value::Null, "no ladder known");
    }

    /// An option's penny ladder: 2.95 to 3.10 is five cents then two nickels.
    #[test]
    fn ticks_count_each_rung_in_its_own_increment() {
        let penny = Ticks::penny();
        assert_eq!(ticks_between(&penny, d(310, 2), d(295, 2)), d(-7, 0));
        assert_eq!(ticks_between(&penny, d(295, 2), d(310, 2)), d(7, 0));
        assert_eq!(ticks_between(&penny, d(120, 2), d(120, 2)), Decimal::ZERO);
    }

    /// An equity's tick is worth its rung at the anchor: a cent at $1 and
    /// over, a hundredth of one under.
    #[test]
    fn an_equitys_tick_is_valued_at_its_rung() {
        for (price, value, basis) in [
            (d(18500, 2), "$0.01", "$0.01 = 0.01 pt × $1"),
            (d(50, 2), "$0.0001", "$0.0001 = 0.0001 pt × $1"),
        ] {
            let (staged, size) = seated(Draft::human(
                "equity:AAPL".parse().unwrap(),
                price,
                price,
                Side::Buy,
            ));
            let v = built(&staged, size, Some(Ok(Verdict::Allowed)));
            assert_eq!(
                stat(&v, "Tick"),
                json!({"label": "Tick", "value": value, "basis": basis})
            );
        }
    }

    /// A symbol with no tick Taji knows has no default pair, but its exits
    /// stay open: the person states the prices.
    #[test]
    fn exits_stay_open_without_a_known_tick() {
        for symbol in ["crypto:BTC/USD", "equity:AAPL"] {
            let draft = Draft::human(symbol.parse().unwrap(), d(100, 0), d(100, 0), Side::Buy);
            assert_eq!(
                crate::wire::to_wire(controls(&draft, EquitySession::Regular))["exits"],
                json!({"disabled": false}),
                "{symbol}"
            );
        }
    }

    /// A single leg costs its premium times the shares a contract carries, and
    /// breaks even that premium past its strike.
    #[test]
    fn an_option_ticket_states_its_cost_and_breakeven() {
        for (symbol, breakeven, sign) in [
            ("AAPL251017C00190000", "193.20", "+"),
            ("AAPL251017P00190000", "186.80", "−"),
        ] {
            let mut draft = Draft::human(
                format!("option:{symbol}").parse().unwrap(),
                d(320, 2),
                d(331, 2),
                Side::Buy,
            );
            draft.qty = d(5, 0);
            let (staged, size) = seated_at(draft, Some(d(100, 0)));
            let v = built_at(&staged, size, Some(Ok(Verdict::Allowed)), Some(d(100, 0)));
            assert_eq!(
                stat(&v, "Cost"),
                json!({"label": "Cost", "value": "$1,600.00", "basis": "5 contracts × 3.20 × 100 shares"})
            );
            assert_eq!(
                stat(&v, "Breakeven"),
                json!({"label": "Breakeven", "value": breakeven, "basis": format!("190 strike {sign} 3.20")})
            );
        }
    }

    /// A limit the venue sends in no off-hours session goes in the regular one:
    /// the ticket says it queues for the open, and its chips offer only what
    /// the venue declared.
    #[test]
    fn a_ticket_off_hours_says_a_regular_only_venue_queues_for_the_open() {
        let _vendors = crate::wire::fixture::composed();
        let mut draft = Draft::human(
            "option:AAPL251017C00190000".parse().unwrap(),
            d(320, 2),
            d(331, 2),
            Side::Buy,
        );
        draft.qty = d(1, 0);
        draft.orders.sessions = taji_brokerage::SessionSet::regular_only();
        draft.orders.tifs = vec![taji_brokerage::intent::TifWord::Gtc];
        let (staged, size) = seated_at(draft, Some(d(100, 0)));
        let order = staged.order(ACCOUNT);
        let ticket = |clock| {
            payload(
                &order,
                &staged,
                size,
                None,
                routed(),
                None,
                &Funds {
                    per_point: Some(d(100, 0)),
                    ..Funds::default()
                },
                clock,
            )
        };
        for clock in [EquitySession::Extended, EquitySession::H24] {
            let v = ticket(clock);
            assert_eq!(
                v["notice"],
                "Alpaca takes this order in the regular session only. It queues for the open, Wed 09:30 ET.",
                "{clock:?}"
            );
            assert_eq!(v["can_send"], true);
        }
        assert_eq!(order.kind.session(), EquitySession::Regular);
        let v = ticket(EquitySession::Regular);
        assert_eq!(v["notice"], Value::Null);
        let broken = crate::wire::to_wire(
            super::payload(
                &order,
                &staged,
                size,
                None,
                routed(),
                None,
                &Funds {
                    per_point: Some(d(100, 0)),
                    ..Funds::default()
                },
                at(EquitySession::Extended),
                None,
                Some(&break_row(BreakKind::QuantityShort)),
                None,
                None,
                None,
            )
            .expect("a draft has an entry"),
        );
        let notice = broken["notice"].as_str().expect("a notice");
        assert!(
            notice.starts_with(
                "Alpaca takes this order in the regular session only. It queues for the open, Wed 09:30 ET. Taji shows 10 "
            ) && notice.ends_with(", Alpaca shows 4. Your order still goes to Alpaca; the position and P&L shown here may be off until they agree."),
            "{notice}"
        );
        let disabled = |chips: &Value| -> Vec<String> {
            chips
                .as_array()
                .expect("chips")
                .iter()
                .filter(|c| c["disabled"] == true)
                .map(|c| c["label"].as_str().expect("label").to_string())
                .collect()
        };
        assert_eq!(disabled(&v["controls"]["session"]), ["EXTENDED", "24H"]);
        assert_eq!(disabled(&v["controls"]["tif"]), ["DAY", "IOC"]);
    }

    /// A pair sized in dollars says so, in its base, at its own decimals; and
    /// no row sends its bracket.
    #[test]
    fn a_crypto_ticket_names_its_dollars() {
        let mut draft = Draft::human(
            "crypto:DOGE/USD".parse().unwrap(),
            d(12345, 5),
            d(12391, 5),
            Side::Buy,
        );
        draft.notional = Some(d(500, 0));
        let (staged, size) = seated_at(draft, Some(Decimal::ONE));
        let v = built_at(
            &staged,
            size,
            Some(Ok(Verdict::Allowed)),
            Some(Decimal::ONE),
        );
        assert_eq!(v["header"], "DOGE/USD · BUY · LIMIT 0.12345");
        assert_eq!(v["send"], "Send — 4,050.22276225 DOGE LIMIT");
        assert_eq!(stat(&v, "Quantity")["value"], "4,050.22276225");
        assert_eq!(
            stat(&v, "Quantity")["basis"],
            "= $500.00 ÷ 0.12345, to the pair's step"
        );
        assert_eq!(
            stat(&v, "Cost"),
            json!({"label": "Cost", "value": "$500.00", "basis": "$500.00 → 4,050.22276225 DOGE at 0.12345"})
        );
        let mut paired = staged.clone();
        paired.pairs = vec![pair(d(13000, 5), d(12000, 5))];
        assert_eq!(
            drops(&paired, &ProtectionCapability::default(), ACCOUNT, false).as_deref(),
            Some("alpaca_paper_0000 does not send a crypto bracket")
        );
    }

    /// With the point value a $100 budget over a 10-point stop on a $2 point
    /// is 5 contracts, and the risk is dollars again.
    #[test]
    fn a_future_budget_sizes_by_its_multiplier() {
        let mut draft = Draft::human(
            "future:MNQZ26".parse().unwrap(),
            d(21000, 0),
            d(21010, 0),
            Side::Buy,
        );
        draft.risk_budget = Some(d(100, 0));
        draft.pairs = vec![pair(d(21050, 0), d(20990, 0))];
        let (staged, size) = seated_at(draft, Some(d(2, 0)));
        assert_eq!(size.qty, d(5, 0));
        let v = built_at(&staged, size, Some(Ok(Verdict::Allowed)), Some(d(2, 0)));
        let risk = stat(&v, "Risk to stop");
        assert_eq!(risk["value"], "$100.00");
        assert_eq!(risk["basis"], "10 pt × $2 × 5 contracts to stop 20,990.00");
        assert_eq!(
            stat(&v, "Quantity")["basis"],
            "= $100.00 ÷ (10.00 pts × $2 per contract) to the stops"
        );
    }

    /// An agent draft wears the chip, its one line of rationale, and the
    /// verbatim — and the source it goes as says Agent.
    #[test]
    fn an_agent_draft_carries_the_chip_the_rationale_and_the_verbatim() {
        let (staged, size) = face(Actor::Agent {
            session_id: "sess-1".into(),
            rationale: "third test of this shelf; the prior two held".into(),
        });
        let v = built(&staged, size, Some(Ok(Verdict::Allowed)));
        assert_eq!(v["actor"]["chip"], "PROPOSAL · agent");
        assert_eq!(
            v["actor"]["rationale"],
            "third test of this shelf; the prior two held"
        );
        assert_eq!(
            v["actor"]["verbatim"],
            "The agent stages through the same catalog your click uses; sending waits for you or an approval."
        );
        assert_eq!(v["actor"]["origin"], json!([]));
        let source = v["gate"]
            .as_array()
            .expect("gate")
            .iter()
            .find(|r| r[0] == "source")
            .expect("a source row")[1]
            .clone();
        assert_eq!(source, "Agent(\"taji-agent\")");
    }

    fn pane(written: bool) -> Actor {
        Actor::Pane(PaneRef {
            plugin: "scalper".into(),
            version: "3".into(),
            written,
        })
    }

    /// A pane's draft wears its chip and verbatim, names the pane, and goes as
    /// the person's.
    #[test]
    fn a_pane_draft_carries_its_chip_the_verbatim_and_the_pane() {
        let (staged, size) = face(pane(true));
        let v = built(&staged, size, Some(Ok(Verdict::Allowed)));
        assert_eq!(v["actor"]["chip"], "STAGED · scalper@3's pane");
        assert_eq!(
            v["actor"]["verbatim"],
            "scalper@3's pane staged this; sending is yours."
        );
        assert_eq!(v["actor"]["rationale"], "");
        assert_eq!(v["actor"]["origin"], json!([]));
        assert!(v["actor"]["instruments"].is_null());
        assert_eq!(
            v["actor"]["pane"],
            json!({"plugin": "scalper", "version": "3", "written": true})
        );
        let (staged, size) = face(pane(false));
        let v = built(&staged, size, Some(Ok(Verdict::Allowed)));
        assert_eq!(v["actor"]["chip"], "STAGED · scalper 3's pane");
        let (staged, size) = face(Actor::Agent {
            session_id: "sess-1".into(),
            rationale: "the shelf held".into(),
        });
        let v = built(&staged, size, Some(Ok(Verdict::Allowed)));
        assert!(v["actor"]["pane"].is_null(), "{v}");
    }

    /// A kept comparison bracketing each of `symbols`, a row apiece.
    pub(crate) fn compared(symbols: &[&str]) -> IdeaCompare {
        let row = |symbol: &&str| crate::study::compare::IdeaRow {
            label: (*symbol).into(),
            symbol: Some((*symbol).into()),
            pays: crate::study::compare::IdeaPays::Bracket,
            at_risk: None,
            reward: None,
            costs: None,
            account: None,
            ev_per_usd: None,
            terms: None,
            why: None,
        };
        IdeaCompare {
            id: "cmp-1".into(),
            study: "s-1".into(),
            idea: "Buy AMD 212.40 · stop 211.85 · take 214.10".into(),
            sessions: 3,
            basis: String::new(),
            rows: symbols.iter().map(row).collect(),
        }
    }

    #[test]
    fn with_proposal_lands_on_an_agent_face_only() {
        let origin = vec![crate::badge::Sourced::yours("mine@2".into())];
        let with = |actor: Actor, instruments: Option<IdeaCompare>| {
            let (staged, size) = face(actor);
            let order = staged.order(ACCOUNT);
            let ticket = super::payload(
                &order,
                &staged,
                size,
                Some(&Ok(Verdict::Allowed)),
                routed(),
                None,
                &Funds::default(),
                at(EquitySession::Regular),
                None,
                None,
                None,
                None,
                None,
            )
            .expect("a draft has an entry");
            crate::wire::to_wire(ticket.with_proposal(origin.clone(), instruments))
        };
        let agent = || Actor::Agent {
            session_id: "sess-1".into(),
            rationale: "the shelf held".into(),
        };
        let face = with(agent(), None);
        assert_eq!(face["actor"]["origin"][0]["name"], "mine@2", "{face}");
        assert!(face["actor"]["instruments"].is_null(), "{face}");
        let face = with(agent(), Some(compared(&["equity:QQQ", "equity:AMD"])));
        assert_eq!(face["actor"]["instruments"]["id"], "cmp-1", "{face}");
        assert_eq!(face["actor"]["instruments"]["staged"], 1, "{face}");
        let face = with(agent(), Some(compared(&["equity:QQQ"])));
        assert_eq!(
            face["actor"]["instruments"]["rows"][0]["label"],
            "equity:QQQ"
        );
        assert!(face["actor"]["instruments"]["staged"].is_null(), "{face}");
        assert!(with(Actor::Human, Some(compared(&["equity:AMD"])))["actor"].is_null());
        let face = with(pane(true), Some(compared(&["equity:AMD"])));
        assert_eq!(face["actor"]["origin"], json!([]), "{face}");
        assert!(face["actor"]["instruments"].is_null(), "{face}");
    }

    #[test]
    fn a_human_draft_wears_no_actor_face() {
        let (staged, size) = face(Actor::Human);
        let v = built(&staged, size, Some(Ok(Verdict::Allowed)));
        assert!(v["actor"].is_null());
    }

    /// A refusal is shown verbatim, and nothing else on the face pretends it
    /// did not happen.
    #[test]
    fn a_refusal_renders_the_reason_verbatim() {
        let (staged, size) = face(Actor::Human);
        let v = built(&staged, size, Some(Ok(refusal())));
        assert!(
            v["disposition"]["chip"]
                .as_str()
                .expect("a chip")
                .starts_with("REFUSED · "),
            "{v}"
        );
        assert_eq!(v["disposition"]["tone"], "bad");
    }

    /// The ticket says the gate's reason as a sentence, never its `Debug` shape.
    #[test]
    fn a_refusal_chip_is_a_sentence() {
        let (staged, size) = face(Actor::Human);
        let v = built(&staged, size, Some(Ok(refusal())));
        assert_eq!(v["disposition"]["chip"], "REFUSED · qty must be positive");
    }

    /// A refused draft withdraws its own send. The gate stays the guard — this
    /// only stops the face offering a click it already knows is refused.
    #[test]
    fn a_refused_verdict_withdraws_the_send() {
        let (staged, size) = face(Actor::Human);
        assert_eq!(built(&staged, size, Some(Ok(refusal())))["can_send"], false);
        assert_eq!(
            built(&staged, size, Some(Ok(Verdict::Allowed)))["can_send"],
            true
        );
        assert_eq!(built(&staged, size, None)["can_send"], true);
        assert_eq!(
            built(&staged, size, Some(Err("the gate is out".into())))["can_send"],
            true
        );
    }

    /// A refused route is `no_route` with its reason: the venue's own words.
    fn refused_route(reason: &str) -> TicketRoute {
        TicketRoute::Refused(crate::wire::RouteRefusal {
            error: crate::wire::Code::NoRoute,
            reason: reason.into(),
            rows: None,
            holders: None,
        })
    }

    /// The venue refuses the order the route names: the face withdraws the
    /// send and says the reason, an order's and a spread's, ahead of the
    /// gate's asking and its clear, behind the gate's own refusal.
    #[test]
    fn a_refused_route_withdraws_the_send() {
        let words = "qty 1.5 is off the step of 1";
        let (staged, size) = face(Actor::Human);
        let mut spread = Draft::human(
            "equity:SPY".parse().unwrap(),
            Decimal::ZERO,
            d(500, 0),
            Side::Buy,
        );
        let leg = |contract: &str, side: Side| intent::Leg {
            instrument: Instrument::of_symbol(contract).expect("an option"),
            side,
            ratio: 1,
            effect: None,
        };
        spread.legs = vec![
            leg("SPY261016P00500000", Side::Buy),
            leg("SPY261016P00495000", Side::Sell),
        ];
        spread.net = Some(NetPrice::Debit(d(50, 2)));
        spread.qty = Decimal::ONE;
        let spread_size = size_draft(&spread, None).unwrap();
        for (staged, size) in [(staged, size), (spread, spread_size)] {
            let order = staged.order(ACCOUNT);
            let on = |verdict: Option<&Result<Verdict, String>>, route: TicketRoute| {
                payload(
                    &order,
                    &staged,
                    size,
                    verdict,
                    route,
                    None,
                    &Funds::default(),
                    EquitySession::Regular,
                )
            };
            for verdict in [None, Some(Ok(Verdict::Allowed)), Some(Err("out".into()))] {
                let v = on(verdict.as_ref(), refused_route(words));
                assert_eq!(v["can_send"], false, "{verdict:?}");
                assert_eq!(v["disposition"]["chip"], format!("REFUSED · {words}"));
                assert_eq!(v["disposition"]["tone"], "bad");
                assert_eq!(
                    v["disposition"]["note"],
                    "the venue refuses this order; nothing is sent"
                );
            }
            let gate = Ok(refusal());
            let v = on(Some(&gate), refused_route(words));
            assert_eq!(v["disposition"]["chip"], "REFUSED · qty must be positive");
            let v = on(Some(&Ok(Verdict::Allowed)), routed());
            assert_eq!(v["can_send"], true);
            assert_eq!(v["disposition"]["chip"], "ADVISORY · CLEAR");
        }
    }

    /// The render's asset facts live and die with the render: kept when the
    /// answer is the current one, dropped with a stale one, cleared by a new
    /// draft.
    #[test]
    fn the_ticket_keeps_the_asset_of_its_render() {
        let asset = AssetFacts {
            min_notional: Some(Decimal::TEN),
            ..AssetFacts::default()
        };
        let mut t = TicketState::default();
        let first = t.touched().expect("nothing in flight");
        t.touched();
        let again = t
            .landed(first, Ok(Verdict::Allowed), None, asset.clone())
            .expect("the later edit is unanswered");
        assert_eq!(t.asset, AssetFacts::default(), "a stale render is dropped");
        assert!(
            t.landed(again, Ok(Verdict::Allowed), None, asset.clone())
                .is_none()
        );
        assert_eq!(t.asset, asset);
        t.reset(Uuid::nil());
        assert_eq!(t.asset, AssetFacts::default());
    }

    /// `RejectReason` is not nameable here — `taji` declares no `stadium`, and
    /// `dependency_audit.rs` keeps it that way — so the simplest refusal is
    /// deserialized into the variant `Verdict::Refused` infers.
    fn refusal() -> Verdict {
        Verdict::Refused(
            serde_json::from_str(r#"{"Validation":"qty must be positive"}"#)
                .expect("the gate's simplest refusal"),
        )
    }

    /// The legs row says what the click actually sends.
    #[test]
    fn the_legs_row_names_the_bracket_this_send_carries() {
        let (staged, size) = face(Actor::Human);
        let v = built(&staged, size, Some(Ok(Verdict::Allowed)));
        let legs = v["legs"].as_str().expect("legs");
        assert_eq!(
            legs,
            "take 214.10 · stop 211.85 × 818 — sent with the entry as one venue bracket",
        );

        let mut runner = staged.clone();
        runner.pairs.push(ExitPair {
            take: None,
            stop: d(21185, 2),
            on: None,
        });
        assert!(
            super::legs(&runner, None, None)
                .ends_with("sent with the entry as one venue bracket and an OTO"),
            "a stop-only pair is the OTO"
        );

        let mut naked = staged.clone();
        naked.pairs.clear();
        let v = built(&naked, size, Some(Ok(Verdict::Allowed)));
        assert_eq!(v["legs"], "none — naked entry");
    }

    /// The debounce: one render on the wire, and an edit that arrives while it
    /// is out is re-issued rather than dropped or doubled.
    #[test]
    fn one_render_is_in_flight_at_a_time_and_a_stale_one_is_dropped() {
        let mut t = TicketState::default();
        let first = t.touched().expect("nothing in flight");
        assert!(t.touched().is_none(), "the second edit does not spawn");
        let again = t
            .landed(first, Ok(Verdict::Allowed), None, AssetFacts::default())
            .expect("the later edit is unanswered");
        assert!(t.verdict.is_none(), "a stale render never reaches the face");
        assert!(
            t.landed(again, Ok(Verdict::Allowed), None, AssetFacts::default())
                .is_none()
        );
        assert_eq!(t.verdict, Some(Ok(Verdict::Allowed)));
    }

    mod requote {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::sync::{Arc, Mutex};

        use taji_brokerage::chain::ChainRow;
        use taji_brokerage::spread::Net;
        use taji_brokerage::{Policy, QuoteTick, ReadError};
        use taji_trading::hub::store::Paid;
        use taji_trading::hub::{Composed, TickEvent, TickTx};

        use super::super::*;
        use crate::trading::bridge::TradingBridge;

        const ACCOUNT: &str = crate::tree::tests::ACCOUNT;
        const LEGS: [&str; 2] = ["SPY261016P00500000", "SPY261016P00495000"];

        fn px(cents: i64) -> Decimal {
            Decimal::new(cents, 2)
        }

        /// One [`requote`] turn at `at`: the faces it re-pushed.
        fn faces(
            bridge: &TradingBridge,
            held: &mut BTreeMap<String, DraftQuotes>,
            tickets: &mut BTreeMap<String, TicketState>,
            plane: &Legs,
            at: Instant,
        ) -> Vec<String> {
            requote(&bridge.models, held, tickets, plane, &Handle::current(), at).faces
        }

        /// A plane quoting each leg at what it last ticked: its legs read nets
        /// them, counted, each `spread:` quotes stream is a sender whose rows
        /// are the legs' ticks netted as the hub composes them, and a lone
        /// contract's its own ticks.
        struct Legs {
            at: Mutex<jiff::Timestamp>,
            quotes: Mutex<BTreeMap<String, (Decimal, Decimal)>>,
            ticks: Mutex<Vec<(TickTx, Upstream)>>,
            reads: AtomicUsize,
            /// Whether its ticks say they are delayed.
            delayed: AtomicBool,
        }

        enum Upstream {
            Spread(Composed),
            Contract(String),
        }

        impl Legs {
            fn quoting(first: (i64, i64), second: (i64, i64)) -> Arc<Self> {
                let quotes = [(LEGS[0], first), (LEGS[1], second)]
                    .into_iter()
                    .map(|(leg, (bid, ask))| (leg.to_string(), (px(bid), px(ask))))
                    .collect();
                Arc::new(Self {
                    at: Mutex::new(taji_types::clock::now()),
                    quotes: Mutex::new(quotes),
                    ticks: Mutex::default(),
                    reads: AtomicUsize::new(0),
                    delayed: AtomicBool::new(false),
                })
            }

            fn at(&self) -> jiff::Timestamp {
                *self.at.lock().unwrap()
            }

            /// The plane's clock a second on: what it quotes from now is newer.
            fn later(&self) {
                let mut at = self.at.lock().unwrap();
                *at += jiff::SignedDuration::from_secs(1);
            }

            /// `leg` quoted `bid`/`ask` now and ticked so; `false` once
            /// nothing holds the stream.
            fn tick(&self, leg: usize, (bid, ask): (i64, i64)) -> bool {
                self.quote(leg, (bid, ask));
                self.tick_at(leg, (Some(bid), Some(ask)), self.at())
            }

            /// `leg` quoted `bid`/`ask` now, no tick sent.
            fn quote(&self, leg: usize, (bid, ask): (i64, i64)) {
                self.quotes
                    .lock()
                    .unwrap()
                    .insert(LEGS[leg].into(), (px(bid), px(ask)));
            }

            /// One tick on `leg` stating `sides` at `at`, the plane's quotes
            /// untouched.
            fn tick_at(
                &self,
                leg: usize,
                (bid, ask): (Option<i64>, Option<i64>),
                at: jiff::Timestamp,
            ) -> bool {
                let quote = QuoteTick {
                    volume: None,
                    day: None,
                    symbol: LEGS[leg].into(),
                    class: InstrumentClass::Option,
                    provider: taji_alpaca::provider(),
                    bid_price: bid.map(px),
                    ask_price: ask.map(px),
                    bid_size: None,
                    ask_size: None,
                    ts_event: Some(i64::try_from(at.as_nanosecond()).expect("ns")),
                    ts_init: 0,
                    delayed: Some(self.delayed.load(Ordering::SeqCst)),
                    halted: None,
                    session: None,
                };
                let mut held = false;
                for (tx, upstream) in self.ticks.lock().unwrap().iter_mut() {
                    held |= tx.receiver_count() > 0;
                    let event = match upstream {
                        Upstream::Spread(composed) => composed.on(Update::Quote(quote.clone())),
                        Upstream::Contract(id) => {
                            (*id == quote.symbol).then(|| TickEvent::Quote(quote.clone()))
                        }
                    };
                    if let Some(event) = event {
                        let _ = tx.send(event);
                    }
                }
                held
            }

            /// Every stream's source stops publishing for now.
            fn shut(&self) {
                for (tx, _) in self.ticks.lock().unwrap().iter() {
                    let _ = tx.send(TickEvent::Shut("closed".into()));
                }
            }

            fn reads(&self) -> usize {
                self.reads.load(Ordering::SeqCst)
            }
        }

        #[async_trait::async_trait]
        impl HistoryPlane for Legs {
            async fn fetch(
                &self,
                ask: &taji_brokerage::Get,
                _: &Policy,
                _: &Paid,
            ) -> Result<taji_brokerage::Answer, ReadError> {
                self.reads.fetch_add(1, Ordering::SeqCst);
                let at = self.at();
                taji_trading::hub::netted(ask, |legs| {
                    let rows: Vec<ChainRow> = self
                        .quotes
                        .lock()
                        .unwrap()
                        .iter()
                        .map(|(contract, (bid, ask))| {
                            let mut row = ChainRow::listing("SPY", contract).expect("a contract");
                            (row.bid, row.ask, row.ts) = (Some(*bid), Some(*ask), Some(at));
                            row
                        })
                        .collect();
                    Ok(Net {
                        net: taji_brokerage::spread::net(legs, &rows).expect("both legs"),
                        legs: Vec::new(),
                        provider: taji_alpaca::provider(),
                        spot: None,
                        feed: None,
                    })
                })
            }

            fn stream(&self, ask: &StreamAsk, _: &Policy) -> Result<Feed, ReadError> {
                let [item] = &ask.symbols[..] else {
                    panic!("one item's quotes: {:?}", ask.symbols);
                };
                let upstream = match item {
                    Subject::Spread(legs) => {
                        Upstream::Spread(Composed::new(legs, taji_alpaca::provider()))
                    }
                    Subject::Instrument(contract) => Upstream::Contract(contract.id()),
                    other => panic!("a spread's or a contract's quotes: {other}"),
                };
                let (tx, feed) = Feed::fed(
                    DataProduct::Quotes,
                    item,
                    ask.session.unwrap_or(EquitySession::H24),
                    taji_alpaca::provider(),
                );
                self.ticks.lock().unwrap().push((tx, upstream));
                Ok(feed)
            }
        }

        /// The sim row over `plane` with a debit put vertical staged and its
        /// stage-time render landed, as the kernel's `evaluate_ticket` asks
        /// it, and a bridge assembled by hand around it.
        async fn staged(
            plane: &Arc<Legs>,
        ) -> (
            tempfile::TempDir,
            TradingBridge,
            BTreeMap<String, TicketState>,
        ) {
            let (dir, root, mut model) = crate::tree::tests::sim_root().await;
            model.set_quotes(plane.clone());
            model.stage(vertical()).expect("the spread stages");
            let bridge = TradingBridge {
                models: vec![model],
                accounts: Vec::new(),
                unbound: BTreeMap::new(),
                root,
                tasks: Vec::new(),
            };
            let mut ticket = TicketState::default();
            render(&bridge, &mut ticket).await;
            (dir, bridge, BTreeMap::from([(ACCOUNT.to_string(), ticket)]))
        }

        /// The debit put vertical on [`LEGS`], one combo at 2.00.
        fn vertical() -> Draft {
            let leg = |contract: &str, side: Side| intent::Leg {
                instrument: Instrument::of_symbol(contract).expect("an option"),
                side,
                ratio: 1,
                effect: None,
            };
            let mut draft = Draft::human(
                "equity:SPY".parse().unwrap(),
                Decimal::ZERO,
                Decimal::new(500, 0),
                Side::Buy,
            );
            draft.legs = vec![leg(LEGS[0], Side::Buy), leg(LEGS[1], Side::Sell)];
            draft.net = Some(NetPrice::Debit(px(200)));
            draft.qty = Decimal::ONE;
            draft
        }

        /// One render of the staged draft landed, as the kernel's
        /// `evaluate_ticket` asks it on a stage or an edit.
        async fn render(bridge: &TradingBridge, ticket: &mut TicketState) {
            let token = ticket.touched().expect("none out");
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            bridge.evaluate_on(
                &bridge.models[0],
                &tokio::runtime::Handle::current(),
                token,
                move |token, verdict, preview, asset| {
                    let _ = tx.send((token, verdict, preview, asset));
                },
            );
            let (token, verdict, preview, asset) = rx.recv().await.expect("a render");
            assert!(ticket.landed(token, verdict, preview, asset).is_none());
        }

        fn preview(tickets: &BTreeMap<String, TicketState>) -> &Preview {
            match &tickets[ACCOUNT].preview {
                Some(Ok(preview)) => preview,
                other => panic!("no preview: {other:?}"),
            }
        }

        /// (a) and (d): rows of the `spread:` stream re-quote the open ticket
        /// with no edit, its net the legs' at those quotes; one leg ticked
        /// alone re-quotes nothing.
        #[tokio::test(flavor = "multi_thread")]
        async fn a_leg_tick_requotes_the_open_spreads_net() {
            let plane = Legs::quoting((500, 520), (300, 310));
            let (_dir, bridge, mut tickets) = staged(&plane).await;
            let mut held = BTreeMap::new();
            let now = Instant::now();
            let mut requoted = |tickets: &mut BTreeMap<_, _>| {
                faces(&bridge, &mut held, tickets, plane.as_ref(), now)
            };
            assert_eq!(preview(&tickets).net.expect("a net").mid, px(205));
            assert!(requoted(&mut tickets).is_empty(), "nothing ticked");

            assert!(plane.tick(0, (530, 550)));
            assert!(requoted(&mut tickets).is_empty(), "one leg has no tick");
            assert!(plane.tick(1, (300, 310)));
            assert_eq!(requoted(&mut tickets), vec![ACCOUNT.to_string()]);
            let renewed = preview(&tickets).net.expect("a net");
            assert_eq!(renewed.mid, px(235));
            assert_eq!(preview(&tickets).natural, Some(renewed.ask));
            let legs = bridge.models[0].draft().expect("still staged").legs;
            let quotes = plane.quotes.lock().unwrap().clone();
            let at = plane.at();
            let net = taji_brokerage::spread::net_by(&legs, |leg| {
                (quotes.get(&leg.id())).map(|(bid, ask)| (*bid, *ask, Some(at)))
            });
            assert_eq!(Some(renewed), net);
        }

        /// (b): ten ticks inside [`REQUOTE`] re-quote once, and the last once
        /// more when the window passes; none while a render is out.
        #[tokio::test(flavor = "multi_thread")]
        async fn a_burst_of_ticks_requotes_at_most_twice() {
            let plane = Legs::quoting((500, 520), (300, 310));
            let (_dir, bridge, mut tickets) = staged(&plane).await;
            let mut held = BTreeMap::new();
            let t0 = Instant::now();
            let mut asked = |tickets: &mut BTreeMap<_, _>, at: Instant| {
                faces(&bridge, &mut held, tickets, plane.as_ref(), at).len()
            };
            assert_eq!(asked(&mut tickets, t0), 0, "the hold opens");
            assert!(plane.tick(1, (300, 310)));
            let mut requotes = 0;
            for i in 0..10 {
                assert!(plane.tick(0, (500 + i, 520 + i)));
                requotes += asked(&mut tickets, t0 + Duration::from_millis(20 * i as u64));
            }
            assert_eq!(requotes, 1);
            tickets.get_mut(ACCOUNT).expect("the ticket").in_flight = true;
            assert_eq!(asked(&mut tickets, t0 + REQUOTE), 0, "a render is out");
            tickets.get_mut(ACCOUNT).expect("the ticket").in_flight = false;
            requotes += asked(&mut tickets, t0 + REQUOTE);
            assert_eq!(requotes, 2);
            assert_eq!(preview(&tickets).net.expect("a net").mid, px(214));
            assert_eq!(
                asked(&mut tickets, t0 + REQUOTE * 4),
                0,
                "nothing ticked since"
            );
        }

        /// A re-quote asks no vendor: no legs read, no render (so no gate and
        /// no venue preview), the verdict and the venue's estimate as staged.
        #[tokio::test(flavor = "multi_thread")]
        async fn a_requote_asks_no_vendor() {
            let plane = Legs::quoting((500, 520), (300, 310));
            let (_dir, bridge, mut tickets) = staged(&plane).await;
            let (reads, token) = (plane.reads(), tickets[ACCOUNT].token);
            let (verdict, venue) = (
                tickets[ACCOUNT].verdict.clone(),
                serde_json::to_value(&preview(&tickets).venue).expect("json"),
            );
            let mut held = BTreeMap::new();
            let t0 = Instant::now();
            let opened = faces(&bridge, &mut held, &mut tickets, plane.as_ref(), t0);
            assert!(opened.is_empty(), "the hold opens");
            assert!(plane.tick(1, (300, 310)));
            let mut requotes = 0;
            for i in 0..10 {
                assert!(plane.tick(0, (500 + i, 520 + i)));
                requotes += faces(
                    &bridge,
                    &mut held,
                    &mut tickets,
                    plane.as_ref(),
                    t0 + REQUOTE * u32::try_from(i).expect("small"),
                )
                .len();
            }
            assert_eq!(requotes, 10);
            assert_eq!(plane.reads(), reads, "no legs read");
            let ticket = &tickets[ACCOUNT];
            assert_eq!((ticket.token, ticket.busy()), (token, false), "no render");
            assert_eq!(ticket.verdict, verdict);
            assert_eq!(
                serde_json::to_value(&preview(&tickets).venue).expect("json"),
                venue
            );
        }

        /// Stale over fresh: ticks drained before an edit's render landed,
        /// or carrying an older time than its net, never replace that net;
        /// a newer tick does.
        #[tokio::test(flavor = "multi_thread")]
        async fn a_landed_render_outranks_older_ticks() {
            let plane = Legs::quoting((500, 520), (300, 310));
            let (_dir, bridge, mut tickets) = staged(&plane).await;
            let mut held = BTreeMap::new();
            let t0 = Instant::now();
            let mut asked = |tickets: &mut BTreeMap<_, _>, at: Instant| {
                faces(&bridge, &mut held, tickets, plane.as_ref(), at)
            };
            assert!(asked(&mut tickets, t0).is_empty(), "the hold opens");
            plane.later();
            let older = plane.at();
            assert!(plane.tick(0, (530, 550)));
            assert!(plane.tick(1, (300, 310)));
            tickets.get_mut(ACCOUNT).expect("the ticket").in_flight = true;
            assert!(asked(&mut tickets, t0).is_empty(), "a render is out");
            tickets.get_mut(ACCOUNT).expect("the ticket").in_flight = false;

            plane.later();
            plane.quote(0, (600, 620));
            render(&bridge, tickets.get_mut(ACCOUNT).expect("the ticket")).await;
            assert_eq!(preview(&tickets).net.expect("a net").mid, px(305));
            assert!(
                asked(&mut tickets, t0 + REQUOTE).is_empty(),
                "drained before it landed"
            );
            assert!(plane.tick_at(0, (Some(530), Some(550)), older));
            assert!(plane.tick_at(1, (Some(300), Some(310)), older));
            assert!(
                asked(&mut tickets, t0 + REQUOTE * 2).is_empty(),
                "older than it"
            );
            assert_eq!(preview(&tickets).net.expect("a net").mid, px(305));

            plane.later();
            assert!(plane.tick(0, (610, 630)));
            assert!(plane.tick(1, (300, 310)));
            assert_eq!(
                asked(&mut tickets, t0 + REQUOTE * 3),
                vec![ACCOUNT.to_string()]
            );
            assert_eq!(preview(&tickets).net.expect("a net").mid, px(315));
        }

        /// A lone short put's ticket carries its collateral, the strike's
        /// shares, and its credit, as the one-leg payoff states them.
        #[tokio::test(flavor = "multi_thread")]
        async fn an_option_drafts_preview_states_collateral_and_premium() {
            let plane = Legs::quoting((500, 520), (300, 310));
            let (_dir, bridge, mut tickets) = staged(&plane).await;
            let mut put = Draft::human(
                format!("option:{}", LEGS[0]).parse().unwrap(),
                px(310),
                px(310),
                Side::Sell,
            );
            put.qty = Decimal::TWO;
            bridge.models[0].stage(put).expect("the put stages");
            let ticket = tickets.get_mut(ACCOUNT).expect("the ticket");
            render(&bridge, ticket).await;
            let payoff = preview(&tickets).payoff.clone().expect("a payoff");
            assert_eq!(payoff.collateral, Some(Decimal::from(100_000)));
            assert_eq!(payoff.premium, Decimal::from(620));
            assert_eq!(payoff.max_loss, Some(Decimal::from(99_380)));
        }

        /// A lone contract's draft is quoted live: its quotes stream holds
        /// while it is staged, each tick re-pushes its ticket, and its newest
        /// two-sided tick is the face's `quote`; a spread's ticks never are.
        #[tokio::test(flavor = "multi_thread")]
        async fn a_lone_contracts_tick_requotes_its_ticket() {
            let plane = Legs::quoting((500, 520), (300, 310));
            let (_dir, bridge, mut tickets) = staged(&plane).await;
            let mut held = BTreeMap::new();
            let t0 = Instant::now();
            let spread = bridge.models[0].draft().expect("the spread");
            faces(&bridge, &mut held, &mut tickets, plane.as_ref(), t0);
            assert!(plane.tick(0, (530, 550)));
            assert!(plane.tick(1, (300, 310)));
            faces(&bridge, &mut held, &mut tickets, plane.as_ref(), t0);
            assert_eq!(
                held[ACCOUNT].quote(&spread),
                None,
                "a spread's face is its preview"
            );

            let put = Draft::human(
                format!("option:{}", LEGS[0]).parse().unwrap(),
                px(510),
                px(510),
                Side::Buy,
            );
            bridge.models[0].stage(put).expect("the put stages");
            render(&bridge, tickets.get_mut(ACCOUNT).expect("the ticket")).await;
            let lone = bridge.models[0].draft().expect("the put");
            let asked = |held: &mut BTreeMap<_, _>, tickets: &mut BTreeMap<_, _>, i: u32| {
                faces(&bridge, held, tickets, plane.as_ref(), t0 + REQUOTE * i)
            };
            assert!(
                asked(&mut held, &mut tickets, 1).is_empty(),
                "the hold opens"
            );
            assert!(plane.tick(0, (540, 560)), "the contract's stream is held");
            assert_eq!(asked(&mut held, &mut tickets, 2), vec![ACCOUNT.to_string()]);
            let quote = held[ACCOUNT].quote(&lone).expect("a quote");
            assert_eq!(
                (quote.bid, quote.ask, quote.mid),
                (px(540), px(560), px(550))
            );
            assert_eq!(quote.ts, Some(plane.at()));
            plane.tick(1, (320, 330));
            assert!(
                asked(&mut held, &mut tickets, 3).is_empty(),
                "nothing it holds ticked"
            );
            assert_eq!(held[ACCOUNT].quote(&spread), None, "the hold is the put's");
        }

        /// A leg's tick with no ask, or crossed, shuts the spread's stream, by
        /// the hub's `priced` rule: no re-quote until it ticks two-sided
        /// again. A leg with no bid re-quotes at a 0.00 bid.
        #[tokio::test(flavor = "multi_thread")]
        async fn a_leg_with_no_ask_or_crossed_requotes_nothing() {
            let plane = Legs::quoting((500, 520), (300, 310));
            let (_dir, bridge, mut tickets) = staged(&plane).await;
            let mut held = BTreeMap::new();
            let t0 = Instant::now();
            let mut asked = |tickets: &mut BTreeMap<_, _>, i: u32| {
                faces(
                    &bridge,
                    &mut held,
                    tickets,
                    plane.as_ref(),
                    t0 + REQUOTE * i,
                )
                .len()
            };
            assert_eq!(asked(&mut tickets, 0), 0, "the hold opens");
            assert!(plane.tick(0, (530, 550)));
            assert!(plane.tick(1, (300, 310)));
            assert_eq!(asked(&mut tickets, 1), 1);
            let at = plane.at();
            assert!(plane.tick_at(1, (None, Some(310)), at));
            assert_eq!(asked(&mut tickets, 2), 1, "no bid, 0.00");
            assert!(plane.tick(1, (300, 310)));
            assert_eq!(asked(&mut tickets, 3), 1);
            for (step, sides) in [(4, (Some(300), None)), (6, (Some(320), Some(310)))] {
                assert!(plane.tick_at(1, sides, at));
                assert_eq!(asked(&mut tickets, step), 0, "{sides:?}");
                assert!(plane.tick(0, (540, 560)));
                assert_eq!(asked(&mut tickets, step), 0, "{sides:?} still unpriced");
                assert!(plane.tick(1, (300, 310)));
                assert_eq!(
                    asked(&mut tickets, step + 1),
                    1,
                    "{sides:?} two-sided again"
                );
            }
            assert_eq!(preview(&tickets).net.expect("a net").mid, px(245));
        }

        /// (c): a cleared or placed draft drops its spread's hold and nothing
        /// re-quotes.
        #[tokio::test(flavor = "multi_thread")]
        async fn a_cleared_or_placed_spread_stops_requoting() {
            for place in [false, true] {
                let plane = Legs::quoting((500, 520), (300, 310));
                let (_dir, bridge, mut tickets) = staged(&plane).await;
                let model = &bridge.models[0];
                let mut held = BTreeMap::new();
                let now = Instant::now();
                faces(&bridge, &mut held, &mut tickets, plane.as_ref(), now);
                assert_eq!(held.len(), 1);
                if place {
                    let _ = model.place(false).await;
                } else {
                    model.clear_draft(&Actor::Human).expect("cleared");
                }
                assert!(model.draft().is_none(), "place {place}");
                assert!(
                    plane.tick(0, (530, 550)),
                    "the hold is up until the next pass"
                );
                assert!(plane.tick(1, (300, 310)));
                let due = faces(&bridge, &mut held, &mut tickets, plane.as_ref(), now);
                assert!(due.is_empty() && held.is_empty(), "place {place}");
                assert!(
                    !plane.tick(0, (530, 550)),
                    "the upstream detached, place {place}"
                );
            }
        }

        /// A lone put tracking `track` staged over the spread, its render
        /// landed: its rev.
        async fn track_put(
            bridge: &TradingBridge,
            tickets: &mut BTreeMap<String, TicketState>,
            track: Track,
        ) -> Uuid {
            let mut put = Draft::human(
                format!("option:{}", LEGS[0]).parse().unwrap(),
                px(510),
                px(510),
                Side::Buy,
            );
            put.track = Some(track);
            let rev = bridge.models[0].stage(put).expect("the put stages");
            render(bridge, tickets.get_mut(ACCOUNT).expect("the ticket")).await;
            rev
        }

        fn held_words(held: &BTreeMap<String, DraftQuotes>, draft: &Draft) -> Option<String> {
            held[ACCOUNT].track(draft).expect("it tracks").held
        }

        /// A tracking lone draft is re-priced off its row on its ladder,
        /// keeps its rev, and its face is re-pushed.
        #[tokio::test(flavor = "multi_thread")]
        async fn a_tracking_draft_reprices_off_its_row_under_its_rev() {
            let plane = Legs::quoting((500, 520), (300, 310));
            let (_dir, bridge, mut tickets) = staged(&plane).await;
            let rev = track_put(&bridge, &mut tickets, Track::Mid).await;
            let mut held = BTreeMap::new();
            let t0 = Instant::now();
            assert_eq!(
                faces(&bridge, &mut held, &mut tickets, &plane, t0),
                vec![ACCOUNT.to_string()],
                "the hold opens with no quote"
            );
            let staged = bridge.models[0].draft().expect("the put");
            assert_eq!(held_words(&held, &staged).as_deref(), Some(NO_QUOTE));
            assert_eq!(held[ACCOUNT].ticks(&staged), ladder(&staged));

            assert!(plane.tick(0, (540, 561)));
            assert_eq!(
                faces(&bridge, &mut held, &mut tickets, &plane, t0 + REQUOTE),
                vec![ACCOUNT.to_string()]
            );
            let moved = bridge.models[0].draft().expect("the put");
            assert_eq!(
                (moved.price, moved.rev),
                (px(550), rev),
                "5.505 buys at 5.50"
            );
            assert_eq!(moved.track, Some(Track::Mid));
            assert_eq!(held_words(&held, &moved), None);
        }

        /// A relaunch restores the draft but no ticket state: it still holds
        /// in words with no quote, and its first row re-prices it.
        #[tokio::test(flavor = "multi_thread")]
        async fn a_relaunched_tracking_draft_reprices_with_no_ticket_state() {
            let plane = Legs::quoting((500, 520), (300, 310));
            let (_dir, bridge, mut tickets) = staged(&plane).await;
            track_put(&bridge, &mut tickets, Track::Mid).await;
            tickets.clear();
            let mut held = BTreeMap::new();
            let t0 = Instant::now();
            faces(&bridge, &mut held, &mut tickets, &plane, t0);
            let staged = bridge.models[0].draft().expect("the put");
            assert_eq!(held_words(&held, &staged).as_deref(), Some(NO_QUOTE));

            assert!(plane.tick(0, (540, 561)));
            faces(&bridge, &mut held, &mut tickets, &plane, t0 + REQUOTE);
            let moved = bridge.models[0].draft().expect("the put");
            assert_eq!((moved.price, held_words(&held, &moved)), (px(550), None));
        }

        /// Ten rows inside [`REQUOTE`] re-price once; the newest once more
        /// when the window passes.
        #[tokio::test(flavor = "multi_thread")]
        async fn a_burst_reprices_a_tracking_draft_once_per_requote() {
            let plane = Legs::quoting((500, 520), (300, 310));
            let (_dir, bridge, mut tickets) = staged(&plane).await;
            track_put(&bridge, &mut tickets, Track::Bid).await;
            let mut held = BTreeMap::new();
            let t0 = Instant::now();
            faces(&bridge, &mut held, &mut tickets, &plane, t0);
            let price = || bridge.models[0].draft().expect("the put").price;
            for i in 0..10 {
                assert!(plane.tick(0, (540 + 10 * i, 560 + 10 * i)));
                let at = t0 + REQUOTE + Duration::from_millis(20 * i as u64);
                faces(&bridge, &mut held, &mut tickets, &plane, at);
            }
            assert_eq!(price(), px(540), "the first row alone");
            faces(&bridge, &mut held, &mut tickets, &plane, t0 + REQUOTE * 2);
            assert_eq!(price(), px(630), "the newest");
        }

        /// A shut source holds the tracked price and the face says why; its
        /// next row resumes it.
        #[tokio::test(flavor = "multi_thread")]
        async fn a_shut_source_holds_the_tracked_price() {
            let plane = Legs::quoting((500, 520), (300, 310));
            let (_dir, bridge, mut tickets) = staged(&plane).await;
            track_put(&bridge, &mut tickets, Track::Mid).await;
            let mut held = BTreeMap::new();
            let t0 = Instant::now();
            faces(&bridge, &mut held, &mut tickets, &plane, t0);
            assert!(plane.tick(0, (540, 560)));
            faces(&bridge, &mut held, &mut tickets, &plane, t0 + REQUOTE);

            plane.shut();
            assert_eq!(
                faces(&bridge, &mut held, &mut tickets, &plane, t0 + REQUOTE * 2),
                vec![ACCOUNT.to_string()]
            );
            let draft = bridge.models[0].draft().expect("the put");
            assert_eq!(draft.price, px(550), "the price holds");
            assert_eq!(held_words(&held, &draft).as_deref(), Some(NO_QUOTE));

            assert!(plane.tick(0, (600, 620)));
            faces(&bridge, &mut held, &mut tickets, &plane, t0 + REQUOTE * 3);
            let draft = bridge.models[0].draft().expect("the put");
            assert_eq!((draft.price, held_words(&held, &draft)), (px(610), None));
        }

        /// A delayed row holds a live draft's price in words, the rule
        /// `rest_at_mid` applies to an indicative mid; a paper draft tracks
        /// it. A `spread:` row is delayed where a leg's is.
        #[tokio::test(flavor = "multi_thread")]
        async fn a_delayed_row_holds_a_live_draft_and_a_paper_one_tracks() {
            let delayed = Err("a live order does not track a delayed quote".to_string());
            let plane = Legs::quoting((500, 520), (300, 310));
            let (_dir, bridge, mut tickets) = staged(&plane).await;
            track_put(&bridge, &mut tickets, Track::Mid).await;
            let mut held = BTreeMap::new();
            let t0 = Instant::now();
            faces(&bridge, &mut held, &mut tickets, &plane, t0);
            plane.delayed.store(true, Ordering::SeqCst);
            assert!(plane.tick(0, (540, 560)));
            faces(&bridge, &mut held, &mut tickets, &plane, t0 + REQUOTE);
            assert_eq!(bridge.models[0].draft().expect("the put").price, px(550));
            assert_eq!(held[ACCOUNT].usable(true), delayed);

            let spread = Draft {
                track: Some(Track::Mid),
                ..vertical()
            };
            bridge.models[0].stage(spread).expect("the spread stages");
            faces(&bridge, &mut held, &mut tickets, &plane, t0 + REQUOTE * 2);
            plane.delayed.store(false, Ordering::SeqCst);
            assert!(plane.tick(0, (540, 560)));
            plane.delayed.store(true, Ordering::SeqCst);
            assert!(plane.tick(1, (300, 310)));
            faces(&bridge, &mut held, &mut tickets, &plane, t0 + REQUOTE * 3);
            assert_eq!(held[ACCOUNT].usable(true), delayed, "one leg delayed");
            assert!(held[ACCOUNT].usable(false).is_ok());
        }

        /// A tracking spread follows its `spread:` row on the net's ladder,
        /// under its rev.
        #[tokio::test(flavor = "multi_thread")]
        async fn a_tracking_spread_follows_its_spread_row() {
            let plane = Legs::quoting((500, 520), (300, 310));
            let (_dir, bridge, mut tickets) = staged(&plane).await;
            let mut spread = bridge.models[0].draft().expect("the spread");
            spread.track = Some(Track::Ask);
            let rev = bridge.models[0].stage(spread).expect("the spread stages");
            let mut held = BTreeMap::new();
            let t0 = Instant::now();
            faces(&bridge, &mut held, &mut tickets, &plane, t0);
            assert!(plane.tick(0, (530, 551)));
            assert!(plane.tick(1, (300, 310)));
            assert_eq!(
                faces(&bridge, &mut held, &mut tickets, &plane, t0 + REQUOTE),
                vec![ACCOUNT.to_string()]
            );
            let moved = bridge.models[0].draft().expect("the spread");
            assert_eq!(
                (moved.net.clone(), moved.rev),
                (Some(NetPrice::Debit(px(251))), rev),
                "the natural, 5.51 − 3.00"
            );
            assert_eq!(held_words(&held, &moved), None);
        }

        /// Re-prices re-ask the gate at most once per [`REEVALUATE`], never
        /// while a render is out.
        #[tokio::test(flavor = "multi_thread")]
        async fn reprices_reask_the_gate_at_most_once_per_reevaluate() {
            let plane = Legs::quoting((500, 520), (300, 310));
            let (_dir, bridge, mut tickets) = staged(&plane).await;
            track_put(&bridge, &mut tickets, Track::Mid).await;
            let mut held = BTreeMap::new();
            let t0 = Instant::now();
            let handle = Handle::current();
            let mut turn = |tickets: &mut BTreeMap<_, _>, at: Instant| {
                requote(
                    &bridge.models,
                    &mut held,
                    tickets,
                    plane.as_ref(),
                    &handle,
                    at,
                )
                .reask
            };
            let reasked = vec![ACCOUNT.to_string()];
            assert!(turn(&mut tickets, t0).is_empty(), "the hold opens");
            assert!(plane.tick(0, (540, 560)));
            assert_eq!(turn(&mut tickets, t0 + REQUOTE), reasked);
            assert!(plane.tick(0, (560, 580)));
            assert!(
                turn(&mut tickets, t0 + REQUOTE * 2).is_empty(),
                "inside 5 s"
            );

            let due = t0 + REQUOTE + REEVALUATE;
            assert!(plane.tick(0, (580, 600)));
            tickets.get_mut(ACCOUNT).expect("the ticket").in_flight = true;
            assert!(turn(&mut tickets, due).is_empty(), "a render is out");
            assert_eq!(bridge.models[0].draft().expect("the put").price, px(590));
            tickets.get_mut(ACCOUNT).expect("the ticket").in_flight = false;
            assert_eq!(turn(&mut tickets, due), reasked);
            assert!(
                turn(&mut tickets, due + REQUOTE).is_empty(),
                "nothing since"
            );
        }

        /// A placed or cleared tracking draft drops its hold: nothing
        /// re-prices or re-pushes.
        #[tokio::test(flavor = "multi_thread")]
        async fn a_placed_or_cleared_tracking_draft_stops() {
            for place in [false, true] {
                let plane = Legs::quoting((500, 520), (300, 310));
                let (_dir, bridge, mut tickets) = staged(&plane).await;
                track_put(&bridge, &mut tickets, Track::Mid).await;
                let model = &bridge.models[0];
                let mut held = BTreeMap::new();
                let t0 = Instant::now();
                faces(&bridge, &mut held, &mut tickets, &plane, t0);
                if place {
                    let _ = model.place(false).await;
                } else {
                    model.clear_draft(&Actor::Human).expect("cleared");
                }
                assert!(model.draft().is_none(), "place {place}");
                assert!(
                    plane.tick(0, (540, 560)),
                    "the hold is up until the next pass"
                );
                let due = faces(&bridge, &mut held, &mut tickets, &plane, t0 + REQUOTE);
                assert!(due.is_empty() && held.is_empty(), "place {place}");
            }
        }

        /// `controls.track` is the three anchors on a limit and a spread, the
        /// tracked one on, and none on a market.
        #[test]
        fn the_track_chips_are_a_limits_and_a_spreads() {
            let chips = |draft: &Draft| {
                serde_json::to_value(controls(draft, EquitySession::Regular).track).expect("json")
            };
            let mut limit = Draft::human(
                "equity:AAPL".parse().unwrap(),
                px(5000),
                px(5010),
                Side::Buy,
            );
            limit.track = Some(Track::Mid);
            let three = serde_json::json!([
                {"label": "Bid", "value": "bid", "on": false, "disabled": false},
                {"label": "Mid", "value": "mid", "on": true, "disabled": false},
                {"label": "Ask", "value": "ask", "on": false, "disabled": false},
            ]);
            assert_eq!(chips(&limit), three);

            let mut spread = limit.clone();
            spread.legs = vertical().legs;
            spread.inferred.exec = Exec::Mkt;
            assert_eq!(chips(&spread), three, "a spread whatever its entry word");

            let mut market = limit;
            market.inferred.exec = Exec::Mkt;
            assert_eq!(chips(&market), serde_json::json!([]));
        }
    }
}
