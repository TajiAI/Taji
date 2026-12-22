//! What the page's own traffic says, read off the client's events: the md socket's deep `Candle` series and
//! their live rows, its `Quote`, `Trade` and `TradeETH` rows, its `Order` rows, every row the page subscribes ([`Subscribed`]), when a frame was last heard on it, how long the page waits between its groups polls (whether
//! it is visible), the robinhood.com scripts the page loaded (Legend's build), and the newest body of each asset-insights or symbol-load
//! read it keeps.
//! No I/O and no clock: the caller passes the time.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use serde_json::Value;

use taji_plugin::vendor::brokerage::data_request::Interval;

use super::cdp::{Event, host_path};
use super::dxlink::{self, Flags, Frame, Kind};
use super::stream::interval_of;

/// The `fromTime` of Legend's deep `Candle` add; any other is its windowed load.
const DEEP: i64 = 10_000_000_000;
/// Groups-poll times kept.
const POLLS: usize = 16;
const POLL_SPAN_MS: u64 = 30_000;
/// The page polls 5.0 s after an answer while visible (5.2 s at most over 22 polls); hidden, its timer waits for the next
/// whole second, 5.8 s after an answer that took 0.2 s and 5.3 s after one that took 0.7 s.
const VISIBLE_UNDER_MS: u64 = 5_300;

/// A kept body's age past which no reader takes it: twice the 5 minutes most ask, and a CME trading day for a roll
/// or a session row.
const BODY_MS: u64 = 600_000;
const DAY_MS: u64 = 24 * 3600 * 1000;

/// The asset-insights widget's news feed, by instrument or pair id.
pub(crate) const FEED: &str = "/feed/instrument/";
/// An equity's earnings, by the id its `instrument` query names.
pub(crate) const EARNINGS: &str = "/marketdata/earnings/";
/// A pair's market cap, 52-week range and description, by pair id.
pub(crate) const FOREX: &str = "/marketdata/forex/fundamentals/";
/// Equities' instrument rows, by the `ids` the query lists.
pub(crate) const INSTRUMENTS: &str = "/instruments/";
/// An equity's borrow fee and inventory (`/instruments/<id>/shorting/`), by instrument id.
pub(crate) const SHORTING: &str = "/shorting/";
/// Equities' short-sale restriction, by the `ids` the query lists.
pub(crate) const SSR: &str = "/marketdata/equities/ssr/v1/";
/// Futures contracts' roll schedule, by the `productIds` the query lists.
pub(crate) const ROLLS: &str = "/arsenal/v1/futures/atc_schedule";
/// A futures contract's sessions on one date (`<prefix><contract id>/<date>`), by contract id.
pub(crate) const SESSIONS: &str = "/arsenal/v1/futures/trading_sessions/";
/// What `bonfire`'s search answers a futures class query with, by the query as typed (lower case).
pub(crate) const SEARCH: &str = "/search/";

#[derive(Debug, PartialEq)]
pub(crate) enum Out {
    /// One frame's live rows of the deep series at a hub interval.
    Bars(Vec<Value>),
    /// One frame's `Quote`, `Trade`, `TradeETH`, `Greeks`, `Summary`, `Configuration`, `Underlying` and `Series` rows.
    Ticks(Vec<Value>),
    /// One frame's `Order` rows.
    Book(Vec<Value>),
    /// One frame's deep snapshot rows at a hub interval, each begin, bar and end marker, as the page sent them.
    Deep(Vec<Value>),
    /// Deep series at a hub interval the page no longer holds, by bare symbol.
    Gone(Vec<(String, Interval)>),
    /// A finished read of a kept body: the caller fetches it and hands it to [`Tap::body`] under `prefix`, `key` and
    /// `answer`, its response's arrival order.
    WantBody {
        request_id: String,
        session: Option<String>,
        prefix: &'static str,
        key: String,
        answer: u64,
    },
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Phase {
    Snapshot,
    Live,
}

/// The page's row subscriptions over all its channels, each `(kind, eventSymbol)` with when it was first subscribed
/// and when its last row was received.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Subscribed {
    pub(crate) since: HashMap<(Kind, String), u64>,
    pub(crate) last_row: HashMap<(Kind, String), u64>,
}

/// Where the page's groups poll stands.
#[derive(Default)]
enum Poll {
    #[default]
    Unseen,
    /// The request in flight.
    Asked(String),
    /// When the last was answered.
    Answered(u64),
}

#[derive(Default)]
pub(crate) struct Tap {
    sockets: HashSet<String>,
    /// `(requestId, channel, eventSymbol)` of each deep series held.
    deep: HashMap<(String, u64, String), Phase>,
    /// Each `(requestId, channel)`'s subscriptions, `(kind, eventSymbol)` to when subscribed.
    subs: HashMap<(String, u64), HashMap<(Kind, String), u64>>,
    /// `(requestId, channel, eventSymbol)` -> `source` (`GLBX`, `NTV`, `AGGREGATE`) from `Order` subscriptions,
    /// attached to live `Order` rows that omit `source`.
    order_sources: HashMap<(String, u64, String), String>,
    last_row: HashMap<(Kind, String), u64>,
    /// The groups poll in flight, or when the last was answered.
    poll: Poll,
    /// When each groups poll was asked, and how long after the last was answered.
    polls: VecDeque<(u64, u64)>,
    /// When the last md rows or keepalive were received.
    heard: Option<u64>,
    /// `host/path` of each robinhood.com script requested.
    scripts: BTreeSet<String>,
    /// `requestId` -> `(prefix, id, answer)` of each kept read answered and not yet finished.
    finishing: HashMap<String, (&'static str, String, u64)>,
    /// Kept reads answered so far: each one's arrival order.
    answers: u64,
    /// Each prefix's newest body by id, with when it was received and its response's arrival order.
    bodies: HashMap<&'static str, HashMap<String, (String, u64, u64)>>,
}

impl Tap {
    pub(crate) fn event(&mut self, ev: &Event, now_ms: u64) -> Vec<Out> {
        let p = &ev.params;
        let rid = p["requestId"].as_str().unwrap_or_default();
        match ev.method.as_str() {
            "Network.webSocketCreated" => {
                self.sockets.insert(rid.to_string());
            }
            "Network.webSocketClosed" => {
                self.sockets.remove(rid);
                let gone = self.drop_deep(|(r, _, _)| r == rid);
                self.subs.retain(|(r, _), _| r != rid);
                self.order_sources.retain(|(r, _, _), _| r != rid);
                self.prune();
                return gone.map(Out::Gone).into_iter().collect();
            }
            "Network.webSocketFrameSent" => {
                if let Some(frame) = self.text(rid, p) {
                    return self.sent(rid, &frame, now_ms);
                }
            }
            "Network.webSocketFrameReceived" => {
                if let Some(text) = self.text(rid, p) {
                    return self.received(rid, &text, now_ms);
                }
            }
            "Network.requestWillBeSent" if p["request"]["method"] == "GET" => {
                match host_path(p["request"]["url"].as_str().unwrap_or_default()) {
                    Some((host, path))
                        if p["type"] == "Script"
                            && (host == "robinhood.com" || host.ends_with(".robinhood.com")) =>
                    {
                        self.scripts.insert(format!("{host}{path}"));
                    }
                    Some(("api.robinhood.com", path)) if path.starts_with("/hippo/bw/groups") => {
                        if let Poll::Answered(at) = self.poll {
                            if self.polls.len() == POLLS {
                                self.polls.pop_front();
                            }
                            self.polls.push_back((now_ms, now_ms.saturating_sub(at)));
                        }
                        self.poll = Poll::Asked(rid.to_string());
                    }
                    _ => {}
                }
            }
            // A CORS preflight answers the same url with no body before the read itself.
            "Network.responseReceived"
                if p["type"] != "Preflight" && p["response"]["status"] == 200 =>
            {
                if let Some((prefix, key)) =
                    body_key(p["response"]["url"].as_str().unwrap_or_default())
                {
                    self.answers += 1;
                    (self.finishing).insert(rid.to_string(), (prefix, key, self.answers));
                }
            }
            "Network.loadingFinished" => {
                self.poll_ended(rid, now_ms);
                if let Some((prefix, key, answer)) = self.finishing.remove(rid) {
                    return vec![Out::WantBody {
                        request_id: rid.to_string(),
                        session: ev.session.clone(),
                        prefix,
                        key,
                        answer,
                    }];
                }
            }
            "Network.loadingFailed" => {
                self.poll_ended(rid, now_ms);
                self.finishing.remove(rid);
            }
            _ => {}
        }
        Vec::new()
    }

    /// Keeps `body`, of the response that arrived `answer`th, under `prefix` and `key` unless a later response's is
    /// kept: parallel reads' fetches end in any order. Bodies past what any reader asks of them are dropped.
    pub(crate) fn body(
        &mut self,
        prefix: &'static str,
        key: String,
        answer: u64,
        body: String,
        now_ms: u64,
    ) {
        for (prefix, kept) in &mut self.bodies {
            let ttl = if [ROLLS, SESSIONS].contains(prefix) {
                DAY_MS
            } else {
                BODY_MS
            };
            kept.retain(|_, (_, at, _)| now_ms.saturating_sub(*at) <= ttl);
        }
        let kept = self.bodies.entry(prefix).or_default();
        if kept.get(&key).is_none_or(|(_, _, held)| *held <= answer) {
            kept.insert(key, (body, now_ms, answer));
        }
    }

    /// The newest body kept under `prefix` and `id`, with when it was received.
    pub(crate) fn loaded(&self, prefix: &str, id: &str) -> Option<(&str, u64)> {
        let (body, at, _) = self.bodies.get(prefix)?.get(id)?;
        Some((body, *at))
    }

    /// Every body kept under `prefix`, with when it was received.
    pub(crate) fn kept(&self, prefix: &str) -> impl Iterator<Item = (&str, u64)> {
        (self.bodies.get(prefix).into_iter().flatten())
            .map(|(_, (body, at, _))| (body.as_str(), *at))
    }

    /// When the last md frame was received.
    pub(crate) fn heard(&self) -> Option<u64> {
        self.heard
    }

    /// Every row subscription held now, the earliest channel's time for one held on two.
    pub(crate) fn subscribed(&self) -> Subscribed {
        let mut since: HashMap<(Kind, String), u64> = HashMap::new();
        for (key, at) in self.subs.values().flatten() {
            since
                .entry(key.clone())
                .and_modify(|t| *t = (*t).min(*at))
                .or_insert(*at);
        }
        Subscribed {
            since,
            last_row: self.last_row.clone(),
        }
    }

    /// The bare symbols of the deep series held.
    pub(crate) fn carried(&self) -> BTreeSet<String> {
        (self.deep.keys())
            .map(|(_, _, s)| bare(s).to_string())
            .collect()
    }

    /// Whether a deep series of the bare `symbol` is held at `interval`, any where that is `None`; `None` while none
    /// is held.
    pub(crate) fn streams(&self, symbol: &str, interval: Option<Interval>) -> Option<bool> {
        let mut held = (self.deep.keys())
            .map(|(_, _, s)| s)
            .filter(|s| bare(s) == symbol)
            .peekable();
        held.peek()?;
        Some(interval.is_none() || held.any(|s| interval_of(s) == interval))
    }

    /// Forgets each deep series `gone` names; the bare symbols of those at a hub interval no channel holds now.
    fn drop_deep(
        &mut self,
        gone: impl Fn(&(String, u64, String)) -> bool,
    ) -> Option<Vec<(String, Interval)>> {
        let mut dropped: Vec<String> = Vec::new();
        self.deep.retain(|key, _| {
            let go = gone(key);
            if go && interval_of(&key.2).is_some() {
                dropped.push(key.2.clone());
            }
            !go
        });
        let held = &self.deep;
        let mut bare: Vec<(String, Interval)> = (dropped.iter())
            .filter(|symbol| !held.keys().any(|(_, _, s)| s == *symbol))
            .filter_map(|symbol| {
                let bare = keyed(symbol.split_once('{').map_or(symbol, |(b, _)| b));
                Some((bare.to_string(), interval_of(symbol)?))
            })
            .collect();
        bare.dedup();
        (!bare.is_empty()).then_some(bare)
    }

    fn held(&self, key: &(Kind, String)) -> bool {
        self.subs.values().any(|subs| subs.contains_key(key))
    }

    /// Forgets the last row of what no channel holds.
    fn prune(&mut self) {
        self.subs.retain(|_, subs| !subs.is_empty());
        let subs = &self.subs;
        (self.last_row).retain(|key, _| subs.values().any(|s| s.contains_key(key)));
    }

    /// Legend's build: a hex FNV-1a of the sorted scripts; `None` before one.
    pub(crate) fn legend_build(&self) -> Option<String> {
        if self.scripts.is_empty() {
            return None;
        }
        let hash = (self.scripts.iter())
            .flat_map(|s| s.bytes().chain(*b"\n"))
            .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
                (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
            });
        Some(format!("{hash:016x}"))
    }

    fn poll_ended(&mut self, rid: &str, now_ms: u64) {
        if matches!(&self.poll, Poll::Asked(asked) if asked == rid) {
            self.poll = Poll::Answered(now_ms);
        }
    }

    /// Whether the page is visible by its groups poll's median wait after an answer, over the last 30 s: the page's own
    /// timer, whatever its answers take. `None` with fewer than three waits over 1 s.
    pub(crate) fn visible(&self, now_ms: u64) -> Option<bool> {
        let mut waits: Vec<u64> = (self.polls.iter())
            .filter(|(at, wait)| now_ms.saturating_sub(*at) <= POLL_SPAN_MS && *wait > 1_000)
            .map(|(_, wait)| *wait)
            .collect();
        if waits.len() < 3 {
            return None;
        }
        waits.sort_unstable();
        let n = waits.len();
        let median = if n % 2 == 1 {
            waits[n / 2]
        } else {
            u64::midpoint(waits[n / 2 - 1], waits[n / 2])
        };
        Some(median < VISIBLE_UNDER_MS)
    }

    /// A known socket's text frame.
    fn text(&self, rid: &str, p: &Value) -> Option<String> {
        (self.sockets.contains(rid) && p["response"]["opcode"] == 1)
            .then(|| p["response"]["payloadData"].as_str().map(str::to_string))
            .flatten()
    }

    fn sent(&mut self, rid: &str, text: &str, now_ms: u64) -> Vec<Out> {
        let Ok(frame) = serde_json::from_str::<Value>(text) else {
            return Vec::new();
        };
        let Some(channel) = frame["channel"].as_u64() else {
            return Vec::new();
        };
        let on_channel = |(r, c, _): &(String, u64, String)| r == rid && *c == channel;
        let at = (rid.to_string(), channel);
        let mut out = Vec::new();
        match frame["type"].as_str() {
            Some("CHANNEL_CANCEL") => {
                out.extend(self.drop_deep(on_channel).map(Out::Gone));
                self.subs.remove(&at);
                self.order_sources.retain(|k, _| !on_channel(k));
                self.prune();
            }
            Some("FEED_SUBSCRIPTION") => {
                if frame["reset"] == true {
                    out.extend(self.drop_deep(on_channel).map(Out::Gone));
                    self.subs.remove(&at);
                    self.order_sources.retain(|k, _| !on_channel(k));
                }
                let subs = self.subs.entry(at).or_default();
                for (kind, symbol) in entries(&frame["remove"]) {
                    subs.remove(&(kind, symbol.to_string()));
                    if kind == Kind::Order {
                        self.order_sources
                            .remove(&(rid.to_string(), channel, symbol.to_string()));
                    }
                }
                for (kind, symbol) in entries(&frame["add"]) {
                    subs.entry((kind, symbol.to_string())).or_insert(now_ms);
                }
                for entry in frame["add"].as_array().into_iter().flatten() {
                    if entry["type"] == "Order"
                        && let (Some(symbol), Some(source)) =
                            (entry["symbol"].as_str(), entry["source"].as_str())
                        && !source.is_empty()
                    {
                        self.order_sources.insert(
                            (rid.to_string(), channel, symbol.to_string()),
                            source.to_string(),
                        );
                    }
                }
                self.prune();
                for entry in candles(&frame["remove"]) {
                    if (entry["fromTime"].is_null() || entry["fromTime"].as_i64() == Some(DEEP))
                        && let Some(symbol) = entry["symbol"].as_str()
                    {
                        out.extend(
                            self.drop_deep(|key| {
                                (key.0.as_str(), key.1, key.2.as_str()) == (rid, channel, symbol)
                            })
                            .map(Out::Gone),
                        );
                    }
                }
                for entry in candles(&frame["add"]) {
                    let (Some(DEEP), Some(symbol)) =
                        (entry["fromTime"].as_i64(), entry["symbol"].as_str())
                    else {
                        continue;
                    };
                    self.deep.insert(
                        (rid.to_string(), channel, symbol.to_string()),
                        Phase::Snapshot,
                    );
                }
            }
            _ => {}
        }
        out
    }

    fn received(&mut self, rid: &str, text: &str, now_ms: u64) -> Vec<Out> {
        // Only the md protocol's rows and keepalives count as heard: the page opens other sockets too.
        let (channel, rows) = match dxlink::frame(text) {
            Frame::Rows { channel, rows } => (channel, rows),
            Frame::Keepalive => {
                self.heard = Some(now_ms);
                return Vec::new();
            }
            Frame::Other => return Vec::new(),
        };
        self.heard = Some(now_ms);
        let (mut live, mut ticks, mut orders, mut deep) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for mut row in rows {
            let Some((kind, symbol)) = dxlink::keyed(&row) else {
                continue;
            };
            let key = (kind, symbol.to_string());
            if self.held(&key) {
                self.last_row.insert(key.clone(), now_ms);
            }
            if matches!(
                kind,
                Kind::Quote
                    | Kind::Trade
                    | Kind::TradeEth
                    | Kind::Greeks
                    | Kind::Summary
                    | Kind::Configuration
                    | Kind::Underlying
                    | Kind::Series
                    | Kind::Order
            ) {
                if keyed(&key.1) != key.1 {
                    row["eventSymbol"] = keyed(&key.1).into();
                }
                if kind == Kind::Order {
                    if row["source"].as_str().is_none_or(str::is_empty)
                        && let Some(source) =
                            self.order_sources
                                .get(&(rid.to_string(), channel, key.1.clone()))
                    {
                        row["source"] = source.clone().into();
                    }
                    orders.push(row);
                } else {
                    ticks.push(row);
                }
                continue;
            }
            if kind != Kind::Candle {
                continue;
            }
            let Some(phase) = self
                .deep
                .get_mut(&(rid.to_string(), channel, symbol.to_string()))
            else {
                continue;
            };
            let flags = Flags::of(&row);
            if flags.begins() {
                *phase = Phase::Snapshot;
            }
            let carried = interval_of(symbol).is_some();
            let snapshot = *phase == Phase::Snapshot;
            if snapshot && flags.ends() {
                *phase = Phase::Live;
            }
            if carried {
                let rekeyed = match symbol.split_once('{') {
                    Some((bare, rest)) if keyed(bare) != bare => {
                        Some(format!("{}{{{rest}", keyed(bare)))
                    }
                    _ => None,
                };
                if let Some(rekeyed) = rekeyed {
                    row["eventSymbol"] = rekeyed.into();
                }
                if snapshot { &mut deep } else { &mut live }.push(row);
            }
        }
        let mut out = Vec::new();
        if !deep.is_empty() {
            out.push(Out::Deep(deep));
        }
        if !live.is_empty() {
            out.push(Out::Bars(live));
        }
        if !ticks.is_empty() {
            out.push(Out::Ticks(ticks));
        }
        if !orders.is_empty() {
            out.push(Out::Book(orders));
        }
        out
    }
}

/// A bare symbol as the window keys it: a future's `/ROOT:EXCH` or `/ROOTMYY:EXCH` without its exchange, as its
/// spelling has none to read; any other as it is.
pub(crate) fn keyed(bare: &str) -> &str {
    match bare.split_once(':') {
        Some((root, _)) if root.starts_with('/') => root,
        _ => bare,
    }
}

/// A series' bare symbol (`/MES:XCME{=m}`: `/MES`) as the window keys it.
fn bare(series: &str) -> &str {
    keyed(series.split_once('{').map_or(series, |(bare, _)| bare))
}

/// Each entry of a subscription list of a kind the page receives, with its symbol.
fn entries(list: &Value) -> impl Iterator<Item = (Kind, &str)> {
    (list.as_array().into_iter().flatten()).filter_map(|entry| {
        Some((
            Kind::of_name(entry["type"].as_str()?)?,
            entry["symbol"].as_str()?,
        ))
    })
}

/// The `Candle` entries of a subscription list.
fn candles(list: &Value) -> impl Iterator<Item = &Value> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["type"] == "Candle")
}

/// A candle symbol's attributes, between `{` and `}`.
pub(crate) fn attributes(symbol: &str) -> impl Iterator<Item = &str> {
    symbol
        .split_once('{')
        .and_then(|(_, rest)| rest.split_once('}'))
        .map(|(list, _)| list)
        .into_iter()
        .flat_map(|list| list.split(','))
}

/// The `(prefix, id)` a body read from `url` is kept under; `None` for a url no prefix lists.
fn body_key(url: &str) -> Option<(&'static str, String)> {
    let (host, path) = host_path(url)?;
    let query = url
        .split_once('?')
        .map_or("", |(_, q)| q.split('#').next().unwrap_or(q));
    let param =
        |name: &str| (query.split('&')).find_map(|kv| kv.strip_prefix(name)?.strip_prefix('='));
    let segment = |prefix: &str| path[prefix.len()..].split('/').next();
    if host == "bonfire.robinhood.com" && path == SEARCH {
        let futures = unescaped(param("content_types")?)
            .split(',')
            .any(|c| c == "futures_products");
        let query = unescaped(param("query")?);
        return (futures && !query.is_empty()).then_some((SEARCH, query));
    }
    if host == "api.robinhood.com" && path.starts_with(EARNINGS) {
        // The query names the instrument by its id or by its url, percent-encoded or not.
        let instrument = unescaped(param("instrument")?);
        let id = instrument.trim_end_matches('/').rsplit('/').next()?;
        return (!id.is_empty()).then(|| (EARNINGS, id.to_string()));
    }
    let (prefix, id) = match host {
        "dora.robinhood.com" if path.starts_with(FEED) => (FEED, segment(FEED)?),
        "api.robinhood.com" => match path {
            p if p.starts_with(FOREX) => (FOREX, segment(FOREX)?),
            INSTRUMENTS => (INSTRUMENTS, param("ids")?),
            SSR => (SSR, param("ids")?),
            p if p.trim_end_matches('/') == ROLLS => (ROLLS, param("productIds")?),
            p if p.starts_with(SESSIONS) => (SESSIONS, segment(SESSIONS)?),
            p if p.starts_with(INSTRUMENTS) && p.ends_with(SHORTING) => {
                (SHORTING, segment(INSTRUMENTS)?)
            }
            _ => return None,
        },
        _ => return None,
    };
    (!id.is_empty()).then(|| (prefix, id.to_string()))
}

/// A query value as typed: `%XX` and `+` undone, lower case.
fn unescaped(raw: &str) -> String {
    let mut bytes = Vec::with_capacity(raw.len());
    let mut at = raw.bytes();
    while let Some(b) = at.next() {
        match b {
            b'+' => bytes.push(b' '),
            b'%' => {
                let hex: Vec<u8> = at.by_ref().take(2).collect();
                match std::str::from_utf8(&hex)
                    .ok()
                    .and_then(|h| u8::from_str_radix(h, 16).ok())
                {
                    Some(decoded) => bytes.push(decoded),
                    None => {
                        bytes.push(b);
                        bytes.extend(hex);
                    }
                }
            }
            b => bytes.push(b),
        }
    }
    String::from_utf8_lossy(&bytes).to_lowercase()
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum At {
    Layout(String),
    Login,
    Other,
}

/// Where the page is: a Legend layout by its id, the login, or elsewhere.
pub(crate) fn at(url: &str) -> At {
    match host_path(url) {
        Some(("robinhood.com", path)) => {
            if let Some(rest) = path.strip_prefix("/legend/layout/") {
                let id = rest.split('/').next().unwrap_or_default();
                if !id.is_empty() {
                    return At::Layout(id.to_string());
                }
            }
            if path.contains("/login") {
                At::Login
            } else {
                At::Other
            }
        }
        _ => At::Other,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const SOCKET: &str = "W1";
    /// Not a `Kind::channel`: Legend's channels are its own.
    const CH: u64 = 2;
    const AAPL_M: &str = "AAPL{=m,tho=false,a=m}";
    const BEGIN: u64 = 0x04;
    const END: u64 = 0x08;

    fn ev(method: &str, params: Value) -> Event {
        Event {
            method: method.into(),
            params,
            session: Some("S1".into()),
        }
    }

    fn opened() -> Tap {
        let mut tap = Tap::default();
        tap.event(
            &ev(
                "Network.webSocketCreated",
                json!({"requestId": SOCKET, "url": "wss://api.robinhood.com/marketdata/streaming/legend/"}),
            ),
            0,
        );
        tap
    }

    fn sent(tap: &mut Tap, frame: Value) -> Vec<Out> {
        tap.event(
            &ev(
                "Network.webSocketFrameSent",
                json!({"requestId": SOCKET, "response": {"opcode": 1, "payloadData": frame.to_string()}}),
            ),
            0,
        )
    }

    fn received(tap: &mut Tap, rows: Vec<Value>) -> Vec<Out> {
        let frame = json!({"type": "FEED_DATA", "channel": CH, "data": rows});
        tap.event(
            &ev(
                "Network.webSocketFrameReceived",
                json!({"requestId": SOCKET, "response": {"opcode": 1, "payloadData": frame.to_string()}}),
            ),
            0,
        )
    }

    #[test]
    fn only_md_rows_and_keepalives_are_heard() {
        let mut tap = opened();
        let frame = |tap: &mut Tap, text: &str, at: u64| {
            tap.event(
                &ev(
                    "Network.webSocketFrameReceived",
                    json!({"requestId": SOCKET, "response": {"opcode": 1, "payloadData": text}}),
                ),
                at,
            )
        };
        frame(
            &mut tap,
            r#"{"type":"AUTH_STATE","channel":0,"state":"AUTHORIZED"}"#,
            5,
        );
        frame(&mut tap, "not json", 6);
        assert_eq!(tap.heard(), None);
        frame(&mut tap, r#"{"type":"KEEPALIVE","channel":0}"#, 7);
        assert_eq!(tap.heard(), Some(7));
        let rows = json!({"type": "FEED_DATA", "channel": CH, "data": []}).to_string();
        frame(&mut tap, &rows, 9);
        assert_eq!(tap.heard(), Some(9));
    }

    fn candle(symbol: &str, time_ms: i64, flags: u64) -> Value {
        json!({"close": 1.0, "eventFlags": flags, "eventSymbol": symbol, "eventType": "Candle", "eventTime": 0, "high": 1.0, "impVolatility": "NaN", "low": 1.0, "open": 1.0, "openInterest": "NaN", "time": time_ms, "volume": 100.0, "vwap": 1.0, "sequence": 0, "count": 3})
    }

    fn add(symbol: &str, from: i64) -> Value {
        json!({"type": "FEED_SUBSCRIPTION", "channel": CH, "add": [{"type": "Candle", "symbol": symbol, "fromTime": from, "instrumentType": "equity"}]})
    }

    /// `symbol`'s deep series, its snapshot already ended.
    fn live(symbol: &str) -> Tap {
        let mut tap = opened();
        sent(&mut tap, add(symbol, DEEP));
        assert!(bars(&received(&mut tap, vec![candle(symbol, 0, BEGIN | END)])).is_empty());
        tap
    }

    fn deep(out: &[Out]) -> Vec<i64> {
        out.iter()
            .flat_map(|o| match o {
                Out::Deep(rows) => rows.iter().map(|r| r["time"].as_i64().unwrap()).collect(),
                _ => Vec::new(),
            })
            .collect()
    }

    fn bars(out: &[Out]) -> Vec<i64> {
        out.iter()
            .flat_map(|o| match o {
                Out::Bars(rows) => rows.iter().map(|r| r["time"].as_i64().unwrap()).collect(),
                _ => Vec::new(),
            })
            .collect()
    }

    /// A frame's `Quote`, `Trade`, `TradeETH`, `Greeks`, `Summary`, `Configuration`, `Underlying` and `Series` rows go
    /// out together, apart from its live bars; other kinds stay.
    #[test]
    fn quote_trade_greeks_summary_and_underlying_rows_go_out_as_ticks_beside_the_bars() {
        let mut tap = live(AAPL_M);
        let quote =
            json!({"askPrice": 1.1, "bidPrice": 1.0, "eventSymbol": "AAPL", "eventType": "Quote"});
        let trade = json!({"price": 1.05, "dayVolume": 10.0, "time": 1, "eventSymbol": "AAPL", "eventType": "Trade"});
        let eth = json!({"price": 1.06, "dayVolume": 11.0, "time": 2, "eventSymbol": "AAPL", "eventType": "TradeETH"});
        let summary = json!({"dayOpenPrice": 1.0, "eventSymbol": "AAPL", "eventType": "Summary"});
        let greeks = json!({"delta": 0.5, "eventSymbol": ".AAPL261224C200", "eventType": "Greeks"});
        let series = json!({"expiration": 20_450, "volatility": 0.3, "eventSymbol": "AAPL", "eventType": "Series"});
        let underlying =
            json!({"volatility": 0.2, "eventSymbol": "AAPL", "eventType": "Underlying"});
        let optstat = json!({"attachment": {"hv": 0.2}, "eventSymbol": "AAPL{type=optstat}", "eventType": "Configuration"});
        let out = received(
            &mut tap,
            vec![
                quote.clone(),
                candle(AAPL_M, 60_000, 0),
                trade.clone(),
                summary.clone(),
                greeks.clone(),
                series.clone(),
                underlying.clone(),
                optstat.clone(),
                eth.clone(),
            ],
        );
        assert_eq!(bars(&out), [60_000]);
        assert_eq!(
            out.last(),
            Some(&Out::Ticks(vec![
                quote, trade, summary, greeks, series, underlying, optstat, eth
            ]))
        );
    }

    /// A frame's `Order` rows go out together as its book; a future's rows, dated, are keyed without the exchange.
    #[test]
    fn order_rows_go_out_as_a_book_and_a_futures_rows_lose_the_exchange() {
        let mut tap = opened();
        let order = |symbol: &str, index: i64| json!({"eventType": "Order", "eventSymbol": symbol, "eventFlags": 0, "index": index, "orderSide": "BUY", "price": 1.0, "size": 1.0, "source": "GLBX"});
        let quote = json!({"askPrice": 1.25, "bidPrice": 1.0, "eventSymbol": "/MESH27:XCME", "eventType": "Quote"});
        let out = received(
            &mut tap,
            vec![order("/MESH27:XCME", 1), quote, order("AAPL", 2)],
        );
        let keyed = |rows: &[Value]| -> Vec<String> {
            rows.iter()
                .map(|r| r["eventSymbol"].as_str().unwrap().to_string())
                .collect()
        };
        match &out[..] {
            [Out::Ticks(ticks), Out::Book(book)] => {
                assert_eq!(keyed(ticks), ["/MESH27"]);
                assert_eq!(keyed(book), ["/MESH27", "AAPL"]);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_windowed_candle_is_dropped() {
        let mut tap = opened();
        assert!(sent(&mut tap, add(AAPL_M, 1_700_000_000_000)).is_empty());
        assert!(received(&mut tap, vec![candle(AAPL_M, 0, BEGIN | END)]).is_empty());
        assert!(received(&mut tap, vec![candle(AAPL_M, 60_000, 0)]).is_empty());
    }

    #[test]
    fn a_deep_snapshot_is_history_and_its_later_rows_are_live() {
        let mut tap = opened();
        assert!(sent(&mut tap, add(AAPL_M, DEEP)).is_empty());
        let snapshot = received(
            &mut tap,
            vec![
                candle(AAPL_M, 0, BEGIN),
                candle(AAPL_M, 60_000, 0),
                candle(AAPL_M, 120_000, END),
            ],
        );
        assert_eq!(snapshot.len(), 1, "one frame's rows are one Deep");
        assert_eq!(deep(&snapshot), vec![0, 60_000, 120_000]);
        assert!(bars(&snapshot).is_empty());
        let out = received(
            &mut tap,
            vec![candle(AAPL_M, 180_000, 0), candle(AAPL_M, 240_000, 0)],
        );
        assert_eq!(out.len(), 1, "one frame's rows are one Bars");
        assert_eq!(bars(&out), vec![180_000, 240_000]);
    }

    #[test]
    fn a_begin_flag_returns_a_series_to_its_snapshot() {
        let mut tap = live(AAPL_M);
        assert_eq!(
            bars(&received(&mut tap, vec![candle(AAPL_M, 60_000, 0)])),
            [60_000]
        );
        let again = received(
            &mut tap,
            vec![candle(AAPL_M, 0, BEGIN), candle(AAPL_M, 60_000, 0)],
        );
        assert_eq!(deep(&again), [0, 60_000]);
        let end = received(&mut tap, vec![candle(AAPL_M, 120_000, END)]);
        assert_eq!(deep(&end), [120_000]);
        assert_eq!(
            bars(&received(&mut tap, vec![candle(AAPL_M, 180_000, 0)])),
            [180_000]
        );
    }

    const BTC_M: &str = "BTC/USD:CXBITS{=m,a=m}";
    const MES_M: &str = "/MES:XCME{=m,tho=false,a=m,cfmc=category}";

    /// A deep series is streamed under its window key, a future's its root, at its own interval alone.
    #[test]
    fn a_deep_series_streams_its_window_key_at_its_interval() {
        let mut tap = opened();
        for symbol in [BTC_M, "BTC/USD:CXBITS{=h,a=m}", MES_M] {
            sent(&mut tap, add(symbol, DEEP));
        }
        let (minute, hour) = (Some(Interval::OneMinute), Some(Interval::Hour));
        for (symbol, interval, streams) in [
            ("BTC/USD:CXBITS", minute, Some(true)),
            ("BTC/USD:CXBITS", hour, Some(true)),
            ("/MES", minute, Some(true)),
            ("/MES", hour, Some(false)),
            ("/MES", None, Some(true)),
            ("/NQ", None, None),
        ] {
            assert_eq!(tap.streams(symbol, interval), streams, "{symbol}");
        }
    }

    #[tokio::test]
    async fn a_futures_candle_rows_reach_a_root_subscription() {
        use taji_plugin::vendor::brokerage::traits::LiveStream;
        use taji_plugin::vendor::brokerage::{BarEvent, Subject};
        use taji_plugin::vendor::types::Timeframe;

        let stream =
            crate::window::stream::WindowStream::window(crate::window::stream::tests::end());
        let mes: Subject = "continuous:@MES".parse().unwrap();
        let mut rx = stream
            .subscribe_bars(&mes, Timeframe::OneMinute, None)
            .await
            .unwrap();

        let mut tap = live(MES_M);
        for out in received(&mut tap, vec![candle(MES_M, 60_000, 0)]) {
            if let Out::Bars(rows) = out {
                stream.deliver(rows);
            }
        }
        match rx.try_recv() {
            Ok(BarEvent::Live(bar)) => {
                assert_eq!((bar.symbol.as_str(), bar.bar.time), ("@MES", 60))
            }
            other => panic!("no /MES bar: {other:?}"),
        }
    }

    /// A deep series at a hub interval is carried like a 1m one; one at no hub interval is not.
    #[test]
    fn a_five_minute_deep_series_is_carried_and_a_two_minute_one_is_not() {
        let five = "AAPL{=5m,tho=false,a=m}";
        let mut tap = opened();
        assert!(sent(&mut tap, add(five, DEEP)).is_empty());
        assert_eq!(
            deep(&received(&mut tap, vec![candle(five, 0, BEGIN | END)])),
            [0]
        );
        assert_eq!(
            bars(&received(&mut tap, vec![candle(five, 300_000, 0)])),
            [300_000]
        );
        assert_eq!(
            sent(&mut tap, json!({"type": "CHANNEL_CANCEL", "channel": CH})),
            vec![Out::Gone(vec![("AAPL".into(), Interval::FiveMinute)])]
        );

        let two = "AAPL{=2m,tho=false,a=m}";
        sent(&mut tap, add(two, DEEP));
        assert!(received(&mut tap, vec![candle(two, 0, BEGIN | END)]).is_empty());
    }

    #[test]
    fn a_remove_reset_or_cancel_ends_a_deep_series() {
        let gone = |tap: &mut Tap| received(tap, vec![candle(AAPL_M, 60_000, 0)]).is_empty();

        let mut tap = live(AAPL_M);
        sent(
            &mut tap,
            json!({"type": "FEED_SUBSCRIPTION", "channel": CH, "remove": [{"type": "Candle", "symbol": AAPL_M, "fromTime": DEEP}]}),
        );
        assert!(gone(&mut tap), "a deep remove");

        let mut tap = live(AAPL_M);
        sent(
            &mut tap,
            json!({"type": "FEED_SUBSCRIPTION", "channel": CH, "remove": [{"type": "Candle", "symbol": AAPL_M}]}),
        );
        assert!(gone(&mut tap), "a remove without fromTime");

        let mut tap = live(AAPL_M);
        sent(
            &mut tap,
            json!({"type": "FEED_SUBSCRIPTION", "channel": CH, "remove": [{"type": "Candle", "symbol": AAPL_M, "fromTime": 1_700_000_000_000_i64}]}),
        );
        assert!(!gone(&mut tap), "a windowed remove leaves the deep series");

        let mut tap = live(AAPL_M);
        sent(
            &mut tap,
            json!({"type": "FEED_SUBSCRIPTION", "channel": CH, "reset": true}),
        );
        assert!(gone(&mut tap), "a reset");

        let mut tap = live(AAPL_M);
        assert_eq!(
            sent(&mut tap, json!({"type": "CHANNEL_CANCEL", "channel": CH})),
            vec![Out::Gone(vec![("AAPL".into(), Interval::OneMinute)])]
        );
        assert!(gone(&mut tap), "a cancel");

        let mut tap = live(AAPL_M);
        assert!(
            sent(
                &mut tap,
                json!({"type": "CHANNEL_CANCEL", "channel": CH + 2})
            )
            .is_empty()
        );
        assert!(!gone(&mut tap), "another channel's cancel");
    }

    #[test]
    fn every_row_kind_a_channel_subscribes_is_recorded_per_symbol() {
        let mut tap = opened();
        let at = |tap: &mut Tap, method: &str, frame: Value, now_ms: u64| {
            tap.event(
                &ev(
                    method,
                    json!({"requestId": SOCKET, "response": {"opcode": 1, "payloadData": frame.to_string()}}),
                ),
                now_ms,
            )
        };
        let sub = |channel: u64, key: &str, kinds: &[&str], symbol: &str| {
            let list: Vec<Value> = (kinds.iter())
                .map(|kind| json!({"type": kind, "symbol": symbol}))
                .collect();
            json!({"type": "FEED_SUBSCRIPTION", "channel": channel, key: list})
        };
        let sent = "Network.webSocketFrameSent";
        at(
            &mut tap,
            sent,
            sub(CH, "add", &["Trade", "TradeETH", "Quote"], "AAPL"),
            100,
        );
        at(&mut tap, sent, sub(CH + 2, "add", &["Trade"], "SPX"), 200);
        at(&mut tap, sent, sub(CH + 2, "add", &["Quote"], "AAPL"), 250);
        let rows = json!({"type": "FEED_DATA", "channel": CH, "data": [
            {"eventType": "Quote", "eventSymbol": "AAPL", "bidPrice": 1.0},
            {"eventType": "Quote", "eventSymbol": "MSFT", "bidPrice": 1.0},
        ]});
        at(&mut tap, "Network.webSocketFrameReceived", rows, 300);
        let key = |kind, symbol: &str| (kind, symbol.to_string());
        let subs = tap.subscribed();
        assert_eq!(
            subs.since,
            HashMap::from([
                (key(Kind::Trade, "AAPL"), 100),
                (key(Kind::TradeEth, "AAPL"), 100),
                (key(Kind::Quote, "AAPL"), 100),
                (key(Kind::Trade, "SPX"), 200),
            ])
        );
        assert_eq!(
            subs.last_row,
            HashMap::from([(key(Kind::Quote, "AAPL"), 300)]),
            "a row no channel subscribes is not recorded"
        );

        at(
            &mut tap,
            sent,
            sub(CH, "remove", &["TradeETH", "Quote"], "AAPL"),
            400,
        );
        let subs = tap.subscribed();
        assert!(!subs.since.contains_key(&key(Kind::TradeEth, "AAPL")));
        assert_eq!(
            subs.since.get(&key(Kind::Quote, "AAPL")),
            Some(&250),
            "still held on the other channel"
        );
        at(
            &mut tap,
            sent,
            json!({"type": "CHANNEL_CANCEL", "channel": CH + 2}),
            500,
        );
        let subs = tap.subscribed();
        assert_eq!(subs.since, HashMap::from([(key(Kind::Trade, "AAPL"), 100)]));
        assert!(subs.last_row.is_empty());
        tap.event(
            &ev("Network.webSocketClosed", json!({"requestId": SOCKET})),
            600,
        );
        assert_eq!(tap.subscribed(), Subscribed::default());
    }

    #[test]
    fn a_closed_socket_forgets_its_series() {
        let mut tap = live(AAPL_M);
        let out = tap.event(
            &ev("Network.webSocketClosed", json!({"requestId": SOCKET})),
            0,
        );
        assert_eq!(
            out,
            vec![Out::Gone(vec![("AAPL".into(), Interval::OneMinute)])]
        );
        assert!(received(&mut tap, vec![candle(AAPL_M, 60_000, 0)]).is_empty());
        tap.event(
            &ev(
                "Network.webSocketCreated",
                json!({"requestId": SOCKET, "url": "wss://api.robinhood.com/marketdata/streaming/legend/"}),
            ),
            0,
        );
        assert!(
            received(&mut tap, vec![candle(AAPL_M, 60_000, 0)]).is_empty(),
            "a new socket of the same id holds no series"
        );
    }

    fn poll(tap: &mut Tap, method: &str, path: &str, rid: &str, now_ms: u64) -> Vec<Out> {
        tap.event(
            &ev(
                "Network.requestWillBeSent",
                json!({"requestId": rid, "request": {"url": format!("https://api.robinhood.com{path}"), "method": method}}),
            ),
            now_ms,
        )
    }

    /// `n` polls, each asked `wait` ms after the last was answered, `answer` ms after it was asked, and when the last was
    /// asked.
    fn polled(n: u64, wait: u64, answer: u64) -> (Tap, u64) {
        let (mut tap, mut now) = (Tap::default(), 0);
        for i in 0..n {
            now += if i == 0 { 0 } else { answer + wait };
            let rid = format!("g{i}");
            poll(&mut tap, "GET", "/hippo/bw/groups/?x=1", &rid, now);
            let done = ev("Network.loadingFinished", json!({"requestId": rid}));
            assert!(tap.event(&done, now + answer).is_empty());
        }
        (tap, now)
    }

    #[test]
    fn visibility_reads_the_groups_poll_wait() {
        let (tap, now) = polled(5, 5_000, 100);
        assert_eq!(tap.visible(now), Some(true));
        let (tap, now) = polled(5, 5_900, 100);
        assert_eq!(tap.visible(now), Some(false));
        let (tap, now) = polled(3, 5_000, 100);
        assert_eq!(tap.visible(now), None, "two waits");
        let (tap, now) = polled(5, 5_000, 100);
        assert_eq!(tap.visible(now + 31_000), None, "older than 30 s");

        let (mut tap, now) = polled(3, 5_000, 100);
        poll(&mut tap, "PATCH", "/hippo/bw/groups/", "p", now + 5_100);
        assert_eq!(tap.visible(now + 5_100), None, "a PATCH is no poll");
    }

    /// The page waits 5 s after each answer, so a slow one spaces its polls as a hidden page's timer would.
    #[test]
    fn a_visible_page_whose_polls_are_answered_slowly_is_visible() {
        let (tap, now) = polled(5, 5_000, 1_200);
        assert_eq!(tap.visible(now), Some(true));
        let (tap, now) = polled(5, 5_300, 700);
        assert_eq!(tap.visible(now), Some(false), "hidden");
    }

    #[test]
    fn the_legend_build_ignores_queries_and_other_hosts() {
        let script = |tap: &mut Tap, rid: &str, url: &str, kind: &str| {
            tap.event(
                &ev(
                    "Network.requestWillBeSent",
                    json!({"requestId": rid, "request": {"method": "GET", "url": url}, "type": kind}),
                ),
                0,
            )
        };
        let mut a = Tap::default();
        assert_eq!(a.legend_build(), None);
        script(
            &mut a,
            "1",
            "https://cdn.robinhood.com/app/main.js",
            "Script",
        );
        script(
            &mut a,
            "2",
            "https://robinhood.com/legend/chunk.js",
            "Script",
        );
        let mut b = Tap::default();
        script(
            &mut b,
            "1",
            "https://robinhood.com/legend/chunk.js",
            "Script",
        );
        script(
            &mut b,
            "2",
            "https://cdn.robinhood.com/app/main.js?v=2",
            "Script",
        );
        script(&mut b, "3", "https://cdn.evil.com/app/x.js", "Script");
        script(&mut b, "4", "https://notrobinhood.com/app/x.js", "Script");
        script(
            &mut b,
            "5",
            "https://cdn.robinhood.com/app/style.css",
            "Stylesheet",
        );
        assert!(a.legend_build().is_some());
        assert_eq!(a.legend_build(), b.legend_build());
        script(
            &mut b,
            "6",
            "https://cdn.robinhood.com/app/new.js",
            "Script",
        );
        assert_ne!(a.legend_build(), b.legend_build());
    }

    #[test]
    fn the_url_names_the_layout_or_the_login() {
        let id = "0b8f5c2e-1d2a-4c3b-9e7f-0123456789ab";
        assert_eq!(
            at(&format!("https://robinhood.com/legend/layout/{id}?x=1")),
            At::Layout(id.into())
        );
        assert_eq!(
            at(&format!("https://robinhood.com/legend/layout/{id}/more")),
            At::Layout(id.into())
        );
        assert_eq!(
            at("https://robinhood.com/login?redirect=/legend"),
            At::Login
        );
        assert_eq!(at("https://robinhood.com/legend/"), At::Other);
        assert_eq!(
            at(&format!("https://evil.com/legend/layout/{id}")),
            At::Other
        );
        assert_eq!(at("about:blank"), At::Other);
    }

    const ID: &str = "11111111-2222-4333-8444-555555555555";

    fn answered(tap: &mut Tap, rid: &str, kind: &str, status: u16, url: &str) -> Vec<Out> {
        tap.event(
            &ev(
                "Network.responseReceived",
                json!({"requestId": rid, "type": kind, "response": {"status": status, "url": url}}),
            ),
            0,
        )
    }

    fn finished(tap: &mut Tap, rid: &str) -> Vec<Out> {
        tap.event(&ev("Network.loadingFinished", json!({"requestId": rid})), 0)
    }

    /// The body of the read answered last.
    fn wants(tap: &Tap, rid: &str, prefix: &'static str, key: &str) -> Vec<Out> {
        vec![Out::WantBody {
            request_id: rid.into(),
            session: Some("S1".into()),
            prefix,
            key: key.into(),
            answer: tap.answers,
        }]
    }

    #[test]
    fn a_feed_body_is_asked_at_its_loading_finished_never_its_preflight() {
        let mut tap = Tap::default();
        let url = format!("https://dora.robinhood.com/feed/instrument/{ID}/?size=10");
        assert!(answered(&mut tap, "P1", "Preflight", 200, &url).is_empty());
        assert!(
            finished(&mut tap, "P1").is_empty(),
            "a preflight's body is never asked"
        );
        assert!(
            answered(&mut tap, "F1", "Fetch", 200, &url).is_empty(),
            "not before it finishes"
        );
        assert_eq!(finished(&mut tap, "F1"), wants(&tap, "F1", FEED, ID));
        assert!(finished(&mut tap, "F1").is_empty(), "asked once");

        answered(&mut tap, "F2", "Fetch", 200, &url);
        tap.event(&ev("Network.loadingFailed", json!({"requestId": "F2"})), 0);
        assert!(
            finished(&mut tap, "F2").is_empty(),
            "a failed read is forgotten"
        );
    }

    #[test]
    fn earnings_are_keyed_by_the_instrument_query_and_forex_by_its_path() {
        let mut tap = Tap::default();
        for (rid, url) in [
            (
                "E1",
                format!("https://api.robinhood.com/marketdata/earnings/?instrument={ID}"),
            ),
            (
                "E2",
                format!(
                    "https://api.robinhood.com/marketdata/earnings/?range=1y&instrument=https://api.robinhood.com/instruments/{ID}/"
                ),
            ),
            (
                "E3",
                format!(
                    "https://api.robinhood.com/marketdata/earnings/?instrument=https%3A%2F%2Fapi.robinhood.com%2Finstruments%2F{ID}%2F&range=1y"
                ),
            ),
            (
                "E4",
                format!(
                    "https://api.robinhood.com/marketdata/earnings/?instrument=%2Finstruments%2F{ID}%2f"
                ),
            ),
        ] {
            answered(&mut tap, rid, "Fetch", 200, &url);
            assert_eq!(finished(&mut tap, rid), wants(&tap, rid, EARNINGS, ID));
        }
        let url = format!("https://api.robinhood.com/marketdata/forex/fundamentals/{ID}/");
        answered(&mut tap, "X1", "Fetch", 200, &url);
        assert_eq!(finished(&mut tap, "X1"), wants(&tap, "X1", FOREX, ID));
    }

    #[test]
    fn symbol_load_bodies_are_keyed_by_their_query_or_path_id() {
        let mut tap = Tap::default();
        let api = "https://api.robinhood.com";
        for (rid, url, prefix, key) in [
            (
                "I1",
                format!("{api}/instruments/?ids={ID}"),
                INSTRUMENTS,
                ID,
            ),
            (
                "S1",
                format!("{api}/instruments/{ID}/shorting/"),
                SHORTING,
                ID,
            ),
            (
                "R1",
                format!("{api}/marketdata/equities/ssr/v1/?ids={ID}"),
                SSR,
                ID,
            ),
            (
                "A1",
                format!("{api}/arsenal/v1/futures/atc_schedule?productIds={ID}"),
                ROLLS,
                ID,
            ),
            (
                "T1",
                format!("{api}/arsenal/v1/futures/trading_sessions/{ID}/2026-12-21"),
                SESSIONS,
                ID,
            ),
        ] {
            answered(&mut tap, rid, "Fetch", 200, &url);
            assert_eq!(
                finished(&mut tap, rid),
                wants(&tap, rid, prefix, key),
                "{url}"
            );
        }
        for (rid, url) in [
            ("N1", format!("{api}/instruments/{ID}/")),
            ("N2", format!("{api}/instruments/?symbol=AAPL")),
            (
                "N3",
                format!("https://bonfire.robinhood.com/instruments/{ID}/shorting/"),
            ),
        ] {
            answered(&mut tap, rid, "Fetch", 200, &url);
            assert!(finished(&mut tap, rid).is_empty(), "{url}");
        }
    }

    #[test]
    fn a_futures_search_body_is_keyed_by_its_query_as_typed() {
        let mut tap = Tap::default();
        let kinds = "instruments,market_indexes,currency_pairs,active_futures,non_active_futures,futures_products";
        let api = "https://bonfire.robinhood.com/search/";
        for (rid, query, key) in [
            ("Q1", "mes", "mes"),
            ("Q2", "%2FMES", "/mes"),
            ("Q3", "es+h27", "es h27"),
            ("Q4", "me%", "me%"),
        ] {
            let url = format!("{api}?content_types={kinds}&query={query}");
            answered(&mut tap, rid, "Fetch", 200, &url);
            assert_eq!(
                finished(&mut tap, rid),
                wants(&tap, rid, SEARCH, key),
                "{url}"
            );
        }
        // Legend sends the list's commas percent-encoded (measured 2026-12-21).
        let (rid, query, key) = ("E1", "mnq", "mnq");
        let url = format!(
            "{api}?content_types={}&query={query}",
            kinds.replace(',', "%2C")
        );
        answered(&mut tap, rid, "Fetch", 200, &url);
        assert_eq!(
            finished(&mut tap, rid),
            wants(&tap, rid, SEARCH, key),
            "{url}"
        );
        for (rid, url) in [
            (
                "N1",
                format!("{api}?content_types=instruments,market_indexes&query=aapl"),
            ),
            ("N2", format!("{api}?content_types={kinds}&query=")),
            ("N3", format!("{api}?content_types={kinds}")),
            (
                "N4",
                format!("https://api.robinhood.com/search/?content_types={kinds}&query=mes"),
            ),
        ] {
            answered(&mut tap, rid, "Fetch", 200, &url);
            assert!(finished(&mut tap, rid).is_empty(), "{url}");
        }
    }

    #[test]
    fn an_unlisted_or_failed_read_is_not_kept() {
        let mut tap = Tap::default();
        for (rid, status, url) in [
            (
                "U1",
                200,
                format!("https://api.robinhood.com/marketdata/fundamentals/{ID}/"),
            ),
            (
                "U2",
                200,
                format!("https://api.robinhood.com/feed/instrument/{ID}/"),
            ),
            (
                "U3",
                200,
                "https://api.robinhood.com/marketdata/earnings/?symbol=X".into(),
            ),
            (
                "U4",
                200,
                "https://dora.robinhood.com/feed/instrument/".into(),
            ),
            (
                "U5",
                404,
                format!("https://dora.robinhood.com/feed/instrument/{ID}/"),
            ),
        ] {
            answered(&mut tap, rid, "Fetch", status, &url);
            assert!(finished(&mut tap, rid).is_empty(), "{url} {status}");
        }
    }

    #[test]
    fn the_newest_body_per_key_is_loaded() {
        let mut tap = Tap::default();
        assert_eq!(tap.loaded(FEED, ID), None);
        tap.body(FEED, ID.into(), 1, "{\"n\":1}".into(), 10);
        tap.body(EARNINGS, ID.into(), 2, "{\"e\":1}".into(), 11);
        tap.body(FEED, ID.into(), 3, "{\"n\":2}".into(), 20);
        assert_eq!(tap.loaded(FEED, ID), Some(("{\"n\":2}", 20)));
        assert_eq!(tap.loaded(EARNINGS, ID), Some(("{\"e\":1}", 11)));
        assert_eq!(tap.loaded(FOREX, ID), None);
        assert_eq!(tap.loaded(FEED, "other"), None);
    }

    /// A kept body past what any reader asks of it is dropped at the next body kept: a roll or a session row
    /// after a day, any other after 10 minutes.
    #[test]
    fn bodies_past_their_readers_are_dropped() {
        const DAY: u64 = 24 * 3600 * 1000;
        let mut tap = Tap::default();
        tap.body(FEED, "old".into(), 1, "{}".into(), 0);
        tap.body(ROLLS, "roll".into(), 2, "{}".into(), 0);
        tap.body(FEED, "kept".into(), 3, "{}".into(), 1);
        tap.body(EARNINGS, ID.into(), 4, "{}".into(), 600_000);
        assert_eq!(tap.loaded(FEED, "old"), Some(("{}", 0)), "10 minutes old");
        tap.body(EARNINGS, ID.into(), 5, "{}".into(), 600_001);
        assert_eq!(tap.loaded(FEED, "old"), None);
        assert_eq!(tap.loaded(FEED, "kept"), Some(("{}", 1)));
        assert_eq!(tap.loaded(ROLLS, "roll"), Some(("{}", 0)), "a day's");
        tap.body(EARNINGS, ID.into(), 6, "{}".into(), DAY + 1);
        assert_eq!(tap.loaded(ROLLS, "roll"), None);
        assert_eq!(tap.kept(FEED).count(), 0);
    }

    /// Two reads of one key fetched in parallel: the later response's body is kept whichever fetch ends last.
    #[test]
    fn an_older_responses_body_never_replaces_a_newer_ones() {
        let mut tap = Tap::default();
        let url = format!("https://dora.robinhood.com/feed/instrument/{ID}/");
        answered(&mut tap, "F1", "Fetch", 200, &url);
        answered(&mut tap, "F2", "Fetch", 200, &url);
        let mut wanted = finished(&mut tap, "F1");
        wanted.extend(finished(&mut tap, "F2"));
        for want in wanted.into_iter().rev() {
            let Out::WantBody {
                request_id, answer, ..
            } = &want
            else {
                panic!("{want:?}")
            };
            let body = format!("{{\"r\":\"{request_id}\"}}");
            tap.body(FEED, ID.into(), *answer, body, 30);
        }
        assert_eq!(tap.loaded(FEED, ID), Some(("{\"r\":\"F2\"}", 30)));
    }

    /// Live Legend `Order` rows carry no `source` field: the tap attaches the `source` from the channel's
    /// `FEED_SUBSCRIPTION` (seen live 2026-12-21 on `/MESH27:XCME`).
    #[test]
    fn order_rows_inherit_source_from_their_subscription() {
        let mut tap = Tap::default();
        tap.event(
            &ev("Network.webSocketCreated", json!({"requestId": SOCKET})),
            1,
        );
        sent(
            &mut tap,
            json!({
                "type": "FEED_SUBSCRIPTION",
                "channel": CH,
                "add": [{"type": "Order", "symbol": "/MESH27:XCME", "source": "GLBX"}],
            }),
        );
        let out = received(
            &mut tap,
            vec![json!({
                "eventType": "Order",
                "eventSymbol": "/MESH27:XCME",
                "eventFlags": 12,
                "index": "1001",
                "side": "BUY",
                "price": 6100.0,
                "size": 3,
                "time": 1_800_000_000_000_i64,
            })],
        );
        assert_eq!(out.len(), 1);
        let Out::Book(rows) = &out[0] else {
            panic!("{out:?}");
        };
        assert_eq!(rows[0]["eventSymbol"], "/MESH27");
        assert_eq!(rows[0]["source"], "GLBX");
    }
}
