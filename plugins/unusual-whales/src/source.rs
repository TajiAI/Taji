//! Unusual Whales' reads, each answered through [`Source::read`] off the
//! linked token's `Login` and never stored (`stores_none`): an underlying's
//! option prints of the latest trading day ([`OptionPrint`] rows), and live
//! off the socket ([`UwStream`], [`Source::open_ticks`]), its chain
//! ([`ChainRow`]s in the hub's `Chain` body) and its daily implied volatility
//! (`statistics` `iv`, `call_volume`, `put_volume`, `call_oi` and `put_oi` rows).
//! An index's weeklies list under a second root
//! (`SPXW` beside `SPX`), so its tape and chain are both roots' union. The
//! kernel classes each print's side and computes premium, exposure and IV
//! rank; nothing here does.

use std::collections::{BTreeSet, HashSet, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};

use chrono::NaiveDate;
use serde_json::{Value, json};
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::chain::ChainRow;
use taji_plugin::vendor::brokerage::data_request::{CostClass, ProviderCap};
use taji_plugin::vendor::brokerage::egress::Login;
use taji_plugin::vendor::brokerage::queue::Spend;
use taji_plugin::vendor::brokerage::read::OptionPrint;
use taji_plugin::vendor::brokerage::reference::{self, Stat, knowable};
use taji_plugin::vendor::brokerage::traits::HistoricalData;
use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};
use taji_plugin::vendor::types::px;
use taji_plugin::vendor::{
    CHECK_TIMEOUT, Facts, KeyVerdict, Plan, Rows, Seated, Source, Span, TickAsk, TickEvent, TickTx,
    Unit, VendorError, chain, read, ticks,
};
use tokio::sync::broadcast;

use crate::live::{Heard, UwStream};
use crate::{Client, UwError, timestamp_ns};

const NS: i64 = 1_000_000_000;

pub const READS: &[(InstrumentClass, DataProduct, Span)] = &[
    (
        InstrumentClass::Option,
        DataProduct::OptionFlow,
        Span::History,
    ),
    (InstrumentClass::Option, DataProduct::OptionFlow, Span::Live),
    (InstrumentClass::Option, DataProduct::Chains, Span::History),
    (
        InstrumentClass::Equity,
        DataProduct::Statistics,
        Span::History,
    ),
];

const FILLS: &[(InstrumentClass, DataProduct, &[&str])] = &[
    (
        InstrumentClass::Option,
        DataProduct::OptionFlow,
        &["size", "bid", "ask", "exchange", "conditions"],
    ),
    (
        InstrumentClass::Option,
        DataProduct::Chains,
        &[
            "bid",
            "ask",
            "last",
            "volume",
            "open_interest",
            "iv",
            "delta",
            "gamma",
            "theta",
            "vega",
            "rho",
        ],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Statistics,
        &["iv", "call_volume", "put_volume", "call_oi", "put_oi"],
    ),
];

static CAP: ProviderCap = ProviderCap {
    // Option flow, chains and IV alone, no bars (`plugins/unusual-whales/README.md`).
    classes: &[],
    intervals: &[],
    first: &[],
    narrowed: &[],
    depth: &[],
    adjustments: &[],
    volumeless: &[],
    cost: CostClass::Free,
    // No per-minute cap: UW limits requests in flight (`IN_FLIGHT`) and a day's count.
    rate_per_min: 0,
    native: &[],
    clip_s: &[],
    basisless: false,
    forms_day: false,
};

/// What Unusual Whales declares: three reads and live option flow, none kept (its terms: "delete
/// any stored or cached Data" once a subscription ends, which Taji cannot
/// see), on a gate of the requests UW holds in flight per account.
pub static FACTS: Facts = Facts {
    id: crate::ID,
    seat: taji_plugin::vendor::Seat::Key { anew: false },
    reads: READS,
    fills: FILLS,
    permits: crate::IN_FLIGHT,
    stores_none: true,
    rows,
    bars_cap: Some(&CAP),
    offer: Some(&crate::offer::OFFER),
    ..Facts::NONE
};

/// A `statistics` body's rows, as [`iv_rows`] and [`volume_rows`] wrote them:
/// each a figure of the body's `symbol`, its `stat` named.
fn rows(product: DataProduct, raw: &Value, _seen: i64) -> Rows {
    if product != DataProduct::Statistics {
        return Rows::None;
    }
    let Some(symbol) = read::text(&raw["symbol"]) else {
        return Rows::None;
    };
    Rows::Statistics(
        (raw["rows"].as_array().into_iter().flatten())
            .filter_map(|row| {
                Some(reference::statistics::Row {
                    symbol: symbol.clone(),
                    ts_event: row["ts_event"].as_i64()?,
                    ts_init: row["ts_init"].as_i64()?,
                    ts_ref: row["ts_ref"].as_i64(),
                    stat: Some(stat_of(row["stat"].as_str()?)?),
                    price: Some(px::from_json(&row["value"])?),
                    ..Default::default()
                })
            })
            .collect(),
    )
}

/// The statistic a row's `stat` word names.
fn stat_of(word: &str) -> Option<Stat> {
    Some(match word {
        "iv" => Stat::Iv,
        "call_volume" => Stat::CallVolume,
        "put_volume" => Stat::PutVolume,
        "call_oi" => Stat::CallOi,
        "put_oi" => Stat::PutOi,
        _ => return None,
    })
}

/// Each index whose weeklies UW keeps under a root of their own
/// (`/api/stock/<T>/options-volume`; unconfirmed on the tape and contracts
/// routes, so both roots are asked).
const WEEKLIES: [(&str, &str); 4] = [
    ("SPX", "SPXW"),
    ("NDX", "NDXP"),
    ("RUT", "RUTW"),
    ("VIX", "VIXW"),
];

/// The roots UW lists `underlying`'s contracts under.
fn roots(underlying: &str) -> Vec<String> {
    let mut out = vec![underlying.to_string()];
    out.extend(
        (WEEKLIES.iter())
            .find(|(index, _)| *index == underlying)
            .map(|(_, weekly)| (*weekly).to_string()),
    );
    out
}

/// Unusual Whales as a [`Source`]: the client over the linked token's login,
/// seated by the hub, which every read goes through.
#[derive(Default)]
pub struct UnusualWhales {
    seated: Mutex<Option<Arc<Client>>>,
    /// The linked login's one socket, kept across seats of that login.
    stream: Mutex<Option<Arc<UwStream>>>,
    /// The client a test seats in place of one over the linked token's login.
    held: Option<Arc<Client>>,
    /// The fake vendor a test's source dials; `None` is the vendor.
    at: Option<String>,
}

impl UnusualWhales {
    /// One whose seat is `client`. Tests only.
    #[must_use]
    pub fn over(client: Client) -> Self {
        Self {
            held: Some(Arc::new(client)),
            ..Self::default()
        }
    }

    /// One dialing the fake vendor at `base`. Tests only.
    #[must_use]
    pub fn at(base: &str) -> Self {
        Self {
            at: Some(base.to_string()),
            ..Self::default()
        }
    }

    fn base(&self) -> &str {
        self.at.as_deref().unwrap_or(crate::BASE_URL)
    }

    /// The seated client. A read builds none: only [`Source::seat`] does.
    ///
    /// # Errors
    /// `NoStoredCredentials` while none is seated.
    pub fn client(&self) -> Result<Arc<Client>, VendorError> {
        (self.seated.lock().unwrap_or_else(PoisonError::into_inner))
            .clone()
            .ok_or(VendorError::NoStoredCredentials)
    }
}

#[taji_plugin::async_trait]
impl Source for UnusualWhales {
    fn facts(&self) -> &'static Facts {
        &FACTS
    }

    /// A client over the linked token's login, built anew at each seat, so a
    /// relink's token is the one read; it serves reads alone.
    fn seat(&self, cx: &Cx) -> Option<Seated> {
        let login = self.held.is_none().then(|| cx.login(None)).flatten();
        let client = match &self.held {
            Some(held) => Some(held.clone()),
            None => login
                .clone()
                .map(|login| Arc::new(Client::new(login, self.base()))),
        };
        {
            let mut stream = self.stream.lock().unwrap_or_else(PoisonError::into_inner);
            let kept = (stream.as_ref())
                .is_some_and(|s| login.as_ref().is_some_and(|l| s.same_login(l.id())));
            if !kept {
                if let Some(old) = stream.take() {
                    old.end("unusual-whales: the token was relinked");
                }
                *stream = login.map(|login| Arc::new(UwStream::new(login, self.base())));
            }
        }
        let linked = client.is_some();
        *self.seated.lock().unwrap_or_else(PoisonError::into_inner) = client;
        linked.then_some(Seated {
            history: None,
            live: None,
            kept: false,
        })
    }

    /// A token's plan gates routes, not classes: a refused route is
    /// learned off its 403.
    async fn probe(&self, _cx: &Cx) -> Option<Plan> {
        Some(Plan::new())
    }

    fn history(&self, _cx: &Cx) -> Result<Arc<dyn HistoricalData>, VendorError> {
        Err(VendorError::NoSource(
            "unusual-whales serves no bars".into(),
        ))
    }

    /// The host of the API its token is sent to.
    fn hosts(&self) -> Vec<String> {
        (reqwest::Url::parse(self.base()).ok())
            .and_then(|url| url.host_str().map(str::to_owned))
            .into_iter()
            .collect()
    }

    /// One contract of SPY's on `login`, a read every plan serves:
    /// `Accepted`, `Refused` in UW's words on a 401, else `Unreachable`.
    async fn check(&self, login: &Login) -> Option<(KeyVerdict, Option<Plan>)> {
        let client = Client::new(login.clone(), self.base());
        let verdict = match tokio::time::timeout(CHECK_TIMEOUT, client.check()).await {
            Ok(Ok(())) => KeyVerdict::Accepted,
            Ok(Err(UwError::Refused(words))) => KeyVerdict::Refused(words),
            _ => KeyVerdict::Unreachable,
        };
        Some((verdict, None))
    }

    /// [`answer`] off the seated client, through the gate as one call.
    async fn read(&self, cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
        let client = self.client()?;
        let now = taji_plugin::clock::now().as_second();
        cx.call(answer(&client, ask, now)).await
    }

    fn rate_limits(&self) -> Vec<(String, Vec<Spend>)> {
        crate::rate_limits()
    }

    /// An underlying's live prints: each of its roots joined on the login's
    /// one socket ([`relay`]).
    fn open_ticks(
        &self,
        cx: &Cx,
        ask: &TickAsk,
        tx: TickTx,
    ) -> Result<tokio::task::AbortHandle, VendorError> {
        if (ask.class, ask.product) != (InstrumentClass::Option, DataProduct::OptionFlow) {
            return Err(VendorError::NoSource(ask.product.wire().to_string()));
        }
        let stream = (self.stream.lock().unwrap_or_else(PoisonError::into_inner))
            .clone()
            .ok_or(VendorError::NoStoredCredentials)?;
        let symbol = ask.symbol();
        Ok(cx.spawn(async move {
            let heard = (roots(&symbol.replace('$', "")).iter())
                .map(|root| stream.subscribe(root))
                .collect();
            if let Some(end) = relay(heard, &symbol, &tx).await {
                let _ = tx.send(end);
            }
        }))
    }
}

/// The ids of the last [`SEEN`] prints relayed: a print both roots carry is
/// sent once.
const SEEN: usize = 4_096;

#[derive(Default)]
struct Seen {
    ids: HashSet<String>,
    order: VecDeque<String>,
}

impl Seen {
    /// Whether `id` is new, now remembered.
    fn first(&mut self, id: &str) -> bool {
        if !self.ids.insert(id.to_string()) {
            return false;
        }
        self.order.push_back(id.to_string());
        if self.order.len() > SEEN {
            self.order.pop_front().map(|old| self.ids.remove(&old));
        }
        true
    }
}

/// Each root's frames onto `tx` as `symbol`'s prints, each id once, until a
/// root ends (its end answered) or no consumer is left (`None`).
async fn relay(
    mut heard: Vec<broadcast::Receiver<Heard>>,
    symbol: &str,
    tx: &TickTx,
) -> Option<TickEvent> {
    let mut seen = Seen::default();
    loop {
        let next = heard.iter_mut().map(|rx| Box::pin(rx.recv()));
        let (frame, _, _) = futures_util::future::select_all(next).await;
        let event = match frame {
            Ok(Heard::Print(payload)) => {
                if let Some(id) = payload["id"].as_str()
                    && !seen.first(id)
                {
                    continue;
                }
                let Some(print) = socket_print(symbol, &payload, ticks::now_ns()) else {
                    continue;
                };
                TickEvent::OptionPrint(print)
            }
            Ok(Heard::Shut(why)) => TickEvent::Shut(why),
            Ok(Heard::Refused(why)) => return Some(TickEvent::PlanRefused(why)),
            Ok(Heard::Lapsed(why)) => return Some(TickEvent::Lapsed(why)),
            Err(broadcast::error::RecvError::Lagged(n)) => {
                tx.lost(n);
                continue;
            }
            Err(broadcast::error::RecvError::Closed) => {
                return Some(TickEvent::Lapsed(
                    "unusual-whales: the socket closed".into(),
                ));
            }
        };
        if tx.send(event).is_err() {
            return None;
        }
    }
}

/// One `option_trades` payload: its contract, price and size, the NBBO it
/// printed against, its venue and `trade_code` words; `ts_init` its receipt
/// at `now` (ns). UW states no multiplier or delay per print.
fn socket_print(symbol: &str, p: &Value, now: i64) -> Option<OptionPrint> {
    Some(OptionPrint {
        symbol: symbol.to_string(),
        contract: p["option_symbol"].as_str()?.to_string(),
        price: px::from_json(&p["price"])?,
        size: px::from_json(&p["size"]),
        bid: px::from_json(&p["nbbo_bid"]),
        ask: px::from_json(&p["nbbo_ask"]),
        multiplier: None,
        exchange: read::text(&p["exchange"]),
        conditions: read::text(&p["trade_code"])
            .map(|codes| codes.split(',').map(str::to_owned).collect()),
        ts_event: p["executed_at"].as_i64()?.checked_mul(1_000_000)?,
        ts_init: now,
        delayed: None,
    })
}

/// `ask` answered off `client` at `now` (UTC seconds).
///
/// # Errors
/// A product it reads none of is `NoSource`; else [`trading`]'s.
pub async fn answer(client: &Client, ask: &Unit, now: i64) -> Result<Value, VendorError> {
    let symbol = || {
        ask.symbol()
            .ok_or_else(|| VendorError::Vendor("a symbol is required".into()))
    };
    match ask.product {
        DataProduct::OptionFlow => {
            let (from, to) = ask
                .from
                .zip(ask.to)
                .ok_or_else(|| VendorError::Vendor("from and to are required".into()))?;
            let symbol = symbol()?;
            let older_than = to.min(now).saturating_mul(1000);
            let mut tapes = Vec::new();
            for root in roots(&symbol.replace('$', "")) {
                tapes.push(
                    (client
                        .tape(&root, from.saturating_mul(1000), older_than)
                        .await)
                        .map_err(trading)?,
                );
            }
            let clamped = tapes.iter().any(|t| t.clamped);
            let rows = flow_rows(&symbol, tapes.into_iter().flat_map(|t| t.rows));
            let of = (symbol.as_str(), ask.class, crate::provider());
            let rows = ticks::span_rows(of, ask.product, rows);
            Ok(json!({ "rows": rows, "clamped": clamped }))
        }
        DataProduct::Chains => {
            let (underlying, _) = read::underlying(ask)?;
            let window = read::chain_window(ask, now)?;
            let date = past_day(ask, now);
            let expiry = ask.words.get("expiry").map(String::as_str);
            let mut listed = Vec::new();
            for root in roots(&underlying) {
                listed.extend(
                    (client.contracts(&root, date.as_deref(), expiry).await).map_err(trading)?,
                );
            }
            let spot = (client.spot(&underlying, date.as_deref()).await).map_err(trading)?;
            let rows = chain_rows(&underlying, &listed);
            Ok(chain::chain_body(
                &underlying,
                crate::provider(),
                spot,
                rows,
                &window,
                Vec::new(),
            ))
        }
        DataProduct::Statistics if ask.class == InstrumentClass::Equity => {
            let symbol = symbol()?;
            let date = past_day(ask, now);
            let days = (client
                .iv_rank(&symbol.replace('$', ""), date.as_deref())
                .await)
                .map_err(trading)?;
            let totals =
                (client.options_volume(&symbol.replace('$', "")).await).map_err(trading)?;
            let mut rows = iv_rows(&days, (ask.from, ask.to), now);
            rows.extend(volume_rows(&totals, (ask.from, ask.to), now));
            Ok(json!({ "symbol": symbol, "rows": rows }))
        }
        _ => Err(VendorError::NoSource(format!(
            "unusual-whales reads no {} {}",
            ask.class.wire(),
            ask.product.wire()
        ))),
    }
}

/// The New York day `ask` reads at where it is past, as UW's `date` word.
fn past_day(ask: &Unit, now: i64) -> Option<String> {
    let at = read::unit_at(ask, now)?;
    let day = jiff::Timestamp::from_second(at)
        .ok()?
        .in_tz("America/New_York")
        .ok()?
        .date();
    Some(day.to_string())
}

/// `rows`, the prints of every root asked, as `symbol`'s [`OptionPrint`]s
/// ascending: each `id` once, a canceled print dropped, a row with no price
/// or instant `None`.
fn flow_rows(symbol: &str, rows: impl IntoIterator<Item = Value>) -> Vec<Option<OptionPrint>> {
    let mut seen = BTreeSet::new();
    let mut out: Vec<(i64, Option<OptionPrint>)> = rows
        .into_iter()
        .filter(|row| row["canceled"] != true)
        .filter(|row| seen.insert(row["id"].as_str().unwrap_or_default().to_string()))
        .map(|row| {
            let print = option_print(symbol, &row);
            (print.as_ref().map_or(i64::MAX, |p| p.ts_event), print)
        })
        .collect();
    out.sort_by_key(|(at, _)| *at);
    out.into_iter().map(|(_, print)| print).collect()
}

/// One `/api/option-trades` row: its contract, price and size, the NBBO it
/// printed against, its venue and condition. UW states no multiplier or
/// delay per print.
fn option_print(symbol: &str, row: &Value) -> Option<OptionPrint> {
    let ts = timestamp_ns(&row["executed_at"])?;
    Some(OptionPrint {
        symbol: symbol.to_string(),
        contract: row["option_chain_id"].as_str()?.to_string(),
        price: px::from_json(&row["price"])?,
        size: px::from_json(&row["size"]),
        bid: px::from_json(&row["nbbo_bid"]),
        ask: px::from_json(&row["nbbo_ask"]),
        multiplier: None,
        exchange: read::text(&row["exchange"]),
        conditions: read::text(&row["upstream_condition_detail"]).map(|c| vec![c]),
        ts_event: ts,
        ts_init: ts,
        delayed: None,
    })
}

/// `listed`, every root's `/api/stock/<T>/option-contracts` rows, as
/// `underlying`'s chain rows, each contract once; a row whose OSI symbol does
/// not parse, or whose count is fractional, is dropped.
fn chain_rows(underlying: &str, listed: &[Value]) -> Vec<ChainRow> {
    let mut seen = BTreeSet::new();
    listed
        .iter()
        .filter_map(|row| chain_row(underlying, row))
        .filter(|row| seen.insert(row.contract.clone()))
        .collect()
}

fn chain_row(underlying: &str, s: &Value) -> Option<ChainRow> {
    let mut row = ChainRow::listing(underlying, s["option_symbol"].as_str()?)?;
    row.bid = px::from_json(&s["nbbo_bid"]);
    row.ask = px::from_json(&s["nbbo_ask"]);
    row.last = px::from_json(&s["last_price"]);
    row.volume = read::count(&s["volume"]).ok()?;
    row.open_interest = read::count(&s["open_interest"]).ok()?;
    row.iv = px::from_json(&s["implied_volatility"]);
    row.delta = px::from_json(&s["delta"]);
    row.gamma = px::from_json(&s["gamma"]);
    row.theta = px::from_json(&s["theta"]);
    row.vega = px::from_json(&s["vega"]);
    row.rho = px::from_json(&s["rho"]);
    row.last_ts = timestamp_ns(&s["last_tape_time"])
        .and_then(|ns| jiff::Timestamp::from_nanosecond(i128::from(ns)).ok());
    Some(row)
}

/// `/api/stock/<T>/iv-rank` rows as `iv` statistics rows: each stamped at
/// its date's UTC midnight, the session it figures, knowable at UW's
/// `updated_at`, else once its New York day has ended. Inside `[from, to]`
/// where the ask names a span; else the latest day alone. UW's own
/// `iv_rank_1y` is not read: the kernel derives rank and percentile.
fn iv_rows(days: &[Value], (from, to): (Option<i64>, Option<i64>), now: i64) -> Vec<Value> {
    let mut rows: Vec<(i64, Value)> = days
        .iter()
        .filter_map(|day| {
            let date: NaiveDate = day["date"].as_str()?.parse().ok()?;
            let midnight = date.and_hms_opt(0, 0, 0)?.and_utc().timestamp();
            let updated = timestamp_ns(&day["updated_at"]).map(|ns| ns.div_euclid(NS));
            let iv = px::from_json(&day["volatility"])?;
            let at = midnight.checked_mul(NS)?;
            let row = json!({
                "ts_event": at,
                "ts_init": knowable(updated, Some(date), now).checked_mul(NS)?,
                "ts_ref": at,
                "stat": "iv",
                "value": iv.to_string(),
            });
            Some((midnight, row))
        })
        .collect();
    rows.sort_by_key(|(at, _)| *at);
    if from.is_none() {
        return rows.pop().map(|(_, row)| row).into_iter().collect();
    }
    rows.into_iter()
        .filter(|(at, _)| from.is_none_or(|f| *at >= f) && to.is_none_or(|t| *at <= t))
        .map(|(_, row)| row)
        .collect()
}

/// `/api/stock/<T>/options-volume` rows as `call_volume`, `put_volume`,
/// `call_oi` and `put_oi` statistics rows: each stamped at its date's UTC
/// midnight, knowable once its New York day has ended (open interest is
/// restated the next morning and served as given). Inside `[from, to]` where
/// the ask names a span; else the latest day on or before `to` alone. UW's
/// order is not stated, so each row is placed by its `date`. The kernel
/// derives the put/call ratios.
fn volume_rows(days: &[Value], (from, to): (Option<i64>, Option<i64>), now: i64) -> Vec<Value> {
    const FIGURES: [(&str, &str); 4] = [
        ("call_volume", "call_volume"),
        ("put_volume", "put_volume"),
        ("call_oi", "call_open_interest"),
        ("put_oi", "put_open_interest"),
    ];
    let mut dated: Vec<(i64, NaiveDate, &Value)> = days
        .iter()
        .filter_map(|day| {
            let date: NaiveDate = day["date"].as_str()?.parse().ok()?;
            let midnight = date.and_hms_opt(0, 0, 0)?.and_utc().timestamp();
            Some((midnight, date, day))
        })
        .filter(|(at, _, _)| to.is_none_or(|t| *at <= t) && from.is_none_or(|f| *at >= f))
        .collect();
    dated.sort_by_key(|(at, _, _)| *at);
    if from.is_none() {
        dated = dated.pop().into_iter().collect();
    }
    dated
        .into_iter()
        .flat_map(|(midnight, date, day)| {
            FIGURES.iter().filter_map(move |(stat, key)| {
                let at = midnight.checked_mul(NS)?;
                Some(json!({
                    "stat": stat,
                    "ts_event": at,
                    "ts_init": knowable(None, Some(date), now).checked_mul(NS)?,
                    "ts_ref": at,
                    "value": px::from_json(&day[*key])?.to_string(),
                }))
            })
        })
        .collect()
}

/// An Unusual Whales refusal as the hub routes it: the plan's and an empty
/// history fall through to the next provider, a rate limit holds later calls.
fn trading(e: UwError) -> VendorError {
    match e {
        UwError::RateLimited { retry_after_s } => VendorError::RateLimited {
            retry_after_ms: retry_after_s.saturating_mul(1000),
        },
        UwError::PlanRefused(_) => VendorError::PlanRefused(e.to_string()),
        UwError::NoSource(_) => VendorError::NoSource(e.to_string()),
        other => VendorError::Vendor(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use taji_brokerage::read::parse_item;
    use taji_plugin::vendor::brokerage::egress::{Egress, Grant};
    use taji_plugin::vendor::brokerage::read::Filled;
    use taji_plugin::vendor::brokerage::reference::statistics;
    use taji_plugin::vendor::{Row as _, assert_fills};
    use wiremock::matchers::{path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    use zeroize::Zeroizing;

    use super::*;

    const KEY: &str = "00000000-1111-2222-3333-444444444444";

    fn client(server: &MockServer) -> Client {
        let login = Egress::new().admit(Grant {
            plugin: "unusual-whales",
            record: "unusual-whales",
            identity: &["key"],
            fields: vec![("key", Zeroizing::new(KEY.to_owned()))],
            hosts: &["127.0.0.1"],
            reveal: &[],
        });
        Client::new(login, &server.uri())
    }

    fn unit(product: DataProduct, class: InstrumentClass, symbol: &str) -> Unit {
        Unit {
            product,
            class,
            asked: Some({
                let kind = if symbol.starts_with('$') {
                    "index"
                } else {
                    "equity"
                };
                parse_item(&format!("{kind}:{symbol}")).expect("a symbol")
            }),
            from: None,
            to: None,
            limit: None,
            words: BTreeMap::new(),
            refresh: false,
        }
    }

    /// Every column filled anywhere in `rows`.
    fn filled<R: Filled>(rows: &[R]) -> BTreeSet<&'static str> {
        rows.iter().flat_map(Filled::filled).collect()
    }

    // 2026-12-11 15:00Z, a Friday in session.
    const NOW: i64 = 1_797_001_200;

    fn trade(id: &str, contract: &str, at: &str) -> Value {
        json!({"id": id, "underlying_symbol": "SPX", "option_chain_id": contract,
               "option_type": "call", "expiry": "2026-12-18", "executed_at": at,
               "price": "1.00", "size": 2, "premium": "200.00", "strike": "100.0",
               "nbbo_bid": "0.95", "nbbo_ask": "1.05", "exchange": "XCBO",
               "upstream_condition_detail": "auto", "canceled": false,
               "implied_volatility": "0.25", "delta": "0.5", "tags": ["ask_side"]})
    }

    async fn mount(server: &MockServer, route: &str, ticker: (&str, &str), body: Value) {
        Mock::given(path(route))
            .and(query_param(ticker.0, ticker.1))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .expect(1)
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn option_flow_unions_both_roots_and_drops_canceled_prints() {
        let server = MockServer::start().await;
        let mut canceled = trade("c", "SPX261218C00100000", "2026-12-11T14:59:00Z");
        canceled["canceled"] = json!(true);
        let mut bare = trade("n", "SPX261218C00100000", "2026-12-11 14:57:00 UTC");
        bare["upstream_condition_detail"] = Value::Null;
        bare["nbbo_bid"] = Value::Null;
        mount(
            &server,
            "/api/option-trades",
            ("ticker_symbol", "SPX"),
            json!({"data": [
                trade("a", "SPX261218C00100000", "2026-12-11T14:58:00Z"),
                canceled,
                bare,
            ]}),
        )
        .await;
        mount(
            &server,
            "/api/option-trades",
            ("ticker_symbol", "SPXW"),
            json!({"data": [
                trade("w", "SPXW261218P00100000", "2026-12-11T14:59:30Z"),
                trade("a", "SPX261218C00100000", "2026-12-11T14:58:00Z"),
            ]}),
        )
        .await;
        let ask = Unit {
            from: Some(NOW - 3600),
            to: Some(NOW),
            ..unit(DataProduct::OptionFlow, InstrumentClass::Option, "$SPX")
        };
        let body = answer(&client(&server), &ask, NOW).await.unwrap();
        assert_eq!(body["clamped"], false);
        let rows: Vec<OptionPrint> = serde_json::from_value(body["rows"].clone()).unwrap();
        let contracts: Vec<_> = rows.iter().map(|p| p.contract.as_str()).collect();
        assert_eq!(
            contracts,
            [
                "SPX261218C00100000",
                "SPX261218C00100000",
                "SPXW261218P00100000"
            ],
            "ascending, each id once, the canceled dropped"
        );
        let a = &rows[1];
        assert_eq!(a.symbol, "$SPX");
        assert_eq!(a.price.to_string(), "1.00");
        assert_eq!(a.bid.map(|d| d.to_string()), Some("0.95".into()));
        assert_eq!(a.exchange.as_deref(), Some("XCBO"));
        assert_eq!(a.conditions, Some(vec!["auto".to_string()]));
        assert_eq!((a.multiplier, a.delayed), (None, None));
        assert_eq!(rows[0].conditions, None);
        assert_eq!(a.ts_event, (NOW - 120) * NS);
        assert_fills(
            &FACTS,
            InstrumentClass::Option,
            DataProduct::OptionFlow,
            filled(&rows),
        );
    }

    #[tokio::test]
    async fn option_flow_starts_its_cursor_at_the_earlier_of_to_and_now() {
        let server = MockServer::start().await;
        Mock::given(path("/api/option-trades"))
            .and(query_param("older_than", (NOW * 1000).to_string()))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": []})))
            .expect(1)
            .mount(&server)
            .await;
        let ask = Unit {
            from: Some(NOW - 60),
            to: Some(NOW + 3600),
            ..unit(DataProduct::OptionFlow, InstrumentClass::Option, "SPY")
        };
        let body = answer(&client(&server), &ask, NOW).await.unwrap();
        assert_eq!(body["rows"], json!([]));
    }

    #[tokio::test]
    async fn an_old_tape_cursor_falls_through() {
        let server = MockServer::start().await;
        Mock::given(path("/api/option-trades"))
            .respond_with(ResponseTemplate::new(400).set_body_json(json!({"error": {
                "code": "historical_data_not_supported", "message": "latest trading day only"}})))
            .mount(&server)
            .await;
        let ask = Unit {
            from: Some(NOW - 7 * 86_400),
            to: Some(NOW - 6 * 86_400),
            ..unit(DataProduct::OptionFlow, InstrumentClass::Option, "SPY")
        };
        let e = answer(&client(&server), &ask, NOW).await.unwrap_err();
        assert!(matches!(e, VendorError::NoSource(_)), "{e:?}");
    }

    fn contract(symbol: &str) -> Value {
        json!({"option_symbol": symbol, "nbbo_bid": "1.00", "nbbo_ask": "1.10",
               "implied_volatility": "0.25", "delta": 0.5, "gamma": "0.01", "theta": -0.01,
               "vega": 0.1, "rho": 0.01, "volume": 10, "open_interest": 100, "prev_oi": 90,
               "last_price": "1.05", "avg_price": "1.05", "high_price": "1.10",
               "low_price": "1.00", "total_premium": "1050.0",
               "last_tape_time": "2026-12-11T14:59:00Z"})
    }

    #[tokio::test]
    async fn a_chain_unions_both_roots_into_one_body() {
        let server = MockServer::start().await;
        let monthly = contract("SPX261218C00100000");
        let mut nulls = contract("SPX261218P00100000");
        for k in ["delta", "gamma", "theta", "vega", "rho"] {
            nulls[k] = Value::Null;
        }
        mount(
            &server,
            "/api/stock/SPX/option-contracts",
            ("page", "0"),
            json!({"data": [monthly.clone(), nulls]}),
        )
        .await;
        mount(
            &server,
            "/api/stock/SPXW/option-contracts",
            ("page", "0"),
            json!({"data": [contract("SPXW261218C00100000"), monthly]}),
        )
        .await;
        // An index without Cboe approval: no spot, the chain kept.
        Mock::given(path("/api/stock/SPX/stock-state"))
            .respond_with(ResponseTemplate::new(422).set_body_json(json!({"msg": "index"})))
            .expect(1)
            .mount(&server)
            .await;
        let ask = Unit {
            words: BTreeMap::from([("strikes".into(), "all".into())]),
            ..unit(DataProduct::Chains, InstrumentClass::Option, "$SPX")
        };
        let body = answer(&client(&server), &ask, NOW).await.unwrap();
        let rows: Vec<ChainRow> = serde_json::from_value(body["rows"].clone()).unwrap();
        assert_eq!(body["spot"], Value::Null);
        let contracts: BTreeSet<_> = rows.iter().map(|r| r.contract.as_str()).collect();
        assert_eq!(rows.len(), 3, "the repeat listed once: {contracts:?}");
        let roots: BTreeSet<_> = rows.iter().map(|r| r.root.as_str()).collect();
        assert_eq!(roots, BTreeSet::from(["SPX", "SPXW"]));
        let call = rows
            .iter()
            .find(|r| r.root == "SPX" && r.delta.is_some())
            .unwrap();
        assert_eq!(call.underlying, "SPX");
        assert_eq!(call.strike.to_string(), "100");
        assert_eq!(call.mid.map(|d| d.to_string()), Some("1.05".into()));
        assert_eq!((call.volume, call.open_interest), (Some(10), Some(100)));
        assert_eq!(call.iv.map(|d| d.to_string()), Some("0.25".into()));
        assert_eq!(call.ts, None);
        assert!(call.last_ts.is_some());
        let decoded = chain_rows("SPX", &[contract("SPX261218C00100000")]);
        assert_eq!(decoded[0].facts.multiplier, None, "UW states none");
        assert_fills(
            &FACTS,
            InstrumentClass::Option,
            DataProduct::Chains,
            filled(&decoded),
        );
    }

    #[tokio::test]
    async fn a_past_chain_names_its_day_and_an_expiry_word() {
        let server = MockServer::start().await;
        Mock::given(path("/api/stock/SPY/option-contracts"))
            .and(query_param("date", "2026-12-04"))
            .and(query_param("expiry", "2026-12-18"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": []})))
            .expect(1)
            .mount(&server)
            .await;
        let session = |date: &str, market_time: &str, close: &str| {
            json!({"date": date, "market_time": market_time, "open": "99.0", "high": "101.0",
                   "low": "98.0", "close": close, "volume": 1, "total_volume": 1})
        };
        Mock::given(path("/api/stock/SPY/ohlc/1d"))
            .and(query_param("end_date", "2026-12-04"))
            .and(query_param("limit", "5"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": [
                session("2026-12-03", "r", "99.0"),
                session("2026-12-04", "pr", "99.5"),
                session("2026-12-04", "r", "100.0"),
                session("2026-12-04", "po", "100.5"),
            ]})))
            .expect(1)
            .mount(&server)
            .await;
        let ask = Unit {
            to: Some(NOW - 7 * 86_400),
            words: BTreeMap::from([("expiry".into(), "2026-12-18".into())]),
            ..unit(DataProduct::Chains, InstrumentClass::Option, "SPY")
        };
        let body = answer(&client(&server), &ask, NOW).await.unwrap();
        assert_eq!(px::from_json(&body["spot"]), Some("100.0".parse().unwrap()));
    }

    #[tokio::test]
    async fn a_chain_now_names_no_day() {
        let server = MockServer::start().await;
        Mock::given(path("/api/stock/SPY/option-contracts"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": []})))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(path("/api/stock/SPY/stock-state"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": {
                "open": "99.0", "high": "101.0", "low": "98.0", "close": "100.0",
                "prev_close": "99.0", "volume": 1, "total_volume": 1,
                "tape_time": "2026-12-11 15:00:00 UTC", "market_time": "regular"}})))
            .expect(1)
            .mount(&server)
            .await;
        let ask = unit(DataProduct::Chains, InstrumentClass::Option, "SPY");
        let body = answer(&client(&server), &ask, NOW).await.unwrap();
        assert_eq!(px::from_json(&body["spot"]), Some("100.0".parse().unwrap()));
        for got in server.received_requests().await.unwrap() {
            assert!(!got.url.query().unwrap_or_default().contains("date="));
        }
    }

    #[tokio::test]
    async fn a_spot_refusal_other_than_422_fails_the_chain() {
        let server = MockServer::start().await;
        Mock::given(path("/api/stock/SPY/option-contracts"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": []})))
            .mount(&server)
            .await;
        Mock::given(path("/api/stock/SPY/stock-state"))
            .respond_with(ResponseTemplate::new(403).set_body_json(
                json!({"code": "api_feature_access_required", "message": "not on your plan"}),
            ))
            .mount(&server)
            .await;
        let ask = unit(DataProduct::Chains, InstrumentClass::Option, "SPY");
        assert!(matches!(
            answer(&client(&server), &ask, NOW).await,
            Err(VendorError::PlanRefused(_))
        ));
    }

    fn day(date: &str, iv: &str) -> Value {
        json!({"date": date, "close": "100.0", "volatility": iv, "iv_rank_1y": "50.0",
               "updated_at": format!("{date} 21:00:00 UTC")})
    }

    fn totals(date: &str, volume: Value, oi: Value) -> Value {
        json!({"date": date, "call_volume": volume, "put_volume": 800, "call_open_interest": oi,
               "put_open_interest": "4000", "bullish_premium": "1.0"})
    }

    #[tokio::test]
    async fn statistics_are_one_iv_row_a_day_inside_the_span() {
        let server = MockServer::start().await;
        // Newest first, a string and a null among the integers, one day outside.
        Mock::given(path("/api/stock/SPY/options-volume"))
            .and(query_param("limit", "500"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": [
                totals("2026-12-10", json!("1100"), json!(5100)),
                totals("2026-12-08", json!(900), json!(4900)),
                totals("2026-12-09", json!(1000), Value::Null),
            ]})))
            .expect(2)
            .mount(&server)
            .await;
        Mock::given(path("/api/stock/SPY/iv-rank"))
            .and(query_param("timespan", "1y"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": [
                day("2026-12-08", "0.20"),
                day("2026-12-09", "0.25"),
                day("2026-12-10", "0.30"),
            ]})))
            .expect(2)
            .mount(&server)
            .await;
        let midnight = |d: &str| {
            d.parse::<NaiveDate>()
                .unwrap()
                .and_hms_opt(0, 0, 0)
                .unwrap()
                .and_utc()
                .timestamp()
        };
        let ask = Unit {
            from: Some(midnight("2026-12-09")),
            to: Some(NOW),
            ..unit(DataProduct::Statistics, InstrumentClass::Equity, "SPY")
        };
        let c = client(&server);
        let body = answer(&c, &ask, NOW).await.unwrap();
        let got = statistics::Row::of(rows(DataProduct::Statistics, &body, NOW));
        let figures: Vec<_> = got
            .iter()
            .map(|r| (r.stat.unwrap(), r.price.unwrap().to_string()))
            .collect();
        assert_eq!(
            figures,
            [
                (Stat::Iv, "0.25".to_string()),
                (Stat::Iv, "0.30".into()),
                (Stat::CallVolume, "1000".into()),
                (Stat::PutVolume, "800".into()),
                (Stat::PutOi, "4000".into()),
                (Stat::CallVolume, "1100".into()),
                (Stat::PutVolume, "800".into()),
                (Stat::CallOi, "5100".into()),
                (Stat::PutOi, "4000".into()),
            ],
            "the 8th is outside the span; a null figure is no row"
        );
        let volume = &got[2];
        assert_eq!(volume.ts_event, midnight("2026-12-09") * NS);
        assert_eq!(
            volume.ts_init,
            knowable(None, "2026-12-09".parse().ok(), NOW) * NS,
            "the New York day's end"
        );
        let first = &got[0];
        assert_eq!(first.stat, Some(Stat::Iv));
        assert_eq!(first.price.map(|d| d.to_string()), Some("0.25".into()));
        assert_eq!(first.ts_event, midnight("2026-12-09") * NS);
        assert_eq!(first.ts_ref, Some(first.ts_event));
        assert_eq!(first.ts_init, (midnight("2026-12-09") + 21 * 3600) * NS);
        assert_fills(
            &FACTS,
            InstrumentClass::Equity,
            DataProduct::Statistics,
            filled(&got),
        );

        let point = unit(DataProduct::Statistics, InstrumentClass::Equity, "SPY");
        let body = answer(&c, &point, NOW).await.unwrap();
        let got = statistics::Row::of(rows(DataProduct::Statistics, &body, NOW));
        assert_eq!(got.len(), 5, "a point ask is the latest day");
        assert_eq!(got[0].price.map(|d| d.to_string()), Some("0.30".into()));
        assert_eq!(got[1].stat, Some(Stat::CallVolume));
        assert_eq!(got[1].ts_event, midnight("2026-12-10") * NS);
    }

    #[tokio::test]
    async fn an_empty_options_volume_is_no_volume_rows_and_a_refusal_refuses_the_read() {
        let server = MockServer::start().await;
        Mock::given(path("/api/stock/SPY/iv-rank"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": [
                day("2026-12-10", "0.30")]})))
            .mount(&server)
            .await;
        Mock::given(path("/api/stock/SPY/options-volume"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": []})))
            .mount(&server)
            .await;
        let c = client(&server);
        let ask = unit(DataProduct::Statistics, InstrumentClass::Equity, "SPY");
        let body = answer(&c, &ask, NOW).await.unwrap();
        assert_eq!(body["rows"].as_array().unwrap().len(), 1);

        let server = MockServer::start().await;
        Mock::given(path("/api/stock/SPY/iv-rank"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": []})))
            .mount(&server)
            .await;
        Mock::given(path("/api/stock/SPY/options-volume"))
            .respond_with(ResponseTemplate::new(403).set_body_json(
                json!({"code": "api_feature_access_required", "message": "not on your plan"}),
            ))
            .mount(&server)
            .await;
        assert!(matches!(
            answer(&client(&server), &ask, NOW).await,
            Err(VendorError::PlanRefused(_))
        ));
    }

    #[tokio::test]
    async fn an_index_quote_refused_with_422_falls_through_and_a_plan_refusal_is_learned() {
        let server = MockServer::start().await;
        Mock::given(path("/api/stock/SPX/iv-rank"))
            .respond_with(ResponseTemplate::new(422).set_body_json(json!({"msg": "not supported"})))
            .mount(&server)
            .await;
        Mock::given(path("/api/stock/SPY/iv-rank"))
            .respond_with(ResponseTemplate::new(403).set_body_json(
                json!({"code": "historic_data_access_missing", "message": "beyond your lookback"}),
            ))
            .mount(&server)
            .await;
        let c = client(&server);
        let index = unit(DataProduct::Statistics, InstrumentClass::Equity, "$SPX");
        assert!(matches!(
            answer(&c, &index, NOW).await,
            Err(VendorError::NoSource(_))
        ));
        let spy = unit(DataProduct::Statistics, InstrumentClass::Equity, "SPY");
        assert!(matches!(
            answer(&c, &spy, NOW).await,
            Err(VendorError::PlanRefused(m)) if m.contains("beyond your lookback")
        ));
    }

    #[test]
    fn refusals_route_as_the_hub_reads_them() {
        assert!(matches!(
            trading(UwError::RateLimited { retry_after_s: 2 }),
            VendorError::RateLimited {
                retry_after_ms: 2000
            }
        ));
        assert!(matches!(
            trading(UwError::Refused("bad token".into())),
            VendorError::Vendor(m) if m.contains("bad token")
        ));
        assert!(matches!(
            trading(UwError::Unreachable("down".into())),
            VendorError::Vendor(_)
        ));
    }

    #[tokio::test]
    async fn a_product_it_reads_none_of_is_no_source() {
        let server = MockServer::start().await;
        let ask = unit(DataProduct::Bars, InstrumentClass::Equity, "SPY");
        assert!(matches!(
            answer(&client(&server), &ask, NOW).await,
            Err(VendorError::NoSource(_))
        ));
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[test]
    fn index_roots_add_their_weeklies() {
        assert_eq!(roots("SPX"), ["SPX", "SPXW"]);
        assert_eq!(roots("NDX"), ["NDX", "NDXP"]);
        assert_eq!(roots("SPY"), ["SPY"]);
    }

    #[tokio::test]
    async fn the_link_check_is_one_get_and_refuses_a_401_in_uws_words() {
        let server = MockServer::start().await;
        Mock::given(path("/api/stock/SPY/option-contracts"))
            .and(query_param("limit", "1"))
            .respond_with(ResponseTemplate::new(401).set_body_json(
                json!({"code": "authentication_required", "message": "token not recognised"}),
            ))
            .expect(1)
            .mount(&server)
            .await;
        let source = UnusualWhales::at(&server.uri());
        let login = Egress::new().admit(Grant {
            plugin: "unusual-whales",
            record: "unusual-whales",
            identity: &["key"],
            fields: vec![("key", Zeroizing::new(KEY.to_owned()))],
            hosts: &["127.0.0.1"],
            reveal: &[],
        });
        let (verdict, plan) = source.check(&login).await.unwrap();
        assert_eq!(verdict, KeyVerdict::Refused("token not recognised".into()));
        assert!(plan.is_none());
    }

    /// A synthetic `option_trades` payload, the socket's shape.
    fn socket_payload(id: &str, contract: &str) -> Value {
        json!({"id": id, "underlying_symbol": "XYZ", "option_symbol": contract,
            "option_type": "call", "expiry": "2026-12-18", "strike": "100.0000000000",
            "executed_at": 1_700_000_000_000_i64, "created_at": 1_700_000_000_050_i64,
            "size": 3, "price": "1.00", "premium": "300.00", "nbbo_bid": "0.95",
            "nbbo_ask": "1.05", "trade_code": "slan,isoi", "exchange": "XCBO",
            "report_flags": [], "tags": ["mid_side", "bullish"], "delta": "0.5"})
    }

    #[test]
    fn a_socket_print_decodes_its_fields() {
        let print =
            socket_print("XYZ", &socket_payload("a", "XYZ261218C00100000"), 7).expect("a print");
        assert_eq!(print.contract, "XYZ261218C00100000");
        assert_eq!(print.price.to_string(), "1.00");
        assert_eq!(print.size.map(|d| d.to_string()), Some("3".into()));
        assert_eq!(
            print.conditions,
            Some(vec!["slan".to_string(), "isoi".to_string()])
        );
        assert_eq!(
            (print.ts_event, print.ts_init),
            (1_700_000_000_000_000_000, 7)
        );
        assert_eq!((print.multiplier, print.delayed), (None, None));
        assert_fills(
            &FACTS,
            InstrumentClass::Option,
            DataProduct::OptionFlow,
            filled(&[print]),
        );
    }

    #[tokio::test]
    async fn both_roots_relay_each_print_once() {
        let (spx, spxw) = (broadcast::channel(8).0, broadcast::channel(8).0);
        let heard = vec![spx.subscribe(), spxw.subscribe()];
        let (tx, mut rx) = taji_plugin::vendor::tick_channel(8);
        let print = |id: &str, contract: &str| Heard::Print(socket_payload(id, contract));
        spx.send(print("a", "SPX261218C00100000")).unwrap();
        spxw.send(print("a", "SPX261218C00100000")).unwrap();
        spxw.send(print("b", "SPXW261218P00100000")).unwrap();
        spx.send(Heard::Shut("down".into())).unwrap();
        spxw.send(Heard::Refused("no plan".into())).unwrap();
        let end = relay(heard, "$SPX", &tx).await;
        assert_eq!(end, Some(TickEvent::PlanRefused("no plan".into())));
        let mut contracts = Vec::new();
        while let Ok(event) = rx.try_recv() {
            contracts.push(match event {
                TickEvent::OptionPrint(p) => p.contract,
                TickEvent::Shut(why) => why,
                other => format!("{other:?}"),
            });
        }
        contracts.sort();
        assert_eq!(
            contracts,
            ["SPX261218C00100000", "SPXW261218P00100000", "down"]
        );
    }

    #[tokio::test]
    async fn prints_without_an_id_each_relay() {
        let root = broadcast::channel(8).0;
        let heard = vec![root.subscribe()];
        let (tx, mut rx) = taji_plugin::vendor::tick_channel(8);
        for contract in ["SPX261218C00100000", "SPX261218P00100000"] {
            let mut payload = socket_payload("x", contract);
            payload.as_object_mut().unwrap().remove("id");
            root.send(Heard::Print(payload)).unwrap();
        }
        root.send(Heard::Lapsed("gone".into())).unwrap();
        relay(heard, "$SPX", &tx).await;
        let mut prints = 0;
        while let Ok(event) = rx.try_recv() {
            prints += usize::from(matches!(event, TickEvent::OptionPrint(_)));
        }
        assert_eq!(prints, 2);
    }
}
