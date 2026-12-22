//! Park and `seated` (decision 10). Before a trading root drops,
//! [`Lanes::park`] refuses every row ask `409 parked`, waits for each lane's
//! asks in flight, then sends each lane with a row the `park` call
//! (`{deadline_ms}`, with `automation: "<desk>/<name>"` on a plugin lane),
//! all within one deadline ([`DEADLINE`], 30 s). A lane still mid-ask or
//! unanswered at the deadline, or whose call timed out, is closed: each of
//! its asks in flight is cut, answered `409 parked`, so none holds the old
//! root; its row is neither held nor disarmed, and its program keeps
//! running. The park is sent from tasks and waited on by [`Parking::wait`],
//! on the boot's flight, never on the kernel's loop.
//!
//! Once a root is seated, [`Lanes::reseated`] tells each lane with a row
//! that runs `seated` (`Seated`, with `strategy` on a plugin lane), a lane
//! closed at a deadline included; an armed child's hello answer carries its
//! `seated` too ([`Lanes::child`]). `Seated.open` names each decision a lane
//! journaled whose intents it has not all placed, with what it placed and
//! what not: a decision a park cut is placed whole under its id (a re-sent
//! intent is answered by the actor's replay guard) or decided anew, never
//! left half-placed unsaid. Each is told until a lane answers a `seated`
//! naming it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Map, Value};
use taji_brokerage::DataProduct;
use taji_host::{Asked, Process};
use taji_plugin::Refusal;
use taji_trading::TradingRoot;
use taji_trading::strategy::{Mark, Side};
use tokio::runtime::Handle;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use uuid::Uuid;

use super::lane::{self, Lanes};
use super::lines::{Caps, Orders};
use super::registry::{self, FAILED, Key, Runner};
use crate::wire::to_wire;

/// The longest a park may take, every lane together: one turn, the most a
/// turn may take.
pub const DEADLINE: Duration = Duration::from_secs(30);

/// Decisions kept open per row, the oldest let go past it.
const OPEN: usize = 64;

/// A lane's way to the program on it: a call's answer, `None` where nothing
/// runs on it now, so no call starts one.
pub type Call =
    Arc<dyn Fn(&str, Value) -> BoxFuture<'static, Option<Result<Value, Refusal>>> + Send + Sync>;

/// A plugin lane's [`Call`], by its plugin's id.
pub type Reach = Arc<dyn Fn(&str) -> Option<Call> + Send + Sync>;

/// `process`'s calls, sent only while it runs.
#[must_use]
pub fn call(process: Process) -> Call {
    Arc::new(move |kind, body| {
        let (process, kind) = (process.clone(), kind.to_owned());
        Box::pin(async move {
            if !process.up() {
                return None;
            }
            Some(process.call(&kind, body).await)
        })
    })
}

/// What the lanes keep for parks and `seated`.
pub struct Park {
    /// Parks begun; an ask is cut only by a later park's close.
    parks: u64,
    /// Asks in flight, by seat.
    flying: BTreeMap<String, usize>,
    /// Told each time an ask in flight ends.
    landed: Arc<watch::Sender<u64>>,
    /// Each seat closed at a deadline, with the park that closed it.
    closed: Arc<watch::Sender<BTreeMap<String, u64>>>,
    /// Each seat's decisions not yet all placed, by id.
    open: BTreeMap<String, BTreeMap<String, Open>>,
    /// Decisions recorded: what orders them.
    decided: u64,
    /// Where each seat's feed resumes, as its last `seated` read it.
    through: BTreeMap<String, Mark>,
    /// Each armed child's lane, by seat.
    children: BTreeMap<String, Call>,
    reach: Option<Reach>,
}

impl Default for Park {
    fn default() -> Self {
        Self {
            parks: 0,
            flying: BTreeMap::new(),
            landed: Arc::new(watch::Sender::new(0)),
            closed: Arc::new(watch::Sender::new(BTreeMap::new())),
            open: BTreeMap::new(),
            decided: 0,
            through: BTreeMap::new(),
            children: BTreeMap::new(),
            reach: None,
        }
    }
}

/// A decision its lane journaled and has not all placed.
struct Open {
    n: u64,
    intents: Vec<Uuid>,
    placed: BTreeSet<Uuid>,
}

/// The lanes a park asked, each waited on until its deadline by
/// [`Self::wait`].
#[derive(Default)]
pub struct Parking {
    lanes: Vec<Parked>,
}

struct Parked {
    seat: String,
    /// `true` once its asks ended and it answered its `park`.
    task: JoinHandle<bool>,
    until: tokio::time::Instant,
    /// The park that asked it, and where it closes it.
    parks: u64,
    closed: Arc<watch::Sender<BTreeMap<String, u64>>>,
}

impl Parking {
    /// `other`'s lanes waited on too.
    pub fn add(&mut self, other: Self) {
        self.lanes.extend(other.lanes);
    }

    /// Each lane parked, or closed at its deadline: the seats closed.
    pub async fn wait(self) -> Vec<String> {
        let mut closed = Vec::new();
        for mut lane in self.lanes {
            let parked = match tokio::time::timeout_at(lane.until, &mut lane.task).await {
                Ok(parked) => parked.unwrap_or(true),
                Err(_) => {
                    lane.task.abort();
                    false
                }
            };
            if !parked {
                log::warn!(
                    "strategies: {} did not park by its deadline: its sends are closed",
                    lane.seat
                );
                (lane.closed).send_modify(|closed| {
                    closed.insert(lane.seat.clone(), lane.parks);
                });
                closed.push(lane.seat);
            }
        }
        closed
    }
}

/// An ask in flight on a seat's lane ([`Lanes::flight`]).
pub(super) struct Flight {
    lanes: Lanes,
    seat: String,
    /// Parks begun before it.
    born: u64,
    closed: watch::Receiver<BTreeMap<String, u64>>,
    /// A `decide`'s id and intents.
    decides: Option<(String, Vec<Uuid>)>,
    /// A `place`'s decision and intent.
    places: Option<(String, Uuid)>,
}

impl Flight {
    /// `ask`, cut `409 parked` once a park closes its seat, its decision or
    /// place kept for `seated`.
    pub(super) fn fly(self, ask: Asked) -> Asked {
        Box::pin(async move {
            let mut closed = self.closed.clone();
            let (seat, born) = (self.seat.clone(), self.born);
            let cut = async move {
                let closing =
                    closed.wait_for(|closed| closed.get(&seat).is_some_and(|n| *n > born));
                if closing.await.is_err() {
                    std::future::pending::<()>().await;
                }
            };
            let (answer, cut) = tokio::select! {
                answer = ask => (answer, false),
                () = cut => (Err(closed_refusal()), true),
            };
            if answer.is_ok() || cut {
                self.record(answer.is_ok());
            }
            answer
        })
    }

    /// A decision answered or cut (the journal may hold it), a place answered.
    fn record(&self, answered: bool) {
        let mut seated = self.lanes.seated();
        let park = &mut seated.park;
        if let Some((id, intents)) = &self.decides {
            park.decided += 1;
            let n = park.decided;
            let open = park.open.entry(self.seat.clone()).or_default();
            open.entry(id.clone()).or_insert_with(|| Open {
                n,
                intents: intents.clone(),
                placed: BTreeSet::new(),
            });
            if open.len() > OPEN
                && let Some(oldest) = (open.iter())
                    .min_by_key(|(_, o)| o.n)
                    .map(|(id, _)| id.clone())
            {
                open.remove(&oldest);
            }
        }
        if let (true, Some((decision, intent))) = (answered, &self.places)
            && let Some(open) = park.open.get_mut(&self.seat)
            && let Some(decided) = open.get_mut(decision)
        {
            decided.placed.insert(*intent);
            if decided.intents.iter().all(|i| decided.placed.contains(i)) {
                open.remove(decision);
            }
        }
    }
}

impl Drop for Flight {
    fn drop(&mut self) {
        let mut seated = self.lanes.seated();
        if let Some(n) = seated.park.flying.get_mut(&self.seat) {
            *n = n.saturating_sub(1);
        }
        seated.park.landed.send_modify(|n| *n += 1);
    }
}

impl Lanes {
    /// How each plugin lane is reached, by its plugin's id.
    pub fn reach(&self, reach: Reach) {
        self.seated().park.reach = Some(reach);
    }

    /// Armed child `key`'s lane, reached through `call`.
    pub fn hear(&self, key: &Key, call: Call) {
        self.seated().park.children.insert(key.seat(), call);
    }

    /// Armed child `key`'s lane let go, as its child ends: its lane holds
    /// these lanes, so neither goes until then.
    pub fn unhear(&self, key: &Key) {
        self.seated().park.children.remove(&key.seat());
    }

    /// Every row ask refused `409 parked` from now to the next seat; each
    /// lane with a row asked to park once its asks in flight end, from
    /// tasks on `tokio`, all within `deadline` from now.
    pub fn park(&self, tokio: &Handle, deadline: Duration) -> Parking {
        let until = tokio::time::Instant::now() + deadline;
        let mut seated = self.seated();
        seated.root = None;
        seated.park.parks += 1;
        let (parks, closed) = (seated.park.parks, seated.park.closed.clone());
        let lanes: Vec<_> = (seated.rows.iter())
            .map(|(seat, row)| {
                let call = seated.park.call(seat, row.runner);
                let body = on_lane(
                    seat,
                    row.runner,
                    to_wire(Parks {
                        deadline_ms: u64::try_from(deadline.as_millis()).unwrap_or(u64::MAX),
                    }),
                );
                (seat.clone(), call, body)
            })
            .collect();
        let landed = seated.park.landed.subscribe();
        drop(seated);
        let lanes = (lanes.into_iter())
            .map(|(seat, call, body)| {
                let (me, landed, on) = (self.clone(), landed.clone(), seat.clone());
                let task = tokio.spawn(async move {
                    me.landed(&on, landed).await;
                    let Some(call) = call else { return true };
                    match call("park", body).await {
                        // Its call ran out unanswered: it did not park.
                        Some(Err(r)) => r.status != 504,
                        _ => true,
                    }
                });
                Parked {
                    seat,
                    task,
                    until,
                    parks,
                    closed: closed.clone(),
                }
            })
            .collect();
        Parking { lanes }
    }

    /// Once `seat`'s asks in flight have ended.
    async fn landed(&self, seat: &str, mut landed: watch::Receiver<u64>) {
        loop {
            landed.borrow_and_update();
            if self.seated().park.flying.get(seat).copied().unwrap_or(0) == 0 {
                return;
            }
            if landed.changed().await.is_err() {
                return;
            }
        }
    }

    /// The seated root told to each lane with a row that runs, as `seated`,
    /// from tasks on `tokio`; nothing with no root seated.
    pub fn reseated(&self, tokio: &Handle) {
        let seated = self.seated();
        let Some(root) = seated.root.clone() else {
            return;
        };
        let lanes: Vec<_> = (seated.rows.iter())
            .filter_map(|(seat, row)| {
                let call = seated.park.call(seat, row.runner)?;
                Some((seat.clone(), row.runner, row.armed.clone(), call))
            })
            .collect();
        drop(seated);
        for (seat, runner, armed, call) in lanes {
            let (me, root) = (self.clone(), root.clone());
            tokio.spawn(async move {
                if let Some(armed) = &armed
                    && let Some(through) = lane::through(&root, armed).await
                {
                    me.seated().park.through.insert(seat.clone(), through);
                }
                let Some((body, told)) = me.told(&seat) else {
                    return;
                };
                if let Some(Ok(_)) = call("seated", on_lane(&seat, runner, body)).await {
                    let mut seated = me.seated();
                    if let Some(open) = seated.park.open.get_mut(&seat) {
                        open.retain(|id, _| !told.contains(id));
                    }
                }
            });
        }
    }

    /// Armed child `key`'s hello answer: its `seated`.
    pub(super) fn greeter(
        &self,
        key: &Key,
    ) -> impl Fn() -> Map<String, Value> + Send + Sync + 'static {
        let (me, seat) = (self.clone(), key.seat());
        move || {
            let mut greeting = Map::new();
            if let Some((seated, _)) = me.told(&seat) {
                greeting.insert("seated".into(), seated);
            }
            greeting
        }
    }

    /// `seat`'s `Seated` now, and the decisions it names open.
    fn told(&self, seat: &str) -> Option<(Value, Vec<String>)> {
        let seated = self.seated();
        let row = seated.rows.get(seat)?;
        let through = seated
            .park
            .through
            .get(seat)
            .copied()
            .unwrap_or(Mark::START);
        let mut open: Vec<_> = (seated.park.open.get(seat).into_iter().flatten()).collect();
        open.sort_by_key(|(_, decided)| decided.n);
        let told = open.iter().map(|(id, _)| (*id).clone()).collect();
        let open = (open.into_iter())
            .map(|(id, decided)| {
                let (placed, unplaced): (Vec<Uuid>, Vec<Uuid>) =
                    (decided.intents.iter().copied()).partition(|i| decided.placed.contains(i));
                OpenDecision {
                    decision: id.clone(),
                    placed,
                    unplaced,
                }
            })
            .collect();
        let said = said(seat, row, seated.root.as_ref(), through, open);
        Some((to_wire(said), told))
    }

    /// An ask of `kind` with `body` on `seat`'s lane, counted in flight
    /// until it ends.
    pub(super) fn flight(&self, seat: &str, kind: &str, body: &Value) -> Flight {
        let mut seated = self.seated();
        *seated.park.flying.entry(seat.to_owned()).or_default() += 1;
        let decides = (kind == "decide")
            .then(|| {
                let id = body["id"].as_str()?.to_owned();
                let intents = serde_json::from_value(body["intents"].clone()).ok()?;
                Some((id, intents))
            })
            .flatten();
        let places = (kind == "place")
            .then(|| {
                let decision = body["decision"].as_str()?.to_owned();
                let intent = serde_json::from_value(body["intent"].clone()).ok()?;
                Some((decision, intent))
            })
            .flatten();
        Flight {
            lanes: self.clone(),
            seat: seat.to_owned(),
            born: seated.park.parks,
            closed: seated.park.closed.subscribe(),
            decides,
            places,
        }
    }
}

impl Park {
    /// The lane `seat`'s row runs on, where it is reached.
    fn call(&self, seat: &str, runner: Runner) -> Option<Call> {
        match runner {
            Runner::Child => self.children.get(seat).cloned(),
            Runner::Process => {
                let plugin = seat.split('/').nth(1)?;
                (self.reach.as_ref()?)(plugin)
            }
        }
    }
}

/// `body` for `seat`'s lane: on a plugin lane, naming its row.
fn on_lane(seat: &str, runner: Runner, mut body: Value) -> Value {
    if runner == Runner::Process
        && let Some((desk, rest)) = seat.split_once('/')
        && let Some((_, name)) = rest.split_once('/')
    {
        body["automation"] = format!("{desk}/{name}").into();
    }
    body
}

/// A `park` call: answered once the lane's asks in flight have ended.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "Park")]
pub(super) struct Parks {
    /// How long every lane together has to park.
    deadline_ms: u64,
}

/// What a lane is told of its row once a trading root is seated: a `seated`
/// call, and `seated` in the answer to an armed child's hello.
#[derive(Serialize, JsonSchema)]
pub(super) struct Seated {
    /// `seat:<desk>/<plugin>/<name>`.
    key: String,
    desk: String,
    name: String,
    /// The account's handle.
    account: String,
    side: registry::Side,
    /// Whether the row trades now; `why` says why not.
    bound: bool,
    why: Option<String>,
    orders: Orders,
    /// The data products it may read.
    reads: Vec<DataProduct>,
    caps: Caps,
    /// Where the row's facts stood at this seat.
    through: Mark,
    /// Each decision journaled and not all placed: place the rest under its id, or decide anew.
    open: Vec<OpenDecision>,
}

/// A decision whose intents are not all placed.
#[derive(Serialize, JsonSchema)]
struct OpenDecision {
    decision: String,
    placed: Vec<Uuid>,
    unplaced: Vec<Uuid>,
}

/// `seat`'s [`Seated`] over `root`.
fn said(
    seat: &str,
    row: &lane::Row,
    root: Option<&Arc<TradingRoot>>,
    through: Mark,
    open: Vec<OpenDecision>,
) -> Seated {
    let armed = &row.armed_as;
    let mut parts = seat.splitn(3, '/').map(str::to_owned);
    let (desk, _, name) = (parts.next(), parts.next(), parts.next());
    let why = if row.live {
        Some(format!("{seat} was armed live: no live row trades yet"))
    } else if row.armed.is_none() {
        Some(format!("held: {}", row.held.unwrap_or(FAILED)))
    } else {
        match root {
            None => Some("no trading root is seated".to_owned()),
            Some(root) if root.arm(&armed.account).is_none() => {
                Some(format!("{} is not bound", armed.account))
            }
            Some(_) => None,
        }
    };
    let gate = &armed.gate;
    let on = format!("{}/", armed.account);
    Seated {
        key: format!("seat:{seat}"),
        desk: desk.unwrap_or_default(),
        name: name.unwrap_or_default(),
        account: armed.account.clone(),
        side: match armed.side {
            Side::Paper => registry::Side::Paper,
            Side::Sim => registry::Side::Sim,
            Side::Live => registry::Side::Live,
        },
        bound: why.is_none(),
        why,
        orders: Orders {
            classes: (armed.orders.classes.iter())
                .map(|c| c.wire().to_owned())
                .collect(),
            kinds: armed.orders.kinds.iter().copied().collect(),
            reprice: armed.orders.reprice,
        },
        reads: armed.reads.clone(),
        caps: Caps {
            notional_cap: gate.notional_cap,
            max_contracts: gate.max_contracts,
            max_future_contracts: gate.max_future_contracts,
            max_intents_per_minute: gate.max_intents_per_minute,
            max_ref_price_age_ms: gate.max_ref_price_age_ms,
            position_limits: (gate.position_limits.iter())
                .map(|(key, limit)| (key.strip_prefix(&on).unwrap_or(key).to_owned(), *limit))
                .collect(),
        },
        through,
        open,
    }
}

/// An ask cut by its lane's close.
fn closed_refusal() -> Refusal {
    let mut parked = lane::parked();
    parked.reason =
        "its lane was closed at the park's deadline: ask again once it is seated".into();
    parked
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::time::Duration;

    use rust_decimal::Decimal;
    use serde_json::{Value, json};
    use taji_brokerage::intent::{Exec, Instrument, OrderKind, Side as Way, Tif};
    use taji_brokerage::{EquitySession, InstrumentClass};
    use taji_plugin::Refusal;
    use taji_types::testing::HANG;

    use super::{Call, DEADLINE};
    use crate::strategies::lane::{Lane, Lanes};
    use crate::strategies::lines::Proposal;
    use crate::strategies::registry::{self, Key, Runner, Side};
    use crate::strategies::{Strategies, contract};
    use crate::trading::automated::{Desk, plugin, row};
    use crate::trading::{TradingState, Wake};

    /// A lane that runs: each call heard on `heard`, answered `null`, but
    /// one of kind `hung`, never answered.
    pub(crate) fn lane(heard: Sender<(String, Value)>, hung: Option<&'static str>) -> Call {
        Arc::new(move |kind, body| {
            let _ = heard.send((kind.to_owned(), body));
            let hangs = hung == Some(kind);
            Box::pin(async move {
                if hangs {
                    std::future::pending::<()>().await;
                }
                Some(Ok(Value::Null))
            })
        })
    }

    /// The body of the next call of `kind` heard, past any other; `None`
    /// when none comes.
    pub(crate) fn heard(calls: &Receiver<(String, Value)>, kind: &str) -> Option<Value> {
        let until = std::time::Instant::now() + HANG;
        loop {
            let left = until.saturating_duration_since(std::time::Instant::now());
            let (said, body) = calls.recv_timeout(left).ok()?;
            if said == kind {
                contract::told(&json!({"id": 1, kind: body}));
                return Some(body);
            }
        }
    }

    /// `echo`'s `name` armed on `desk`'s account, run by `runner`, its row
    /// listing `symbol` alone.
    pub(crate) fn armed(desk: &Desk, name: &str, symbol: &str, runner: Runner) -> Key {
        let key = Key::new("desk", "echo", name).expect("a valid key");
        registry::propose(&key.dir(desk.path()), None, &json!({})).expect("proposed");
        let mut armed = row(&desk.account, name, Side::Sim);
        armed.runner = runner;
        armed.gate.position_limits = [(format!("{}/{symbol}", desk.account), Decimal::TEN)].into();
        registry::commit(desk.path(), Some(&desk.vault), armed).expect("armed");
        key
    }

    /// The registry as `desk` holds it, `echo`'s lane reached through `call`.
    pub(crate) fn strategies(desk: &Desk, call: Call) -> Strategies {
        let strategies =
            Strategies::over(desk.path(), Some(&desk.vault), Arc::new(|_| Some(plugin())));
        strategies
            .lanes()
            .reach(Arc::new(move |id| (id == "echo").then(|| call.clone())));
        strategies
    }

    /// `desk`'s trading state seated over its rows, and their lanes.
    fn seated(desk: &Desk, call: Call) -> ((TradingState, Receiver<Wake>), Lanes) {
        let strategies = strategies(desk, call);
        let lanes = strategies.lanes().clone();
        (desk.seated(strategies), lanes)
    }

    fn ask(
        desk: &Desk,
        lanes: &Lanes,
        lane: &Lane,
        kind: &str,
        body: Value,
    ) -> Result<Value, Refusal> {
        desk.rt.block_on(lanes.ask(lane, kind, body))
    }

    fn words(answer: &Result<Value, Refusal>) -> Option<(u16, &str)> {
        answer.as_ref().err().map(|r| (r.status, r.error.as_str()))
    }

    fn echo() -> Lane {
        Lane::Plugin("echo".into())
    }

    fn on_row(strategy: &str, mut body: Value) -> Value {
        body["automation"] = strategy.into();
        body
    }

    fn intent() -> uuid::Uuid {
        taji_types::ids::mint("intent")
    }

    /// A one-share limit buy of `symbol` at 100, quoted 99 to 100 on
    /// `state`'s hub, which ranks its own quote provider.
    fn buy(state: &TradingState, symbol: &str) -> Value {
        let root = &state.bridge.as_ref().expect("a root").root;
        let _vendors = crate::wire::fixture::composed();
        let quotes = taji_brokerage::ProviderId::from_wire(taji_alpaca::source::FACTS.id)
            .expect("alpaca, composed");
        taji_trading::hub::fake::want(root.hub(), vec![quotes]);
        let book = (Decimal::new(99, 0), Decimal::ONE_HUNDRED);
        taji_trading::hub::fake::quote_at(root.hub(), symbol, book, None, root.now());
        let kind = OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: symbol.into(),
            },
            side: Way::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Limit(Decimal::ONE_HUNDRED)),
            exits: Vec::new(),
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        serde_json::to_value(kind).expect("an order")
    }

    /// From a park on, every send of the lane's row is refused `parked`;
    /// its lane is sent the `park` call, naming its row and the deadline.
    #[test]
    fn a_send_after_a_park_is_refused() {
        let desk = Desk::new();
        armed(&desk, "buyer", "SPY", Runner::Process);
        let (tx, calls) = channel();
        let ((state, _rx), lanes) = seated(&desk, lane(tx, None));
        let order = buy(&state, "SPY");
        let facts = on_row("desk/buyer", json!({}));
        assert!(ask(&desk, &lanes, &echo(), "facts", facts.clone()).is_ok());

        let parking = lanes.park(desk.tokio(), DEADLINE);
        let id = intent();
        let decide = json!({"id": "open", "intents": [id], "decision": "buy", "detail": {}});
        let place = json!({"decision": "open", "intent": id, "order": order});
        for (kind, body) in [("facts", facts), ("decide", decide), ("place", place)] {
            let refused = ask(&desk, &lanes, &echo(), kind, on_row("desk/buyer", body));
            assert_eq!(
                words(&refused),
                Some((409, "parked")),
                "{kind}: {refused:?}"
            );
        }
        assert_eq!(desk.rt.block_on(parking.wait()), Vec::<String>::new());
        let park = heard(&calls, "park");
        assert_eq!(
            park,
            Some(json!({"deadline_ms": 30_000, "automation": "desk/buyer"}))
        );
    }

    /// A decision of two intents with one placed when the root drops is
    /// told in the next `seated` with what was placed and what not, and its
    /// other intent is placed under it on the new root.
    #[test]
    fn a_cut_decision_is_reported_in_seated() {
        let desk = Desk::new();
        armed(&desk, "pair", "SPY", Runner::Process);
        let (tx, calls) = channel();
        let ((mut state, rx), lanes) = seated(&desk, lane(tx, None));
        assert!(heard(&calls, "seated").is_some(), "seated at the boot");
        let (one, two) = (intent(), intent());
        let decide = json!({"id": "both", "intents": [one, two], "decision": "buy", "detail": {}});
        ask(
            &desk,
            &lanes,
            &echo(),
            "decide",
            on_row("desk/pair", decide),
        )
        .expect("decided");
        let place = |state: &TradingState, id| {
            let place = json!({"decision": "both", "intent": id, "order": buy(state, "SPY")});
            ask(&desk, &lanes, &echo(), "place", on_row("desk/pair", place))
        };
        place(&state, one).expect("the first placed");

        state.reseat_at(desk.path(), desk.tokio());
        state.land_at(&rx, desk.path(), desk.tokio());
        assert!(heard(&calls, "park").is_some(), "no park sent");
        let seated = heard(&calls, "seated");
        let seated = seated.expect("no seated told");
        let open = json!([{"decision": "both", "placed": [one], "unplaced": [two]}]);
        assert_eq!(seated["open"], open, "{seated}");
        assert_eq!(seated["automation"], "desk/pair", "{seated}");
        assert_eq!(seated["bound"], true, "{seated}");
        assert_eq!(seated["key"], "seat:desk/echo/pair", "{seated}");
        assert!(seated["through"]["n"].as_u64() > Some(0), "{seated}");
        place(&state, two).expect("the rest placed under the same decision");
    }

    /// An armed child's lane that never answers its park, with an ask in
    /// flight, is closed at the deadline: the ask is cut `parked`, letting go
    /// of what it held; its row stays in force, unheld, and its lane is told
    /// `seated` once a root is seated again, and trades.
    #[test]
    fn a_hung_lane_is_closed_at_the_deadline() {
        let desk = Desk::new();
        let key = armed(&desk, "kid", "SPY", Runner::Child);
        let (tx, calls) = channel();
        let ((state, _rx), lanes) = seated(&desk, lane(tx.clone(), None));
        lanes.hear(&key, lane(tx, Some("park")));
        let root = state.bridge.as_ref().expect("a root").root.clone();

        let held = Arc::new(());
        let holding = held.clone();
        let flight = lanes.flight(&key.seat(), "sight", &json!({}));
        let hung = desk.rt.spawn(flight.fly(Box::pin(async move {
            let _holding = holding;
            std::future::pending::<Result<Value, Refusal>>().await
        })));

        let closed = desk
            .rt
            .block_on(lanes.park(desk.tokio(), Duration::from_millis(200)).wait());
        assert_eq!(closed, [key.seat()]);
        let cut = desk
            .rt
            .block_on(async { tokio::time::timeout(HANG, hung).await });
        let cut = cut.expect("cut").expect("its task");
        assert_eq!(words(&cut), Some((409, "parked")), "{cut:?}");
        assert_eq!(Arc::strong_count(&held), 1, "the cut ask let go");
        let row = lanes
            .seated()
            .rows
            .get(&key.seat())
            .map(|row| (row.armed.is_some(), row.held));
        assert_eq!(row, Some((true, None)), "closed is not held");

        lanes.seat(Some(root));
        lanes.reseated(desk.tokio());
        assert!(
            heard(&calls, "seated").is_some(),
            "the closed lane is seated again"
        );
        let facts = ask(&desk, &lanes, &Lane::Child(key), "facts", json!({}));
        assert!(facts.is_ok(), "{facts:?}");
    }

    /// `buyer`'s `seated`, armed listing SPY, handed back as a `propose`
    /// body: the proposal it reads as, and that proposal as JSON.
    fn proposed_from_seated() -> (Proposal, Value) {
        let desk = Desk::new();
        let key = armed(&desk, "buyer", "SPY", Runner::Process);
        let (tx, _calls) = channel();
        let ((_state, _rx), lanes) = seated(&desk, lane(tx, None));
        let (seated, _) = lanes.told(&key.seat()).expect("its seated");
        let body = json!({
            "desk": seated["desk"], "name": seated["name"], "account": seated["account"],
            "runner": "process", "params": {}, "caps": seated["caps"], "capital_usd": "500",
            "reads": seated["reads"], "orders": seated["orders"], "says": "",
        });
        let proposal: Proposal = serde_json::from_value(body).expect("a propose body");
        let json = serde_json::to_value(&proposal).expect("a proposal");
        (proposal, json)
    }

    /// `seated`'s orders and reads are `propose`'s words: a program hands
    /// back what it was told.
    #[test]
    fn seated_orders_and_reads_are_proposes_words() {
        let (proposal, json) = proposed_from_seated();
        let orders = json!({"classes": ["equity"], "kinds": ["limit"], "reprice": true});
        assert_eq!(json["orders"], orders, "{json}");
        assert_eq!(json["reads"], json!(["bars"]), "{json}");
        let declared = proposal.declared().expect("its classes are words");
        assert_eq!(declared.classes, [InstrumentClass::Equity].into());
    }

    /// `seated`'s position limits are keyed by underlying, as `propose`'s
    /// are, and read back as the gate's own.
    #[test]
    fn seated_position_limits_are_keyed_as_propose_keys_them() {
        let (proposal, json) = proposed_from_seated();
        let limits = json!({"SPY": Decimal::TEN});
        assert_eq!(json["caps"]["position_limits"], limits, "{json}");
        let gate = proposal.gate().expect("its gate");
        let keyed = format!("{}/SPY", proposal.account);
        assert_eq!(gate.position_limits, [(keyed, Decimal::TEN)].into());
    }

    /// The kernel's quit parks every lane with a row before its plugins stop.
    #[test]
    fn a_quit_parks_every_lane() {
        let desk = Desk::new();
        armed(&desk, "buyer", "SPY", Runner::Process);
        let kid = armed(&desk, "kid", "QQQ", Runner::Child);
        let (tx, calls) = channel();
        let ((mut state, _rx), lanes) = seated(&desk, lane(tx.clone(), None));
        let (child, kids) = channel();
        lanes.hear(&kid, lane(child, None));

        let parking = state.quit(desk.tokio());
        assert_eq!(desk.rt.block_on(parking.wait()), Vec::<String>::new());
        let park = heard(&calls, "park").map(|park| park["automation"].clone());
        assert_eq!(park, Some(json!("desk/buyer")));
        assert_eq!(heard(&kids, "park"), Some(json!({"deadline_ms": 30_000})));
        let facts = ask(
            &desk,
            &lanes,
            &echo(),
            "facts",
            on_row("desk/buyer", json!({})),
        );
        assert_eq!(words(&facts), Some((409, "parked")));
    }
}
