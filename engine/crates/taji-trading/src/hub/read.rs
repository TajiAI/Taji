//! [`Hub::fetch`]: every product over a symbol list, or a leg set's net
//! (`docs/architecture/data.md` § How do live bars and ticks arrive?).
//!
//! Bars over a span: each class group walks the pin alone, else
//! [`Hub::source`]'s order ([`Hub::walk`]), each provider asked the symbols
//! still unanswered, the store first and the uncovered rest off the vendor in
//! its own batches, stored, then answered. A tail (bars with no `from`) is the span
//! ending at its `to` that holds its `limit` bars. Quotes now (no `from`, no
//! `limit`) walk
//! [`Hub::source`]'s order the same way, off the vendor every read, each
//! symbol one [`Pair`] as a one-row [`taji_brokerage::read::quotes_schema`]
//! batch. A `legs` word is one net part ([`read_net`]).
//! Every other product, and `dry_run` quotes, is a `Rows::Native` part per
//! symbol: the vendor's body down the same walk, or its price; but a tick span
//! (`trades`, `quotes` with a `from`) or a quote tail (`quotes` with a `limit`
//! and no `from`: the newest `limit` at or before its `to`), off the vendor
//! every read and never stored by one, is a `Rows::Batch` of its ticks (`trades_schema`, `quotes_schema`;
//! a `tape=1s` span, and a tail whose `to` the tape holds, off the store, [`super::tape`]),
//! and an option's or a future option's chain its `Rows::Batch`, stored as served
//! ([`super::options::chain_part`]), and a `details` ask its composed
//! `Rows::Batch` ([`Hub::details`]).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use serde_json::{Value, json};

use rust_decimal::Decimal;
use taji_brokerage::calendar::SessionCalendar;
use taji_brokerage::facts::Facts;
use taji_brokerage::intent::{Instrument, Leg, Side};
use taji_brokerage::read::{
    BarsMeta, OptionPrint, QuoteRow, bars_part_batch, chain_class, meta, quotes_batch, read_class,
};
use taji_brokerage::reference::option_flow;
use taji_brokerage::{
    Answer, DataProduct, EquitySession, Get, HistoricalData, InstrumentClass, Interval, Miss,
    Missing, Part, Policy, ProviderId, QuoteTick, ReadError, Rows, Source, Subject, TradeTick,
    Tried, adjustment_word,
};
use taji_types::{Adjustment, OHLCV, Timeframe};

use super::products::{ProductRefusal, Refused, Unit};
use super::series::Day;
use super::store::{Paid, Store};
use super::{History, HistoryAsk, HistoryPlane, Hub, grants, products};
#[cfg(any(test, feature = "test-support"))]
use super::{held, lock};
use super::{plugin, source, stream};
use crate::error::TradingError;
use futures_util::StreamExt;
use taji_brokerage::spread::Net;
use taji_plugin::vendor::VendorError;

/// A native read's symbols asked of the vendor at once.
const NATIVE_PARALLEL: usize = 8;

pub(crate) use taji_plugin::vendor::Pair;

/// One chunk's answer by symbol; a symbol absent is one the provider omitted.
pub(super) type Chunk = Result<HashMap<Subject, Result<Pair, ReadError>>, ReadError>;

impl Hub {
    /// `bars` over a span or a tail, or `quotes` now, over `g.symbols` down
    /// the walk at the clock: the store first, the rest off each provider,
    /// bought only under `policy.buy`, booked to `paid`. One part or one
    /// missing entry per symbol in the asked order, a bars or quote part a
    /// `Rows::Batch`; a `quotes` get with `legs` is their net, one part; every
    /// other product a `Rows::Native` part per symbol, a tick span's and an
    /// option's or future option's chain a `Rows::Batch` ([`Hub::native`]). A
    /// span drops its running bar where `g.at` is named and keeps it where not.
    ///
    /// # Errors
    /// [`fetchable`]'s; a symbol-less get's refusal; the first group's
    /// refusal when every class group is refused.
    pub async fn fetch(&self, g: &Get, policy: &Policy, paid: &Paid) -> Result<Answer, ReadError> {
        self.fetch_at(g, policy, paid, self.wall()).await
    }

    /// [`Hub::fetch`] at `now`.
    pub(super) async fn fetch_at(
        &self,
        g: &Get,
        policy: &Policy,
        paid: &Paid,
        now: i64,
    ) -> Result<Answer, ReadError> {
        fetchable(g, now)?;
        self.read_cut(g, policy, paid, g.at.is_some(), now).await
    }

    /// The equity `item`'s forming day off the first provider down the D-bars
    /// ranking that serves one: not each one's D history, which may hold no
    /// today bar where another read does. `None` on a day with no session or
    /// where none serves one; the last refusal where every serving one refused.
    ///
    /// # Errors
    /// The last provider's refusal, where every one asked refused.
    pub async fn forming_day(
        &self,
        item: &Subject,
        policy: &Policy,
    ) -> Result<Option<Day>, ReadError> {
        let (now, class) = (self.wall(), InstrumentClass::Equity);
        let Some(session) = super::trade_session(&item.key(), class, now) else {
            return Ok(None);
        };
        let ask = Get {
            timeframe: Some(Timeframe::Daily),
            ..Get::new(DataProduct::Bars, vec![item.clone()], now)
        };
        let unpinned = Policy {
            provider: None,
            ..*policy
        };
        let Ok(ranked) = self.source(&ask, products::Span::History, class, &unpinned) else {
            return Ok(None);
        };
        let (mut answered, mut refused) = (false, None);
        for provider in ranked {
            let got = match self.plugin(provider) {
                Ok(source) if !source.facts().bars_cap.is_some_and(|cap| cap.forms_day) => {
                    continue;
                }
                Ok(source) => (source.forming_day(&self.cx(provider), item, session.open))
                    .await
                    .map_err(TradingError::from),
                Err(e) => Err(e),
            };
            match got {
                Ok(Some(day)) => return Ok(Some(day)),
                Ok(None) => answered = true,
                Err(e) => {
                    log::info!("forming day {item}: {} refused: {e}", provider.wire());
                    refused = Some(refusal(
                        DataProduct::Bars,
                        provider,
                        Some(class),
                        e,
                        &[],
                        &self.unseated(),
                        now,
                    ));
                }
            }
        }
        match refused {
            Some(e) if !answered => Err(e),
            _ => Ok(None),
        }
    }

    /// [`Hub::fetch`] at `now`, `cut` whether a span answer drops its
    /// running bar: one task of its own on `policy.lane` ([`Hub::detached`]).
    pub(super) async fn read_cut(
        &self,
        g: &Get,
        policy: &Policy,
        paid: &Paid,
        cut: bool,
        now: i64,
    ) -> Result<Answer, ReadError> {
        let (g, policy, paid) = (g.clone(), *policy, paid.clone());
        self.detached(policy.lane, move |hub| async move {
            hub.read_body(&g, &policy, &paid, cut, now).await
        })
        .await
    }

    /// [`Hub::read_cut`]'s read, inside its task.
    async fn read_body(
        &self,
        g: &Get,
        policy: &Policy,
        paid: &Paid,
        cut: bool,
        now: i64,
    ) -> Result<Answer, ReadError> {
        if g.product == DataProduct::Bars {
            if let Some((rth, tape, rest)) = Rth::of(g, now, cut)? {
                let tape = Box::pin(self.read_body(&tape, policy, paid, cut, now)).await;
                let rest = match rest {
                    Some(rest) => {
                        Some(Box::pin(self.read_body(&rest, policy, paid, cut, now)).await)
                    }
                    None => None,
                };
                return rth.answered(tape, rest);
            }
            if policy.store_only {
                // On the basis a fetch would answer, as a span read is ([`super::get`]).
                let g = Get {
                    adjustment: g.adjustment.or(super::get::unasked_basis(self, g, policy)),
                    ..g.clone()
                };
                return held_bars_at(&self.store, &g, policy, cut, &self.grants(), now);
            }
            return bars(
                g,
                now,
                cut,
                self.grants(),
                move |class, asked: Vec<Subject>, span: Span| async move {
                    self.bars_on(g, policy, paid, class, &asked, &span, now)
                        .await
                },
            )
            .await;
        }
        let legs = legs_of(g);
        let quotes_now_ask = g.product == DataProduct::Quotes
            && g.from.is_none()
            && !products::quote_tail(g)
            && !policy.dry_run;
        if (legs.is_some() || quotes_now_ask)
            && let Some(refused) = quotes_refusal(g, policy)
        {
            return Err(refused);
        }
        if let Some(legs) = legs {
            return match legs {
                Ok(legs) => self
                    .priced_legs(&legs, taji_types::clock::now())
                    .await
                    .map(|net| net_answer(&legs, net)),
                Err(e) => Err(e),
            };
        }
        if quotes_now_ask {
            #[cfg(any(test, feature = "test-support"))]
            lock(&self.quote_asks).push(g.symbols.iter().map(Subject::key).collect());
            return quotes_now(
                g,
                now,
                |asked, class| self.source(asked, source::span(asked), class, policy),
                move |provider, class, symbols: Vec<Subject>| async move {
                    self.quoted(provider, class, &symbols, &g.words).await
                },
            )
            .await;
        }
        self.native(g, policy, paid).await
    }

    /// Every other product: one part per symbol (one, `symbol: None`, for a
    /// product keyed by none), its rows the product's body as `get/<product>`
    /// answers it, a tick span's its ticks, an option's or a future option's
    /// chain its typed chain;
    /// `dry_run` its price, no rows;
    /// `store_only` what the store holds ([`stored`]). Each pull names `paid`'s
    /// buyer; a buy's take its reservation.
    async fn native(&self, g: &Get, policy: &Policy, paid: &Paid) -> Result<Answer, ReadError> {
        let asks: Vec<Unit> = if g.symbols.is_empty() {
            vec![unit(g, None, policy)?]
        } else {
            g.symbols
                .iter()
                .map(|asked| unit(g, Some(asked), policy))
                .collect::<Result<_, _>>()?
        };
        let mut answer = Answer {
            product: g.product,
            parts: Vec::new(),
            missing: Vec::new(),
        };
        // The asked order is kept; the per-provider semaphores still bound each vendor.
        // Collected first: a closure held across the await is not `Send` for every lifetime.
        let reads: Vec<_> = asks
            .iter()
            .map(|asked| self.native_one(g, asked, policy, paid))
            .collect();
        let found: Vec<Result<Part, ReadError>> = futures_util::stream::iter(reads)
            .buffered(NATIVE_PARALLEL)
            .collect()
            .await;
        for (asked, found) in asks.iter().zip(found) {
            match found {
                Ok(part) => answer.parts.push(part),
                Err(error) => match asked.asked.clone() {
                    Some(symbol) => answer.missing.push(Missing {
                        product: g.product,
                        symbol,
                        timeframe: None,
                        error,
                    }),
                    None => return Err(error),
                },
            }
        }
        if answer.parts.is_empty()
            && let Some(missing) = answer.missing.first()
        {
            return Err(missing.error.clone());
        }
        Ok(answer)
    }

    /// One symbol's part of a native read: a `tape` ask's the store's alone
    /// whatever the policy ([`super::tape::read`]); its body, priced under
    /// `dry_run`, what the store holds under `store_only` ([`Hub::unheld`]
    /// where it holds none), details composed off every source; its refusal
    /// otherwise.
    async fn native_one(
        &self,
        g: &Get,
        asked: &Unit,
        policy: &Policy,
        paid: &Paid,
    ) -> Result<Part, ReadError> {
        // An unpinned listing `contracts` holds is the read's, free.
        let listed = || {
            let now = taji_types::clock::now().as_second();
            let body = super::contracts::listing(&self.store, asked, now)?;
            body["provider"].as_str().and_then(ProviderId::from_wire)
        };
        let found = if let Some(tape) = super::tape::read(asked, policy.provider, &self.store) {
            tape.map(|taped| match taped.book {
                Some(batch) => booked_part(asked, taped.body, batch),
                None => native_part(asked, taped.body),
            })
            .map_err(|e| (None, ProductRefusal::Vendor(e)))
        } else if policy.dry_run
            && let Some(provider) = policy.provider.is_none().then(listed).flatten()
        {
            Ok(priced(asked, provider, Decimal::ZERO, Source::Store))
        } else if policy.dry_run {
            match self
                .price_product(g, asked, policy.provider, policy.prefer, &self.store)
                .await
            {
                // Free, but downloads: the quote is the sets' bytes.
                Ok((provider, cost, source))
                    if asked.product == DataProduct::Holdings
                        && asked.words.contains_key("quarters") =>
                {
                    let quoted = match self.plugin(provider) {
                        Ok(source) => source
                            .download_quote(&self.cx(provider), asked)
                            .await
                            .map_err(TradingError::from),
                        Err(e) => Err(e),
                    };
                    match quoted {
                        Ok(quote) => Ok(Part {
                            rows: Rows::Native(vec![quote]),
                            ..priced(asked, provider, cost, source)
                        }),
                        Err(e) => Err((Some(provider), ProductRefusal::Vendor(e))),
                    }
                }
                found => {
                    found.map(|(provider, cost, source)| priced(asked, provider, cost, source))
                }
            }
        } else if policy.store_only {
            stored(asked, policy.provider, &self.store)
                .ok_or_else(|| (None, self.unheld(g, asked, policy)))
        } else if asked.product == DataProduct::Details {
            self.details(asked, policy.provider, g.to)
                .await
                .map(|batch| details_part(asked, batch))
                .map_err(|refused| (None, refused))
        } else {
            match self.body(g, asked, policy, paid).await {
                Ok(body) if joins_quotes(asked) => {
                    Ok(self.quotes_joined(g, asked, policy, paid, body).await)
                }
                found => found.map(|body| native_part(asked, body)),
            }
        };
        found
            .map_err(|refused| self.native_refused(asked, policy, refused))
            .and_then(|part| match (asked.product, asked.class) {
                (DataProduct::Chains, InstrumentClass::Option | InstrumentClass::FutureOption)
                    if !policy.dry_run =>
                {
                    super::options::keep_of(&g.words).and_then(|keep| {
                        let span = g.from.map(|from| (from, g.to));
                        let store = self.store.buying(paid.buyer.as_ref());
                        super::options::chain_part(part, span, &store, &keep)
                    })
                }
                _ => Ok(part),
            })
    }

    /// `refused`, a native read of `asked`'s refusal, as its [`ReadError`].
    fn native_refused(&self, asked: &Unit, policy: &Policy, refused: Refused) -> ReadError {
        let symbol = asked.symbol().unwrap_or_default();
        let mut e = walk_refusal(
            asked.product,
            asked.class,
            &symbol,
            refused,
            &self.withheld(),
            &self.unseated(),
            |product, p, class, symbol, e| {
                native_refusal(product, p, class, symbol, e, self.wall())
            },
        );
        // `TradingError::FetchFirst`'s words are a restatement's.
        if let (
            true,
            ReadError::FetchFirst {
                provider,
                from,
                to,
                reason,
                ..
            },
        ) = (policy.store_only, &mut e)
        {
            *reason = format!(
                "the store does not hold {} {} {symbol} over [{from}, {to}); fetch it first",
                provider.wire(),
                asked.product.wire()
            );
        }
        e
    }

    /// A `trades` span's `body` as its part, each print sided by the quote
    /// standing at it off the same span's `quotes`, read through the hub off
    /// any linked provider (the trades' pin first), never bought: the prints
    /// past a clamped quotes page's last second are cut, the part then
    /// `clamped`; a quotes read refused leaves the sides stated-else-tick and
    /// says why in the part's `summary` `warnings`.
    async fn quotes_joined(
        &self,
        g: &Get,
        asked: &Unit,
        policy: &Policy,
        paid: &Paid,
        mut body: Value,
    ) -> Part {
        let quotes_get = Get {
            product: DataProduct::Quotes,
            provider: None,
            session: None,
            words: BTreeMap::new(),
            limit: None,
            ..g.clone()
        };
        let quotes_ask = Unit {
            product: DataProduct::Quotes,
            words: BTreeMap::new(),
            limit: None,
            ..asked.clone()
        };
        let quotes_policy = Policy {
            provider: None,
            prefer: policy.provider.or(policy.prefer),
            buy: false,
            ..*policy
        };
        let mut read = match (self.body(&quotes_get, &quotes_ask, &quotes_policy, paid)).await {
            Ok(read) => read,
            Err(refused) => {
                let e = self.native_refused(&quotes_ask, &quotes_policy, refused);
                let why = json!(e)["reason"].as_str().unwrap_or(e.code()).to_string();
                let said = format!("quotes not read, so no side is by quote: {why}");
                let mut part = native_part(asked, body);
                if let Rows::Batch(batch) = &part.rows {
                    let said = json!({ "warnings": [said] });
                    part.rows = Rows::Batch(super::reference::summarized(batch.clone(), &said));
                }
                return part;
            }
        };
        let quotes: Vec<QuoteTick> =
            serde_json::from_value(read["quotes"].take()).unwrap_or_default();
        let second = |ns: i64| ns.div_euclid(1_000_000_000);
        let last = quotes.iter().map(|q| second(q.ts_init)).max();
        if let (true, Some(last), Some(trades)) =
            (read["clamped"] == true, last, body["trades"].as_array_mut())
        {
            let before = trades.len();
            trades.retain(|t| {
                t["ts_init"]
                    .as_str()
                    .and_then(|ns| ns.parse().ok())
                    .is_none_or(|ns| second(ns) <= last)
            });
            if trades.len() < before {
                body["clamped"] = true.into();
            }
        }
        sided_part(asked, body, &quotes)
    }

    /// A store-only miss of `ask`: `fetch_first` over the span the store
    /// lacks where the first provider [`Hub::source`] names keeps it as a
    /// range, so a replay's round is a miss, never no rows; else `NotServed`.
    fn unheld(&self, g: &Get, ask: &Unit, policy: &Policy) -> ProductRefusal {
        let now = taji_types::clock::now().as_second();
        let gap = self
            .source(g, products::Span::History, ask.class, policy)
            .ok()
            .and_then(|order| order.first().copied())
            .filter(|provider| products::kept(ask, *provider) == products::Kept::Range)
            .and_then(|provider| {
                Some((
                    provider,
                    products::uncovered(ask, provider, &self.grants(), &self.store, now)?,
                ))
            });
        match gap {
            Some((provider, (from, to))) => ProductRefusal::FetchFirst { provider, from, to },
            None => ProductRefusal::NotServed {
                product: ask.product,
                class: Some(ask.class),
                skipped: Vec::new(),
                continuous: Vec::new(),
            },
        }
    }

    /// `ask`'s body, a unit of `g`: [`Hub::answered`]'s through `contracts`
    /// ([`super::contracts::through`]), an unnamed search
    /// [`Hub::search_body`]'s, an equity listing `listings` holds whole its
    /// own, a chain at now completed with Taji's figures (a past listing is
    /// modelled at replay). Each pull names `paid`'s buyer; a buy's take its
    /// reservation.
    async fn body(
        &self,
        g: &Get,
        ask: &Unit,
        policy: &Policy,
        paid: &Paid,
    ) -> Result<Value, Refused> {
        if ask.product == DataProduct::Search && policy.provider.is_none() {
            if !products::lists(ask) {
                return self.search_body(g, ask, policy, paid).await;
            }
            if let Some(rows) = super::listings::members(&self.store, ask) {
                let body = json!({"rows": rows, "source": "listings", "fetched_at_utc": g.to});
                return Ok(products::stamped(body, ask, None));
            }
        }
        let now = taji_types::clock::now().as_second();
        let store = self.store.buying(paid.buyer.as_ref());
        let mut body =
            super::contracts::through(&self.store, ask, policy.provider.is_none(), now, || {
                self.answered(
                    g,
                    ask,
                    policy.provider,
                    policy.prefer,
                    &store,
                    (paid, policy.buy),
                )
            })
            .await?;
        if ask.product == DataProduct::Chains && ask.from.is_none() {
            let stamp = super::options::stamp_of(&body);
            super::options::complete_chain(&mut body, stamp);
        }
        Ok(body)
    }

    /// An unnamed search's body: led by `listings`, then an option's or a
    /// future's unexpired `contracts`, then what the store holds
    /// ([`products::held_first`]), naming the linked providers that chart
    /// its class (`served_by`), a vendor asked unless a listed (not delisted)
    /// row or an unexpired contract is the exact symbol, a pair's separator
    /// aside. `exact` keeps the
    /// rows whose symbol is the search and asks no vendor.
    async fn search_body(
        &self,
        g: &Get,
        ask: &Unit,
        policy: &Policy,
        paid: &Paid,
    ) -> Result<Value, Refused> {
        let search = ask.words.get("search").map_or("", String::as_str);
        let only_exact = ask
            .words
            .get("exact")
            .is_some_and(|w| w == "1" || w == "true");
        let limit = ask.limit.unwrap_or(25);
        let mut listed = super::listings::found(&self.store, ask.class, search, limit);
        let mut contracts = match ask.class {
            InstrumentClass::Future | InstrumentClass::Option => super::contracts::found(
                &self.store,
                ask.class,
                search,
                limit,
                taji_types::clock::now().as_second(),
            ),
            _ => Vec::new(),
        };
        let is = |row: &Value| {
            row["symbol"].as_str().map(super::listings::bare) == Some(super::listings::bare(search))
        };
        if only_exact {
            listed.retain(is);
            contracts.retain(is);
        }
        let named = |row: &Value| {
            (row["symbol"].as_str())
                .is_some_and(|symbol| super::listings::closeness(symbol, search) == 0)
        };
        let exact = (listed.iter()).any(|row| row["delisted"] == false && named(row))
            || contracts.iter().any(named);
        let answered = if only_exact {
            Ok(products::stamped(json!({}), ask, None))
        } else if exact {
            Err((
                None,
                ProductRefusal::NotServed {
                    product: ask.product,
                    class: Some(ask.class),
                    skipped: Vec::new(),
                    continuous: Vec::new(),
                },
            ))
        } else if policy.first {
            // Boxed: one more nested walk overflows `taji`'s `Send` check.
            futures_util::FutureExt::boxed(self.first_answered(g, ask, policy, paid)).await
        } else {
            let store = self.store.buying(paid.buyer.as_ref());
            self.answered(g, ask, None, policy.prefer, &store, (paid, policy.buy))
                .await
        };
        let mut body = products::held_first(ask, &self.store, listed, contracts, answered)?;
        if only_exact && let Some(held) = body["held"].as_array_mut() {
            held.retain(|symbol| {
                symbol.as_str().map(super::listings::bare) == Some(super::listings::bare(search))
            });
        }
        // Local rows are known at the read's instant.
        if body["fetched_at_utc"].is_null() {
            body["fetched_at_utc"] = g.to.into();
        }
        let served_by: Vec<&str> = self
            .linked()
            .into_iter()
            .filter(|p| {
                products::reads(*p)
                    .iter()
                    .any(|(class, product, _)| *class == ask.class && *product == DataProduct::Bars)
            })
            .map(ProviderId::wire)
            .collect();
        body["served_by"] = served_by.into();
        Ok(body)
    }

    /// A `first` search's vendor answer: the walk's providers asked at once,
    /// the first to answer taken, so a silent first-ranked one never holds the
    /// first rows; where every one refuses, the first-ranked one's refusal.
    /// Each ask is a read of its own, so the rest land in the store for the
    /// full read that follows rather than being dropped mid-call and asked again.
    async fn first_answered(
        &self,
        g: &Get,
        ask: &Unit,
        policy: &Policy,
        paid: &Paid,
    ) -> Result<Value, Refused> {
        let store = self.store.buying(paid.buyer.as_ref());
        let order = match self.judged(g, source::span(g), ask.class, policy) {
            Ok((order, _)) if !order.is_empty() => order,
            _ => {
                return self
                    .answered(g, ask, None, policy.prefer, &store, (paid, policy.buy))
                    .await;
            }
        };
        let hub = self.me.upgrade().expect("a hub is read through its Arc");
        let mut asks: futures_util::stream::FuturesUnordered<_> = (order.into_iter().enumerate())
            .map(|(rank, p)| {
                let (hub, g, ask, policy) = (hub.clone(), g.clone(), ask.clone(), *policy);
                let (store, paid) = (store.clone(), paid.clone());
                let read = super::gate::Read {
                    lane: policy.lane,
                    wanted: Arc::new(std::sync::atomic::AtomicBool::new(true)),
                };
                let answer = self
                    .runtime
                    .spawn(super::gate::READ.scope(read, async move {
                        let buy = (&paid, policy.buy);
                        (hub.answered(&g, &ask, Some(p), policy.prefer, &store, buy)).await
                    }));
                async move {
                    let answer = answer.await.unwrap_or_else(|_| {
                        Err((
                            Some(p),
                            ProductRefusal::Vendor(TradingError::Vendor("panicked".into())),
                        ))
                    });
                    (rank, answer)
                }
            })
            .collect();
        let mut refused = None;
        while let Some((rank, answer)) = asks.next().await {
            match answer {
                Ok(body) => return Ok(body),
                Err(e) if refused.as_ref().is_none_or(|(first, _)| rank < *first) => {
                    refused = Some((rank, e));
                }
                Err(_) => {}
            }
        }
        Err(refused.expect("a provider was asked").1)
    }

    /// One class group's bars down [`Hub::walk`]: the pin alone, else
    /// [`Hub::source`]'s order, each provider asked the symbols still
    /// unanswered in its own batches, or priced under `dry_run`. A pin that
    /// does not serve the class or the basis is each symbol's `NotServed`;
    /// nothing linked serving the class, what the store holds (a sim
    /// symbol's, [`Span::sim_held`]), the rest that refusal.
    #[allow(clippy::too_many_arguments)]
    async fn bars_on(
        &self,
        g: &Get,
        policy: &Policy,
        paid: &Paid,
        class: InstrumentClass,
        subjects: &[Subject],
        span: &Span,
        now: i64,
    ) -> Result<Vec<Result<Part, ReadError>>, ReadError> {
        let symbols: Vec<String> = subjects.iter().map(Subject::key).collect();
        let symbols = symbols.as_slice();
        // One answer never mixes equity bases: unpinned and unasked, each
        // provider's own would differ per symbol the walk routes, so the
        // answer is on one chosen before routing, judged and asked on it.
        let defaulted = (class == InstrumentClass::Equity
            && policy.provider.is_none()
            && span.adjustment.is_none())
        .then(|| {
            let unasked = Get {
                symbols: subjects.to_vec(),
                class: Some(class),
                adjustment: None,
                ..g.clone()
            };
            let ranked = self
                .judged(&unasked, source::span(&unasked), class, policy)
                .map(|(ranked, _)| ranked)
                .unwrap_or_default();
            source::unasked_basis(&ranked)
        });
        let span = &Span {
            adjustment: span.adjustment.or(defaulted),
            ..span.clone()
        };
        let asked = Get {
            symbols: subjects.to_vec(),
            adjustment: span.adjustment,
            ..g.clone()
        };
        // A pin is judged on its class and the basis alone; whether it is
        // linked, its client says (the walk's gate), but one switched off or
        // unseated is asked nothing: an unseated one may hold no facts.
        let judged = match policy.provider {
            Some(pin) if self.off().contains(&pin) => Err(source::off(pin)),
            Some(pin)
                if let Some((_, why)) = self.unseated().into_iter().find(|(q, _)| *q == pin) =>
            {
                Err(source::not_running(
                    DataProduct::Bars,
                    Some(class),
                    pin,
                    &why,
                ))
            }
            Some(pin)
                if !products::reads(pin).contains(&(
                    class,
                    DataProduct::Bars,
                    products::Span::History,
                )) =>
            {
                Err(source::not_served(
                    DataProduct::Bars,
                    Some(class),
                    vec![(pin, format!("reads no {} bars", class.wire()))],
                ))
            }
            Some(pin) => match source::basis_why_not(&asked, class, pin) {
                Some(why) => Err(source::not_served(
                    DataProduct::Bars,
                    Some(class),
                    vec![(pin, why)],
                )),
                None => Ok((vec![pin], Vec::new())),
            },
            None => self.judged(&asked, source::span(&asked), class, policy),
        };
        let judged = match (judged, policy.provider) {
            (Ok(judged), _) => judged,
            (Err(e @ ReadError::NotServed { .. }), Some(_)) => {
                return Ok(symbols.iter().map(|_| Err(e.clone())).collect());
            }
            (Err(e @ ReadError::NotServed { .. }), None) => {
                let found: Vec<Result<Part, ReadError>> = subjects
                    .iter()
                    .map(|asked| {
                        let held = match span.held(&self.store, asked, class, None)? {
                            Some(found) => Some((found, None)),
                            None if self.store.synthetic(&asked.key()) => {
                                span.sim_held(&self.store, asked, class, &e)?
                            }
                            None => None,
                        };
                        let (found, error) = held.ok_or_else(|| e.clone())?;
                        let part = bars_part(asked, class, None, span, found, g.limit, now)?;
                        Ok(Part {
                            error: part.error.or(error),
                            ..part
                        })
                    })
                    .collect();
                return if found.iter().all(Result::is_err) {
                    Err(first_refusal(&found).unwrap_or(e))
                } else {
                    Ok(found)
                };
            }
            (Err(e), _) => return Err(e),
        };
        let asks: Vec<Unit> = subjects
            .iter()
            .map(|asked| span.unit(asked, class, &g.words, policy.refresh))
            .collect();
        let histories = |provider, pending: &[usize]| -> Vec<HistoryAsk> {
            pending
                .iter()
                .map(|&i| span.history(&subjects[i], class, Some(provider)))
                .collect()
        };
        let gate = |provider| self.bars_client(provider);
        let (locked, unseated) = (self.withheld(), self.unseated());
        let refused = |refused, symbol: &String| {
            walk_refusal(
                DataProduct::Bars,
                class,
                symbol,
                refused,
                &locked,
                &unseated,
                |product, p, class, _, e| {
                    refusal(product, p, Some(class), e, &locked, &unseated, now)
                },
            )
        };
        if policy.dry_run {
            let walked = self
                .walk(
                    &asks,
                    policy.provider,
                    judged,
                    &self.store,
                    policy.buy,
                    &gate,
                    move |provider, client: Arc<dyn HistoricalData>, pending: Vec<usize>| async move {
                        let mut priced = Vec::new();
                        for (history, &i) in histories(provider, &pending).iter().zip(&pending) {
                            let gap = self.cost(history, provider, &client, policy.refresh).await;
                            priced.push(
                                gap.map(|gap| priced_bars(&subjects[i], class, provider, span, gap)),
                            );
                        }
                        priced
                    },
                    |_| false,
                )
                .await;
            return unlinked_pin(
                walked
                    .into_iter()
                    .zip(symbols)
                    .map(|(w, s)| w.map(|(_, part, _)| part).map_err(|r| refused(r, s)))
                    .collect(),
            );
        }
        let walked = self
            .walk(
                &asks,
                policy.provider,
                judged,
                &self.store,
                policy.buy,
                &gate,
                move |provider, client: Arc<dyn HistoricalData>, pending: Vec<usize>| async move {
                    let asks = histories(provider, &pending);
                    let found = self
                        .many_on(&asks, provider, &client, paid, policy.refresh)
                        .await;
                    pending
                        .iter()
                        .zip(found)
                        .map(|(&i, found)| {
                            found.map(|found| {
                                bars_part(
                                    &subjects[i],
                                    class,
                                    Some(provider),
                                    span,
                                    found,
                                    g.limit,
                                    now,
                                )
                            })
                        })
                        .collect()
                },
                |part| part.as_ref().is_ok_and(|part| part.count == 0),
            )
            .await;
        unlinked_pin(
            walked
                .into_iter()
                .zip(symbols)
                .map(|(w, s)| {
                    w.map_err(|r| refused(r, s))
                        .and_then(|(_, part, tried)| part.map(|part| Part { tried, ..part }))
                })
                .collect(),
        )
    }

    /// What `provider` charges for the span of `ask` the store does not hold
    /// (all of it under `refresh`), `None` where it holds it all.
    async fn cost(
        &self,
        ask: &HistoryAsk,
        provider: ProviderId,
        client: &Arc<dyn HistoricalData>,
        refresh: bool,
    ) -> Result<Option<Decimal>, TradingError> {
        let interval = Interval::of_item(ask.timeframe, &ask.item);
        let symbol = ask.item.key();
        let held = self
            .store
            .find(
                &symbol,
                interval,
                ask.adjustment,
                Some(provider),
                ask.session,
            )
            .filter(|_| !refresh);
        let now = taji_types::clock::now().as_second();
        let Some((from, to)) = super::uncovered_span(
            held.as_ref(),
            interval,
            provider,
            &self.grants(),
            (&symbol.to_uppercase(), ask.class()?, ask.session),
            (ask.from, ask.to),
            now,
        ) else {
            return Ok(None);
        };
        let quote = client.fetch_cost(&ask.item, ask.timeframe, from, to);
        let priced = self
            .gate(provider)?
            .call(async {
                quote.await.map_err(|e| {
                    // A source's `not_listed` stands; any other refusal is the vendor's words.
                    let words = e.to_string();
                    match self.plugin(provider).map(|s| s.error(&ask.item, e)) {
                        Ok(listed @ VendorError::NotListed { .. }) => listed,
                        _ => VendorError::Vendor(words),
                    }
                })
            })
            .await;
        // A vendor that cannot price a symbol it does not list is
        // `not_listed`, as its empty bars are.
        if matches!(priced, Err(VendorError::Vendor(_)))
            && matches!(ask.item, Subject::Instrument(_))
            && self
                .gate(provider)?
                .call(async { Ok(client.listed(&ask.item).await) })
                .await
                .ok()
                .flatten()
                == Some(false)
        {
            return Err(TradingError::NotListed { provider, symbol });
        }
        Ok(priced.map(Some)?)
    }

    /// The vendor answers quotes now on the ticks' symbol with them. Tests only.
    ///
    /// # Panics
    /// Without a tick.
    #[cfg(any(test, feature = "test-support"))]
    pub fn answer_quotes(&self, quote: Option<QuoteTick>, trade: Option<TradeTick>) {
        let symbol = quote
            .as_ref()
            .map(|q| q.symbol.clone())
            .or_else(|| trade.as_ref().map(|t| t.symbol.clone()))
            .expect("a tick");
        lock(&self.vendor_quotes).insert(symbol, (quote, trade));
    }

    /// Each quotes-now read's symbols, in order. Tests only.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn quote_asks(&self) -> Vec<Vec<String>> {
        lock(&self.quote_asks).clone()
    }

    /// One chunk off `provider`: one quote-list call where it reads one
    /// ([`plugin::Facts::quote_batch`]); an option, and every other provider,
    /// one snapshot per symbol under the ask's `words`.
    async fn quoted(
        &self,
        provider: ProviderId,
        class: InstrumentClass,
        symbols: &[Subject],
        words: &BTreeMap<String, String>,
    ) -> Chunk {
        #[cfg(any(test, feature = "test-support"))]
        {
            let held = lock(&self.vendor_quotes);
            if !held.is_empty() {
                return Ok(symbols
                    .iter()
                    .filter_map(|s| Some((s.clone(), Ok(held.get(&s.key())?.clone()))))
                    .collect());
            }
        }
        let now = super::now_ns();
        let refused = |e: TradingError| {
            if matches!(e, TradingError::PlanRefused(_)) {
                self.learn_refusal(
                    provider,
                    class,
                    DataProduct::Quotes,
                    super::products::Span::Now,
                );
            }
            refusal(
                DataProduct::Quotes,
                provider,
                Some(class),
                e,
                &self.withheld(),
                &self.unseated(),
                self.wall(),
            )
        };
        let rows = match self.plugin(provider) {
            Ok(source) if source.facts().quote_batch > 1 && class != InstrumentClass::Option => {
                (source
                    .quotes_now(&self.cx(provider), class, symbols, now)
                    .await)
                    .map_err(TradingError::from)
            }
            _ => {
                let mut rows = HashMap::new();
                for symbol in symbols {
                    let row = self
                        .quote_on(provider, symbol, words)
                        .await
                        .map_err(refused);
                    rows.insert(symbol.clone(), row);
                }
                return Ok(rows);
            }
        };
        rows.map(|rows| rows.into_iter().collect()).map_err(refused)
    }
}

/// The most symbols one request to `provider` carries
/// ([`plugin::Facts::quote_batch`]).
fn batch(provider: ProviderId) -> usize {
    plugin::facts(provider).map_or(1, |facts| facts.quote_batch)
}

/// `e` off `provider` as the read contract words it, a rate limit's wait
/// from `now`, the hub's ([`Hub::wall`]).
pub(super) fn refusal(
    product: DataProduct,
    provider: ProviderId,
    class: Option<InstrumentClass>,
    e: TradingError,
    locked: &[ProviderId],
    unseated: &[(ProviderId, String)],
    now: i64,
) -> ReadError {
    let reason = e.to_string();
    match e {
        TradingError::NoSource(why) | TradingError::PlanRefused(why) => {
            source::not_served(product, class, vec![(provider, why)])
        }
        TradingError::NoContinuous(why) => source::no_continuous(
            source::not_served(product, class, vec![(provider, why)]),
            &[provider],
        ),
        TradingError::NoStoredCredentials => match unseated.iter().find(|(q, _)| *q == provider) {
            Some((_, why)) => source::not_running(product, class, provider, why),
            None => source::not_linked(provider, locked),
        },
        TradingError::Ask(reason) => ReadError::BadAsk { reason },
        TradingError::NotListed { ref symbol, .. } => ReadError::NotListed {
            tried: Vec::new(),
            symbol: symbol.clone(),
            reason: e.to_string(),
        },
        TradingError::FetchFirst { provider, from, to } => fetch_first(provider, from, to),
        TradingError::RateLimited { retry_after_ms }
        | TradingError::RateLimitedPart { retry_after_ms, .. } => ReadError::RateLimited {
            tried: Vec::new(),
            provider,
            rest_after: Some(now.saturating_add(retry_after_ms.div_ceil(1000) as i64)),
            reason,
        },
        // The vendor's words, and the order, account and config errors a read
        // never raises.
        _ => ReadError::Vendor {
            tried: Vec::new(),
            provider,
            reason,
        },
    }
}

/// `[from, to)` to fetch from `provider` first, as the read contract words it.
fn fetch_first(provider: ProviderId, from: i64, to: i64) -> ReadError {
    ReadError::FetchFirst {
        provider,
        from,
        to,
        gaps: Vec::new(),
        quote_usd: None,
        reason: TradingError::FetchFirst { provider, from, to }.to_string(),
    }
}

/// A walk's refusal of `symbol` as the read contract words it, `vendor`
/// wording a provider's own error.
fn walk_refusal(
    product: DataProduct,
    class: InstrumentClass,
    symbol: &str,
    (provider, refused): Refused,
    locked: &[ProviderId],
    unseated: &[(ProviderId, String)],
    vendor: impl Fn(DataProduct, ProviderId, InstrumentClass, &str, TradingError) -> ReadError,
) -> ReadError {
    match refused {
        ProductRefusal::NotServed {
            product,
            class,
            skipped,
            continuous,
        } => source::no_continuous(source::not_served(product, class, skipped), &continuous),
        ProductRefusal::NotLinked(provider) => {
            match unseated.iter().find(|(q, _)| *q == provider) {
                Some((_, why)) => source::not_running(product, Some(class), provider, why),
                None => source::not_linked(provider, locked),
            }
        }
        ProductRefusal::FetchFirst { provider, from, to } => fetch_first(provider, from, to),
        ProductRefusal::Vendor(TradingError::Ask(reason)) => ReadError::BadAsk { reason },
        ProductRefusal::Vendor(e) => match provider {
            Some(provider) => vendor(product, provider, class, symbol, e),
            None => ReadError::NotListed {
                symbol: symbol.to_string(),
                reason: e.to_string(),
                tried: Vec::new(),
            },
        },
        ProductRefusal::Failed { error, tried } => with_tried(
            walk_refusal(
                product,
                class,
                symbol,
                (provider, ProductRefusal::Vendor(error)),
                locked,
                unseated,
                vendor,
            ),
            tried,
        ),
    }
}

/// `e` carrying `tried`, where its kind carries the providers tried.
fn with_tried(mut e: ReadError, tried: Vec<Tried>) -> ReadError {
    if let Some(slot) = e.tried_mut() {
        *slot = tried;
    }
    e
}

/// [`refusal`] for the vendor's own error; any other (a key a price found
/// missing, the store's words, a config) is `NotListed`, the wire's 404.
fn native_refusal(
    product: DataProduct,
    provider: ProviderId,
    class: InstrumentClass,
    symbol: &str,
    e: TradingError,
    now: i64,
) -> ReadError {
    let reason = match e {
        TradingError::Vendor(_) | TradingError::RateLimited { .. } => {
            return refusal(product, provider, Some(class), e, &[], &[], now);
        }
        TradingError::NoStoredCredentials if symbol.is_empty() => "no source for this ask".into(),
        TradingError::NoStoredCredentials => format!("no source for {symbol}"),
        TradingError::NoSource(why) => source::said(provider, &why),
        e => e.to_string(),
    };
    ReadError::NotListed {
        tried: Vec::new(),
        symbol: symbol.to_string(),
        reason,
    }
}

/// `g` refused before the walk: an `at` more than [`products::NOW_SLACK`]
/// before `now` is a [`Hub::get`]'s to read ([`fields`]).
///
/// # Errors
/// `BadAsk` naming why.
pub(super) fn fetchable(g: &Get, now: i64) -> Result<(), ReadError> {
    if g.at.is_some_and(|at| at < now - products::NOW_SLACK) {
        return Err(ReadError::BadAsk {
            reason: "a fetch reads at now; a read at an instant is get".into(),
        });
    }
    fields(g)
}

/// `g`'s `session` and `adjustment`, fields only.
///
/// # Errors
/// `BadAsk` for a `session` or `adjustment` word.
fn fields(g: &Get) -> Result<(), ReadError> {
    if g.words.contains_key("session") || g.words.contains_key("adjustment") {
        return Err(ReadError::BadAsk {
            reason: "session and adjustment are fields of a get, not words".into(),
        });
    }
    Ok(())
}

/// `g`'s words as a unit of `class` carries them: an asked session past the
/// unit's default ([`products::session`]) and its basis ride as words, as the
/// sources read them.
fn unit_words(g: &Get, class: Option<InstrumentClass>) -> BTreeMap<String, String> {
    let mut words = g.words.clone();
    let default = class.map_or(EquitySession::Regular, |class| {
        products::default_session(class, &words)
    });
    if let Some(session) = g.session.filter(|session| *session != default) {
        words.insert("session".into(), session.wire().into());
    }
    if let Some(basis) = g.adjustment {
        words.insert("adjustment".into(), adjustment_word(basis).into());
    }
    words
}

/// One item's unit of a native read: a span's `to` its own, a read at now's
/// the `to` word; each provider cuts it to its own release
/// ([`products::released_ask`]).
///
/// # Errors
/// [`ReadError::BadAsk`] for a chain of an item with no options.
pub fn unit(g: &Get, asked: Option<&Subject>, policy: &Policy) -> Result<Unit, ReadError> {
    let class = match asked.filter(|_| g.product == DataProduct::Chains) {
        Some(underlying) => chain_class(underlying).ok_or_else(|| ReadError::BadAsk {
            reason: format!(
                "{underlying}: a chain's underlying is an equity, an index or a dated future"
            ),
        })?,
        None => class_for(g, asked).ok_or_else(|| ReadError::BadAsk {
            reason: format!("get/{} names no class", g.product.wire()),
        })?,
    };
    let mut words = unit_words(g, Some(class));
    let (from, to) = match g.from {
        Some(from) => (Some(from), Some(g.to)),
        None if products::quote_tail(g) => (None, Some(g.to)),
        None => (None, words.remove("to").and_then(|to| to.parse().ok())),
    };
    Ok(Unit {
        product: g.product,
        class,
        asked: asked.cloned(),
        from,
        to,
        limit: g.limit,
        words,
        refresh: policy.refresh,
    })
}

/// `batch`, the details composed off every source ([`Hub::details`]), as
/// `ask`'s part: no one provider's.
fn details_part(ask: &Unit, batch: arrow::array::RecordBatch) -> Part {
    Part {
        tried: Vec::new(),
        symbol: ask.asked.clone(),
        class: Some(ask.class),
        provider: None,
        source: Source::Vendor,
        fetched_at_utc: Some(taji_types::clock::now().as_second()),
        through_utc: None,
        count: batch.num_rows(),
        clamped: false,
        rows: Rows::Batch(batch),
        error: None,
        cost_usd: None,
        segments: Vec::new(),
    }
}

/// `body`, a product's answer, as `ask`'s part: who it names, held or fetched;
/// a tick span's its ticks, every other the body whole.
fn native_part(ask: &Unit, body: Value) -> Part {
    sided_part(ask, body, &[])
}

/// A book tape's part: its page's `batch`, its `spans` in the batch's summary, a clamped page's
/// next from the second after its last frame's.
fn booked_part(ask: &Unit, body: Value, batch: arrow::array::RecordBatch) -> Part {
    let clamped = body["clamped"] == true;
    let through_utc = (body["last_utc"].as_i64())
        .filter(|_| clamped)
        .map(|last| last + 1);
    let rows = super::reference::summarized(batch, &json!({ "spans": body["spans"] }));
    Part {
        count: rows.num_rows(),
        through_utc,
        rows: Rows::Batch(rows),
        ..native_part(ask, body)
    }
}

/// Whether `ask` is a `trades` span asking its prints sided by quote
/// ([`Hub::quotes_joined`]).
fn joins_quotes(ask: &Unit) -> bool {
    ask.product == DataProduct::Trades
        && ask.from.is_some()
        && ask
            .words
            .get("quotes")
            .is_some_and(|w| w == "1" || w == "true")
}

/// [`native_part`], a `trades` span's prints sided against `quotes` too
/// ([`taji_brokerage::side::class_span`]).
fn sided_part(ask: &Unit, body: Value, quotes: &[QuoteTick]) -> Part {
    let provider = body["provider"].as_str().and_then(ProviderId::from_wire);
    let mut part = Part {
        symbol: ask.asked.clone(),
        class: Some(ask.class),
        provider,
        source: if body["source"] == "cache" {
            Source::Store
        } else {
            Source::Vendor
        },
        fetched_at_utc: body["fetched_at_utc"].as_i64(),
        through_utc: None,
        count: 1,
        clamped: body["clamped"] == true,
        rows: Rows::Native(Vec::new()),
        error: (provider.zip(body["error"].as_str())).map(|(provider, why)| ReadError::Vendor {
            tried: Vec::new(),
            provider,
            reason: why.to_string(),
        }),
        cost_usd: None,
        segments: serde_json::from_value(body["segments"].clone()).unwrap_or_default(),
        tried: serde_json::from_value(body["tried"].clone()).unwrap_or_default(),
    };
    part.rows = match tick_rows(ask, &body, quotes) {
        Some((batch, through)) => {
            part.count = batch.num_rows();
            part.through_utc = through;
            Rows::Batch(match &body["spans"] {
                Value::Array(_) => {
                    super::reference::summarized(batch, &json!({ "spans": body["spans"] }))
                }
                _ => batch,
            })
        }
        None => Rows::Native(vec![body]),
    };
    part
}

/// A tick span's `body` as its rows, and where the next page starts: the second
/// after the last tick's `ts_init`, a page ending on a whole second
/// ([`products::serve_ticks`]), a tape page's the second after its last row's;
/// a `trades` span's prints sided against `quotes`, a `trades` tape's seconds
/// on [`taji_brokerage::read::trades_tape_schema`]; a quote tail's, no next
/// page. `None` for a body that is neither's.
fn tick_rows(
    ask: &Unit,
    body: &Value,
    quotes: &[QuoteTick],
) -> Option<(arrow::array::RecordBatch, Option<i64>)> {
    let tail = products::unit_tail(ask);
    if !products::tick_span(ask) && !tail {
        return None;
    }
    let list = body[ask.product.wire()].clone();
    // A tape row's `ts_init` repeats while its quote stands: its page ends on
    // the row's own second.
    let taped = (body["tape"] == "1s").then(|| body["last_utc"].as_i64());
    // A tail is no page: none follows it.
    let after = |last: Option<i64>| match taped {
        Some(second) => second.map(|second| second + 1),
        None => last
            .filter(|_| !tail)
            .map(|ns| ns.div_euclid(1_000_000_000) + 1),
    };
    Some(match ask.product {
        DataProduct::Quotes => {
            let quotes: Vec<QuoteTick> = serde_json::from_value(list).ok()?;
            let rows: Vec<QuoteRow> = quotes
                .iter()
                .map(|q| QuoteRow::of_ticks(&q.symbol, Some(q.provider), Some(q), None))
                .collect();
            let last = after(quotes.iter().map(|q| q.ts_init).max());
            (quotes_batch(&rows), last)
        }
        DataProduct::OptionFlow => {
            let prints: Vec<OptionPrint> = serde_json::from_value(list).ok()?;
            let last = after(prints.iter().map(|p| p.ts_init).max());
            let rows = super::option_flow::classed(prints);
            (option_flow::to_batch(&rows).ok()?, last)
        }
        DataProduct::Trades if taped.is_some() => {
            let seconds = super::tape::trades_rows(body);
            let last = after(seconds.last().map(|s| s.ts_init));
            (taji_brokerage::read::trades_tape_batch(&seconds), last)
        }
        _ => {
            let mut trades: Vec<TradeTick> = serde_json::from_value(list).ok()?;
            let last = after(trades.iter().map(|t| t.ts_init).max());
            taji_brokerage::side::class_span(&mut trades, quotes);
            (taji_brokerage::read::trades_batch(&trades), last)
        }
    })
}

/// A `dry_run` part: `provider` sells `ask` at `cost`, no rows, `source`
/// where it would answer from.
fn priced(ask: &Unit, provider: ProviderId, cost: Decimal, source: Source) -> Part {
    Part {
        source,
        count: 0,
        rows: Rows::Native(Vec::new()),
        cost_usd: Some(cost),
        ..native_part(ask, json!({ "provider": provider.wire() }))
    }
}

/// A class group's parts, but a pin whose client does not build is the
/// group's `NotLinked`, not each symbol's.
fn unlinked_pin(
    parts: Vec<Result<Part, ReadError>>,
) -> Result<Vec<Result<Part, ReadError>>, ReadError> {
    match parts.first() {
        Some(Err(e @ ReadError::NotLinked { .. }))
            if parts
                .iter()
                .all(|p| matches!(p, Err(ReadError::NotLinked { .. }))) =>
        {
            Err(e.clone())
        }
        _ => Ok(parts),
    }
}

/// A `dry_run` bars part: `provider` sells `ask`'s gap at `gap`, no rows;
/// `None` is a span the store holds whole, so its `source`.
fn priced_bars(
    asked: &Subject,
    class: InstrumentClass,
    provider: ProviderId,
    span: &Span,
    gap: Option<Decimal>,
) -> Part {
    let empty = History {
        rows: Vec::new(),
        source: gap.map_or("cache", |_| provider.wire()).to_string(),
        adjustment: None,
        dataset_id: None,
        provenance: None,
        rest_after: None,
        spent: None,
    };
    let mut part =
        bars_part(asked, class, Some(provider), span, empty, None, 0).expect("no bars, none unfit");
    part.cost_usd = Some(gap.unwrap_or_default());
    part
}

/// A store-only native read off the first provider (`provider` where pinned)
/// whose store answers: a range its held series covers whole (pinned, a
/// [`products::tail_fresh`] product's held span and tail,
/// [`products::held_tail`]), or a now ask's newest answer stored at or before
/// its `to`, else now. Never a read-through product. `None` is
/// [`Hub::unheld`]'s miss, so an unpinned replay's round stays one.
pub(super) fn stored(ask: &Unit, provider: Option<ProviderId>, store: &Store) -> Option<Part> {
    let now = taji_types::clock::now().as_second();
    let released = |p| products::released_ask(ask, p, now);
    let body = (super::capped().into_iter())
        .map(|(p, _)| p)
        .filter(|p| provider.is_none_or(|pin| pin == *p))
        .find_map(|p| match products::kept(ask, p) {
            products::Kept::Range => {
                products::held_range(&released(p), Some(p), store).or_else(|| {
                    (provider.is_some() && products::tail_fresh(ask.product).is_some())
                        .then(|| products::held_tail(ask, p, store))
                        .flatten()
                })
            }
            products::Kept::Now => {
                let (at, mut body) = store.newest(&products::key(ask, p), ask.to.unwrap_or(now))?;
                body["source"] = "cache".into();
                body["fetched_at_utc"] = at.into();
                Some(products::stamped(body, ask, Some(p)))
            }
            products::Kept::Through => None,
        })?;
    Some(native_part(ask, body))
}

/// The class `g` is read as, and a buy of it books under: its first item's
/// ([`class_for`]).
#[must_use]
pub fn class_of(g: &Get) -> Option<InstrumentClass> {
    class_for(g, g.symbols.first())
}

/// The class `asked` is read as under `g`: [`read_class`], taken at the edge
/// ([`taji_brokerage::read::takes`]); a read of no item (a search, a market
/// feed) the class it names; `None` for a read of neither (a `series:`
/// table, the economic calendar).
pub fn class_for(g: &Get, asked: Option<&Subject>) -> Option<InstrumentClass> {
    match asked {
        Some(item) => read_class(g.product, item),
        None => g.class,
    }
}

/// `asked`'s session under `g`: its class's [`Get::session_for`]; an item of
/// no class reads the asked session, else the regular one.
pub(super) fn session_of(g: &Get, asked: &Subject) -> EquitySession {
    class_for(g, Some(asked)).map_or(g.session.unwrap_or(EquitySession::Regular), |class| {
        g.session_for(class)
    })
}

/// `g`'s asked session refused where an item's bars at `timeframe` view
/// another ([`products::item_session_refusal`]).
///
/// # Errors
/// `BadAsk` with the reason.
pub(super) fn sessioned(g: &Get, timeframe: Timeframe) -> Result<(), ReadError> {
    let Some(session) = g.session else {
        return Ok(());
    };
    for item in &g.symbols {
        let class = classed(g, item)?;
        if let Some(reason) = products::item_session_refusal(session, item, class, timeframe) {
            return Err(ReadError::BadAsk { reason });
        }
    }
    Ok(())
}

/// [`class_for`] where the read needs one.
///
/// # Errors
/// `BadAsk` for an item of no class.
pub fn classed(g: &Get, asked: &Subject) -> Result<InstrumentClass, ReadError> {
    class_for(g, Some(asked)).ok_or_else(|| ReadError::BadAsk {
        reason: format!("get/{} takes no {asked}", g.product.wire()),
    })
}

/// A bars ask's span and words, read once for every symbol.
#[derive(Clone)]
pub(super) struct Span {
    timeframe: Timeframe,
    /// Drop a bar still forming at the read ([`super::shown_forming`]).
    cut: bool,
    /// A tail's `limit`: the newest rows, not the first.
    tail: Option<usize>,
    /// A span's `limit`: its first rows, the store read no further.
    page: Option<usize>,
    /// A span's; a tail's is each symbol's ([`Self::bounds`]).
    from: i64,
    to: i64,
    /// The read's clock: a cut tail counts its bars to the running one.
    now: i64,
    /// The read; each class's session is its [`Get::session_for`].
    ask: Get,
    adjustment: Option<Adjustment>,
    /// The plans a tail's provider ceiling is read under ([`super::ceiling`]).
    grants: grants::Grants,
}

impl Span {
    /// `g`'s span at `now`: a span from its `from`; else the tail of `limit`
    /// bars ending at its `to`.
    fn of(g: &Get, now: i64) -> Result<Self, ReadError> {
        let bad = |reason: String| ReadError::BadAsk { reason };
        let (timeframe, from, to, tail) = match (g.timeframe, g.from, g.limit) {
            (Some(timeframe), Some(from), _) => (timeframe, from, g.to, None),
            (Some(timeframe), None, Some(limit)) => (timeframe, g.to, g.to, Some(limit)),
            (Some(_), None, None) => return Err(bad("a tail takes a limit".into())),
            (None, ..) => return Err(bad("bars take a timeframe and a span or a tail".into())),
        };
        if g.symbols.is_empty() {
            return Err(bad("bars take symbols".into()));
        }
        if let Some(item) = g
            .symbols
            .iter()
            .find(|s| s.class().is_none() || matches!(s, Subject::Parent { .. }))
        {
            return Err(bad(format!(
                "{item}: bars are an instrument's, a continuous future's or a spread's"
            )));
        }
        let takes = DataProduct::Bars.takes();
        if let Some(word) = g.words.keys().find(|w| !takes.contains(&w.as_str())) {
            return Err(bad(format!("bars take {}; not {word}", takes.join(", "))));
        }
        sessioned(g, timeframe)?;
        Ok(Self {
            timeframe,
            cut: true,
            tail,
            page: if tail.is_none() { g.limit } else { None },
            from,
            to,
            now,
            ask: g.clone(),
            adjustment: g.adjustment,
            grants: grants::Grants::default(),
        })
    }

    /// `asked`'s ask as the product path words it, its session past the
    /// unit's default and its basis words as the sources read them: what
    /// [`Hub::walk`] prices a metered provider's uncovered span off.
    fn unit(
        &self,
        asked: &Subject,
        class: InstrumentClass,
        words: &BTreeMap<String, String>,
        refresh: bool,
    ) -> Unit {
        let symbol = &asked.key();
        let mut words = words.clone();
        words.insert("timeframe".into(), self.timeframe.to_string());
        let session = self.ask.session_for(class);
        if session != products::default_session(class, &words) {
            words.insert("session".into(), session.wire().into());
        }
        if let Some(basis) = self.adjustment {
            words.insert("adjustment".into(), adjustment_word(basis).into());
        }
        Unit {
            product: DataProduct::Bars,
            class,
            asked: Some(asked.clone()),
            from: Some(self.bounds(symbol, class, None).0),
            to: Some(self.bounds(symbol, class, None).1),
            limit: None,
            words,
            refresh,
        }
    }

    /// `asked`'s rows off `store` alone, `provider`'s series where named: a
    /// span one series covers whole ([`super::held_of`]); a tail the series'
    /// newest before its end, at any age.
    ///
    /// # Errors
    /// A held row that does not read ([`super::unreadable`]).
    fn held(
        &self,
        store: &Store,
        asked: &Subject,
        class: InstrumentClass,
        provider: Option<ProviderId>,
    ) -> Result<Option<History>, ReadError> {
        let history = self.history(asked, class, provider);
        let symbol = &history.item.key();
        let (tf, to) = (history.timeframe, history.to);
        let interval = Interval::of_item(tf, &history.item);
        let (basis, session) = (history.adjustment, history.session);
        let find = |span| store.find_over(symbol, interval, basis, provider, session, span);
        let Some(limit) = self.tail else {
            let p = find(Some((history.from, to)));
            return super::held_of(&history, p.as_ref(), provider, store);
        };
        let Some(p) = find(None) else {
            return Ok(None);
        };
        let Some(end) = p.held().iter().rev().find(|(start, _)| *start < to) else {
            return Ok(None);
        };
        let end = end.1.min(to);
        let from = super::tail_start(symbol, class, tf, self.ask.session_for(class), limit, end);
        let rows = store
            .read(&p, tf, from, end)
            .map_err(|why| super::unreadable(&p, provider, &why))?;
        let rows = self.whole((symbol, class), rows, end);
        Ok((!rows.is_empty()).then(|| super::answer_of(&p, rows, "cache".into())))
    }

    /// A sim symbol's span as the store alone holds it, as a vendor answers
    /// one: from the first day it holds and, where it holds less than the
    /// span past that, the rows it holds with `refused` as the partial
    /// answer's error. No vendor is asked a sim symbol ([`Hub::source`]).
    ///
    /// # Errors
    /// A held row that does not read ([`super::unreadable`]).
    fn sim_held(
        &self,
        store: &Store,
        asked: &Subject,
        class: InstrumentClass,
        refused: &ReadError,
    ) -> Result<Option<(History, Option<ReadError>)>, ReadError> {
        let history = self.history(asked, class, None);
        let interval = Interval::of_item(history.timeframe, &history.item);
        let Some(p) = store.find_over(
            &history.item.key(),
            interval,
            history.adjustment,
            None,
            history.session,
            Some((history.from, history.to)),
        ) else {
            return Ok(None);
        };
        let Some(&(first, _)) = p.held().first() else {
            return Ok(None);
        };
        let from = first.max(history.from);
        let held = HistoryAsk {
            from,
            ..history.clone()
        };
        if let Some(found) = super::held_of(&held, Some(&p), None, store)? {
            return Ok(Some((found, None)));
        }
        let rows = match history.limit {
            Some(limit) => store.read_page(&p, history.timeframe, from, history.to, limit),
            None => store.read(&p, history.timeframe, from, history.to),
        }
        .map_err(|why| super::unreadable(&p, None, &why))?;
        Ok((!rows.is_empty()).then(|| {
            let found = super::answer_of(&p, rows, "cache".into());
            (found, Some(refused.clone()))
        }))
    }

    /// `symbol`'s `(from, to)`: a span's own; a tail's `limit` bars off its
    /// calendar ([`super::tail_start`]) up to the newest bar the answer may
    /// hold at `to` (never past now, nor `provider`'s ceiling), so they are
    /// closed ones where the read cuts ([`super::newest_end`]); uncut, one
    /// bar more, which [`bars_part`] trims to `limit`.
    fn bounds(
        &self,
        symbol: &str,
        class: InstrumentClass,
        provider: Option<ProviderId>,
    ) -> (i64, i64) {
        let Some(limit) = self.tail else {
            return (self.from, self.to);
        };
        let ceiling = provider.map_or(i64::MAX, |p| {
            super::ceiling(p, class, &self.grants, self.now)
        });
        let clock = self.to.min(self.now).min(ceiling);
        let (tf, session) = (self.timeframe, self.ask.session_for(class));
        // The forming bar is the wall clock's alone: a `to` before now, past
        // the slack a defaulted `to` arrives with, is cut.
        let cut = self.cut || self.to < self.now - products::NOW_SLACK;
        let to = super::newest_end(symbol, class, tf, session, clock, cut);
        // Uncut, the newest bar counted may be forming, which a vendor's
        // history may not hold (Yahoo's D): without the spare the tail is
        // one short.
        let limit = if cut { limit } else { limit + 1 };
        (super::tail_start(symbol, class, tf, session, limit, to), to)
    }

    /// [`super::store::knowable::whole`] of this span. A daily tail's reach is
    /// already its newest closed session's ([`super::newest_end`]).
    fn whole(
        &self,
        (symbol, class): (&str, InstrumentClass),
        rows: Vec<OHLCV>,
        reach: i64,
    ) -> Vec<OHLCV> {
        let (tf, session) = (self.timeframe, self.ask.session_for(class));
        if self.tail.is_some() && !tf.is_intraday() {
            return rows;
        }
        super::store::knowable::whole(tf, symbol, class, session, rows, reach, self.now)
    }

    /// `asked`'s ask, on its basis ([`source::bars_basis`]).
    fn history(
        &self,
        asked: &Subject,
        class: InstrumentClass,
        provider: Option<ProviderId>,
    ) -> HistoryAsk {
        let (from, to) = self.bounds(&asked.key(), class, provider);
        HistoryAsk {
            item: asked.clone(),
            timeframe: self.timeframe,
            from,
            to,
            adjustment: source::bars_basis(self.adjustment, Some(class), provider),
            session: self.ask.session_for(class),
            limit: self.page,
        }
    }
}

/// One class group's answer: a part or refusal per symbol, or the group's own
/// refusal.
type Grouped = Result<Vec<Result<Part, ReadError>>, ReadError>;

/// A bars read: `g.symbols` grouped by class (and by a vendor's own symbology,
/// which routes alone), each group through `group`, assembled in the asked
/// order, each part and miss echoing its item; `cut` drops each running bar;
/// a tail's provider ceiling is read under `grants`.
/// A spread is read as its legs, each an option, and folded by [`net_bars`]:
/// no provider serves a spread as such. A leg's refusal is the spread's.
async fn bars<F: Future<Output = Grouped>>(
    g: &Get,
    now: i64,
    cut: bool,
    grants: grants::Grants,
    mut group: impl FnMut(InstrumentClass, Vec<Subject>, Span) -> F,
) -> Result<Answer, ReadError> {
    let span = Span {
        cut,
        grants,
        ..Span::of(g, now)?
    };
    let leg = |leg: &Leg| Subject::Instrument(leg.instrument.clone());
    let legs: Vec<Subject> = (g.symbols.iter())
        .filter_map(|asked| match asked {
            Subject::Spread(legs) => Some(legs.iter().map(leg)),
            _ => None,
        })
        .flatten()
        .collect();
    type Key = (InstrumentClass, Option<&'static str>);
    let mut groups: Vec<(Key, Vec<Subject>)> = Vec::new();
    let mut add = |class: InstrumentClass, asked: Subject| {
        let key = (class, taji_plugin::vendor::read::symbology(&asked));
        match groups.iter_mut().find(|(held, _)| *held == key) {
            Some((_, held)) if held.contains(&asked) => {}
            Some((_, held)) => held.push(asked),
            None => groups.push((key, vec![asked])),
        }
    };
    for asked in &g.symbols {
        match asked {
            Subject::Spread(spread) => {
                for one in spread {
                    add(InstrumentClass::Option, leg(one));
                }
            }
            _ => add(classed(g, asked)?, asked.clone()),
        }
    }
    let classes = groups.len();
    let mut answered: HashMap<Subject, Part> = HashMap::new();
    let mut missed: HashMap<Subject, ReadError> = HashMap::new();
    let mut refused = Vec::new();
    for ((class, _), subjects) in groups {
        match group(class, subjects.clone(), span.clone()).await {
            Ok(found) => {
                for (asked, found) in subjects.into_iter().zip(found) {
                    match found {
                        Ok(part) => {
                            answered.insert(asked, part);
                        }
                        Err(e) => {
                            missed.insert(asked, e);
                        }
                    }
                }
            }
            Err(e) => {
                missed.extend(subjects.into_iter().map(|s| (s, e.clone())));
                refused.push(e);
            }
        }
    }
    if answered.is_empty() && refused.len() == classes {
        return Err(refused.swap_remove(0));
    }
    let mut parts = Vec::new();
    let mut missing = Vec::new();
    let mut miss = |asked: &Subject, error| {
        missing.push(Missing {
            product: DataProduct::Bars,
            symbol: asked.clone(),
            timeframe: Some(span.timeframe),
            error,
        });
    };
    for asked in &g.symbols {
        if let Subject::Spread(spread) = asked {
            let found: Result<Vec<Part>, ReadError> = spread
                .iter()
                .map(|one| {
                    let one = leg(one);
                    answered.get(&one).cloned().ok_or_else(|| {
                        missed.get(&one).cloned().unwrap_or_else(|| {
                            source::unlinked(DataProduct::Bars, Some(InstrumentClass::Option))
                        })
                    })
                })
                .collect();
            match found.and_then(|found| net_bars(asked, spread, found)) {
                Ok(part) => parts.push(part),
                Err(error) => miss(asked, error),
            }
            continue;
        }
        // A leg's part stays for its spread.
        let shared = legs.contains(asked);
        if let Some(part) = take(&mut answered, asked, shared) {
            parts.push(part);
        } else if let Some(error) = take(&mut missed, asked, shared) {
            miss(asked, error);
        }
    }
    Ok(Answer {
        product: DataProduct::Bars,
        parts,
        missing,
    })
}

/// `asked`'s entry of `held`, left there where `shared`.
fn take<T: Clone>(held: &mut HashMap<Subject, T>, asked: &Subject, shared: bool) -> Option<T> {
    if shared {
        held.get(asked).cloned()
    } else {
        held.remove(asked)
    }
}

/// The legs' parts as `asked`'s: a flat bar (`o = h = l = c`) of
/// Σ ±ratio × close at every `t` each leg has a row at, a buy plus and a sell
/// minus, `v` 0, knowable when its last leg is; a `t` any leg lacks is
/// dropped. The first leg's stamps, the earliest `through_utc`, clamped where
/// any leg was.
///
/// # Errors
/// A net no bars column carries.
fn net_bars(asked: &Subject, legs: &[Leg], parts: Vec<Part>) -> Result<Part, ReadError> {
    let closes: Vec<BTreeMap<i64, (Decimal, i64)>> = parts
        .iter()
        .map(|part| match &part.rows {
            Rows::Batch(batch) => taji_brokerage::read::ohlcv(batch)
                .iter()
                .zip(taji_brokerage::read::knowable(batch))
                .map(|(bar, known)| (bar.time, (bar.close, known)))
                .collect(),
            _ => BTreeMap::new(),
        })
        .collect();
    let mut bars = Vec::new();
    let mut known = Vec::new();
    for &t in closes.first().map(BTreeMap::keys).into_iter().flatten() {
        let Some(net) = legs
            .iter()
            .zip(&closes)
            .try_fold(Decimal::ZERO, |net, (leg, closes)| {
                let leg_px = Decimal::from(leg.ratio) * closes.get(&t)?.0;
                Some(match leg.side {
                    Side::Buy => net + leg_px,
                    Side::Sell => net - leg_px,
                })
            })
        else {
            continue;
        };
        bars.push(OHLCV {
            time: t,
            open: net,
            high: net,
            low: net,
            close: net,
            volume: Decimal::ZERO,
            vwap: None,
            ..OHLCV::default()
        });
        known.push(
            closes
                .iter()
                .filter_map(|leg| Some(leg.get(&t)?.1))
                .max()
                .expect("every leg closes at t"),
        );
    }
    let through_utc = parts.iter().filter_map(|part| part.through_utc).min();
    let clamped = parts.iter().any(|part| part.clamped);
    let error = parts.iter().find_map(|part| part.error.clone());
    let cost_usd = parts
        .iter()
        .filter_map(|part| part.cost_usd)
        .reduce(|a, b| a + b);
    let first = parts
        .into_iter()
        .next()
        .expect("a spread has two legs or more");
    let (timeframe, adjustment) = match &first.rows {
        Rows::Batch(batch) => (
            meta::timeframe(batch).unwrap_or(Timeframe::OneMinute),
            meta::of(batch, meta::ADJUSTMENT).map(str::to_string),
        ),
        _ => (Timeframe::OneMinute, None),
    };
    let bars_meta = BarsMeta {
        symbol: asked.key(),
        provider: first.provider,
        timeframe,
        adjustment,
        dataset_id: None,
    };
    let batch = bars_part_batch(&bars_meta, &bars, &known)
        .map_err(|reason| unpriced(first.provider, reason))?;
    Ok(Part {
        symbol: Some(asked.clone()),
        class: Some(InstrumentClass::Option),
        through_utc,
        count: bars.len(),
        clamped,
        rows: Rows::Batch(batch),
        error,
        cost_usd,
        ..first
    })
}

/// The tier a future's RTH bars at `tf` fold from: 1m where `tf` reads 1m on
/// `cal` (CME crypto's 17:02 open), else 5m, the one tier RTH's 16:15 and
/// 14:20 closes tile.
pub(super) fn rth_base(tf: Timeframe, cal: Option<SessionCalendar>) -> Timeframe {
    if Interval::of(tf, cal) == Interval::OneMinute {
        Timeframe::OneMinute
    } else {
        Timeframe::FiveMinute
    }
}

/// An intraday bars read naming `regular` that holds a future: its RTH view,
/// which no store, ledger or vendor sees. Its futures read their `extended`
/// Globex tape at [`rth_base`], folded here into RTH bars; its other items
/// read as asked.
pub struct Rth {
    asked: Get,
    futures: Vec<Subject>,
    rest: Vec<Subject>,
    /// A tail's `[from, to)` per future, as [`Span::bounds`] counts it.
    bounds: HashMap<Subject, (i64, i64)>,
    cut: bool,
    now: i64,
}

impl Rth {
    /// `g`'s peel at `now`, `cut` whether its running bar is dropped: the
    /// view, its futures' tape read and the read of the rest, `None` where
    /// there is none. `None` for any other read.
    ///
    /// # Errors
    /// [`Span::of`]'s refusal of a read it peels: below the peel a future's
    /// `regular` would read its Globex tape.
    pub fn of(g: &Get, now: i64, cut: bool) -> Result<Option<(Self, Get, Option<Get>)>, ReadError> {
        let Some(tf) = g.timeframe.filter(|tf| tf.is_intraday()) else {
            return Ok(None);
        };
        if g.product != DataProduct::Bars || g.session != Some(EquitySession::Regular) {
            return Ok(None);
        }
        let (futures, rest): (Vec<Subject>, Vec<Subject>) = (g.symbols.iter().cloned())
            .partition(|item| item.class() == Some(InstrumentClass::Future));
        if futures.is_empty() {
            return Ok(None);
        }
        Span::of(g, now)?;
        // One tape read: 1m tiles every root's RTH where any one needs it.
        let base = if (futures.iter())
            .any(|item| rth_base(tf, SessionCalendar::of_item(item)) == Timeframe::OneMinute)
        {
            Timeframe::OneMinute
        } else {
            Timeframe::FiveMinute
        };
        let (session, future) = (EquitySession::Regular, InstrumentClass::Future);
        let mut bounds = HashMap::new();
        let (from, to) = match (g.from, g.limit) {
            (Some(from), _) => (from, g.to),
            (None, Some(limit)) => {
                let (cut, clock) = (cut || g.to < now - products::NOW_SLACK, g.to.min(now));
                for item in &futures {
                    let key = item.key();
                    // Not `newest_end`: past the close its bar start is on the UTC
                    // grid, before the short last bar (16:00-16:15 at 30m).
                    let to = if cut {
                        super::store::knowable::tail_end(tf, &key, future, session, clock, clock)
                    } else {
                        clock
                    };
                    let from = super::tail_start(&key, future, tf, session, limit, to);
                    bounds.insert(item.clone(), (from, to));
                }
                let from = bounds.values().map(|b| b.0).min().unwrap_or(g.to);
                (from, bounds.values().map(|b| b.1).max().unwrap_or(g.to))
            }
            (None, None) => return Ok(None),
        };
        let tape = Get {
            symbols: futures.clone(),
            timeframe: Some(base),
            session: Some(EquitySession::Extended),
            limit: None,
            from: Some(from),
            to,
            ..g.clone()
        };
        let rth = Self {
            asked: g.clone(),
            futures,
            rest: rest.clone(),
            bounds,
            cut,
            now,
        };
        let rest = (!rest.is_empty()).then(|| Get {
            symbols: rest,
            ..g.clone()
        });
        Ok(Some((rth, tape, rest)))
    }

    fn timeframe(&self) -> Timeframe {
        self.asked.timeframe.unwrap_or(Timeframe::OneMinute)
    }

    /// `sym`'s tape `rows` as its RTH bars, each with its knowable, and
    /// whether a span's `limit` cut them. A tail keeps its `[from, to)`, then
    /// its newest `limit`; a span the bars from `from` knowable by its reach
    /// (`to`, now and `at`), the running one too where nothing cuts and it
    /// reads to now, then its first `limit`.
    fn rows(&self, sym: &Subject, rows: &[OHLCV]) -> (Vec<(OHLCV, i64)>, bool) {
        let (g, tf, key) = (&self.asked, self.timeframe(), sym.key());
        let (session, future) = (EquitySession::Regular, InstrumentClass::Future);
        let mut known = super::store::knowable::stamps(tf, &key, future, session);
        let folded = super::aggregate_session(rows, tf, &key, future, session)
            .into_iter()
            .map(|bar| (bar, known(bar.time)));
        if let Some(&(from, to)) = self.bounds.get(sym) {
            let kept: Vec<_> = folded
                .filter(|(bar, _)| (from..to).contains(&bar.time))
                .collect();
            let skip = kept.len().saturating_sub(g.limit.unwrap_or(usize::MAX));
            return (kept.into_iter().skip(skip).collect(), false);
        }
        let from = g.from.unwrap_or(i64::MIN);
        let reach = g.to.min(self.now).min(g.at.unwrap_or(i64::MAX));
        let mut kept: Vec<(OHLCV, i64)> = Vec::new();
        let mut running = None;
        for (bar, k) in folded.filter(|(bar, _)| bar.time >= from) {
            if k <= reach {
                kept.push((bar, k));
                running = None;
            } else {
                running = Some((bar, k));
            }
        }
        // Uncut to now, the newest bar is kept forming.
        if !self.cut && g.to >= self.now {
            kept.extend(running);
        }
        let limit = g.limit.unwrap_or(usize::MAX);
        let clamped = kept.len() > limit;
        kept.truncate(limit);
        (kept, clamped)
    }

    /// `tape`'s parts folded into RTH parts, as [`net_bars`] rebuilds one.
    ///
    /// # Errors
    /// A bar no bars column carries ([`unpriced`]).
    pub(super) fn fold(&self, tape: Answer) -> Result<Answer, ReadError> {
        let tf = self.timeframe();
        let mut parts = Vec::with_capacity(tape.parts.len());
        for part in tape.parts {
            let (Some(sym), Rows::Batch(batch)) = (part.symbol.clone(), &part.rows) else {
                parts.push(part);
                continue;
            };
            let (rows, clamped) = self.rows(&sym, &taji_brokerage::read::ohlcv(batch));
            let (bars, known): (Vec<OHLCV>, Vec<i64>) = rows.into_iter().unzip();
            let bars_meta = BarsMeta {
                symbol: sym.key(),
                provider: part.provider,
                timeframe: tf,
                adjustment: meta::of(batch, meta::ADJUSTMENT).map(str::to_string),
                dataset_id: meta::of(batch, meta::DATASET_ID).map(str::to_string),
            };
            let batch = bars_part_batch(&bars_meta, &bars, &known)
                .map_err(|reason| unpriced(part.provider, reason))?;
            parts.push(Part {
                through_utc: known.last().map(|k| (*k).min(self.now)),
                count: bars.len(),
                clamped,
                rows: Rows::Batch(batch),
                ..part
            });
        }
        let missing = (tape.missing.into_iter())
            .map(|missing| Missing {
                timeframe: Some(tf),
                ..missing
            })
            .collect();
        Ok(Answer {
            product: DataProduct::Bars,
            parts,
            missing,
        })
    }

    /// The folded futures' answer and the rest's as the asked read's: parts in
    /// the asked order, `missing` the two concatenated.
    pub(super) fn merge(&self, folded: Answer, rest: Option<Answer>) -> Answer {
        let (mut parts, mut missing) = (folded.parts, folded.missing);
        if let Some(rest) = rest {
            parts.extend(rest.parts);
            missing.extend(rest.missing);
        }
        let order =
            |part: &Part| (self.asked.symbols.iter()).position(|s| part.symbol.as_ref() == Some(s));
        parts.sort_by_key(order);
        Answer {
            product: DataProduct::Bars,
            parts,
            missing,
        }
    }

    /// [`Self::merge`] of two reads that may refuse, as [`bars`] merges class
    /// groups: a side's refusal is each of its items' `missing` entry; both
    /// refused, the tape's refusal.
    ///
    /// # Errors
    /// Both sides' refusal, else [`Self::fold`]'s.
    pub(super) fn answered(
        &self,
        tape: Result<Answer, ReadError>,
        rest: Option<Result<Answer, ReadError>>,
    ) -> Result<Answer, ReadError> {
        let refused = |items: Vec<&Subject>, error: ReadError| Answer {
            product: DataProduct::Bars,
            parts: Vec::new(),
            missing: (items.into_iter())
                .map(|symbol| Missing {
                    product: DataProduct::Bars,
                    symbol: symbol.clone(),
                    timeframe: Some(self.timeframe()),
                    error: error.clone(),
                })
                .collect(),
        };
        let folded = match (tape, &rest) {
            (Err(e), None | Some(Err(_))) => return Err(e),
            (Err(e), Some(Ok(_))) => refused(self.futures.iter().collect(), e),
            (Ok(tape), _) => self.fold(tape)?,
        };
        let rest = rest.map(|rest| rest.unwrap_or_else(|e| refused(self.rest.iter().collect(), e)));
        Ok(self.merge(folded, rest))
    }

    /// [`Self::answered`] of two gets ([`super::get::answer`]'s shape): a
    /// side's miss is the read's, a side's refusal its items' `missing`.
    ///
    /// # Errors
    /// As [`Self::answered`].
    pub fn got(
        &self,
        tape: Result<Result<Answer, Miss>, ReadError>,
        rest: Option<Result<Result<Answer, Miss>, ReadError>>,
    ) -> Result<Result<Answer, Miss>, ReadError> {
        let unmissed = |side| match side {
            Ok(Ok(answer)) => Ok(Ok(answer)),
            Ok(Err(miss)) => Err(miss),
            Err(refused) => Ok(Err(refused)),
        };
        match (unmissed(tape), rest.map(unmissed)) {
            (Ok(tape), None) => self.answered(tape, None).map(Ok),
            (Ok(tape), Some(Ok(rest))) => self.answered(tape, Some(rest)).map(Ok),
            (tape, rest) => Ok(Err(super::get::missed(
                [tape.err(), rest.and_then(Result::err)]
                    .into_iter()
                    .flatten()
                    .collect(),
            ))),
        }
    }
}

/// A row no Arrow column carries: its vendor's data refused, naming it.
pub fn unpriced(provider: Option<ProviderId>, reason: String) -> ReadError {
    match provider {
        Some(provider) => ReadError::Vendor {
            tried: Vec::new(),
            provider,
            reason,
        },
        None => ReadError::BadAsk { reason },
    }
}

/// Bars of `g` off `store` alone, never a vendor: [`Policy::store_only`]'s
/// read, and a plane's with no hub behind it ([`Span::held`]); a group holding
/// none is refused whole. `cut` drops each running bar; `g.at` is not read.
/// No plan is known here: a hub's own read is [`held_bars_at`].
///
/// # Errors
/// As [`Hub::fetch`].
pub fn held_bars(store: &Store, g: &Get, policy: &Policy, cut: bool) -> Result<Answer, ReadError> {
    let now = taji_types::clock::now().as_second();
    held_bars_at(store, g, policy, cut, &grants::Grants::default(), now)
}

/// [`held_bars`] at `now`, a tail's provider ceiling read under `grants`.
///
/// # Errors
/// As [`Hub::fetch`].
pub fn held_bars_at(
    store: &Store,
    g: &Get,
    policy: &Policy,
    cut: bool,
    grants: &grants::Grants,
    now: i64,
) -> Result<Answer, ReadError> {
    use futures_util::FutureExt;
    if let Some((rth, tape, rest)) = Rth::of(g, now, cut)? {
        let tape = held_bars_at(store, &tape, policy, cut, grants, now);
        let rest = rest.map(|rest| held_bars_at(store, &rest, policy, cut, grants, now));
        return rth.answered(tape, rest);
    }
    fields(g)?;
    // Nothing here waits, so the future is ready on its first poll.
    bars(
        g,
        now,
        cut,
        grants.clone(),
        |class, asked: Vec<Subject>, span: Span| {
            let found: Vec<Result<Part, ReadError>> = asked
                .iter()
                .map(|asked| {
                    let symbol = asked.key();
                    span.held(store, asked, class, policy.provider)
                        .and_then(|found| {
                            found.ok_or_else(|| ReadError::NotServed {
                                tried: Vec::new(),
                                product: DataProduct::Bars,
                                class: Some(class),
                                skipped: Vec::new(),
                                reason: format!("no source for {symbol}"),
                            })
                        })
                        .and_then(|found| {
                            bars_part(asked, class, policy.provider, &span, found, g.limit, now)
                        })
                })
                .collect();
            std::future::ready(match found.iter().find_map(|f| f.as_ref().err()) {
                Some(e) if found.iter().all(Result::is_err) => {
                    Err(first_refusal(&found).unwrap_or_else(|| e.clone()))
                }
                _ => Ok(found),
            })
        },
    )
    .now_or_never()
    .expect("a held read never waits")
}

/// The first refusal of a held bar itself (an unfit one), over a symbol's
/// `NotServed` for holding none.
fn first_refusal(found: &[Result<Part, ReadError>]) -> Option<ReadError> {
    found.iter().find_map(|f| match f {
        Err(ReadError::NotServed { .. }) | Ok(_) => None,
        Err(e) => Some(e.clone()),
    })
}

/// The key a bars part's batch states its [`empty_hours`] under, as
/// [`stated_gaps`] reads them: absent where it has none.
const GAPS: &str = "gaps";

/// Each `{from_utc, to_utc}` a bars batch states as its [`GAPS`].
#[must_use]
pub fn stated_gaps(batch: &arrow::array::RecordBatch) -> Vec<Value> {
    (batch.schema().metadata().get(GAPS))
        .and_then(|said| serde_json::from_str(said).ok())
        .unwrap_or_default()
}

/// `batch` stating `gaps` alone.
pub(super) fn with_gaps(
    mut batch: arrow::array::RecordBatch,
    gaps: Vec<Value>,
) -> arrow::array::RecordBatch {
    let metadata = batch.schema_metadata_mut();
    metadata.remove(GAPS);
    if !gaps.is_empty() {
        metadata.insert(GAPS, Value::Array(gaps).to_string());
    }
    batch
}

/// The in-session spans of `[lo, hi)` no `tf` bar of `rows` holds, neighbours
/// one, of an item whose every session hour prints: an equity's `regular` and
/// an index's. Any other's empty hour is a quiet one.
fn empty_hours(
    (symbol, class, session): super::On<'_>,
    tf: Timeframe,
    rows: &[OHLCV],
    (lo, hi): (i64, i64),
) -> Vec<Value> {
    let prints = match class {
        InstrumentClass::Equity => session == EquitySession::Regular,
        InstrumentClass::Index => true,
        _ => false,
    };
    if !prints {
        return Vec::new();
    }
    let mut gaps: Vec<(i64, i64)> = Vec::new();
    for (start, end) in super::coverage::expected((symbol, class, session), tf, lo, hi - 1) {
        if end > hi || rows.binary_search_by_key(&start, |bar| bar.time).is_ok() {
            continue;
        }
        match gaps.last_mut() {
            Some(last) if last.1 == start => last.1 = end,
            _ => gaps.push((start, end)),
        }
    }
    (gaps.into_iter())
        .map(|(from_utc, to_utc)| json!({ "from_utc": from_utc, "to_utc": to_utc }))
        .collect()
}

/// `found` as `symbol`'s part, under `span.cut` its bar still forming at
/// `now` dropped and `through_utc` no later than `now`, then cut at `limit`
/// (a tail's newest):
/// `source` the store's unless a vendor was asked, `provider` the series' own
/// else `provider`, `cost_usd` what the fetch booked, and a rate limit that
/// cut the span its partial answer. Its [`GAPS`] are looked for from its
/// `from`, a tail's first bar, to its end: a cut page's last bar's, else no
/// later than its provider had out at its fetch.
///
/// # Errors
/// A bar no bars column carries ([`unpriced`]): never a dropped row or a 0.
fn bars_part(
    asked: &Subject,
    class: InstrumentClass,
    provider: Option<ProviderId>,
    span: &Span,
    found: History,
    limit: Option<usize>,
    now: i64,
) -> Result<Part, ReadError> {
    let symbol = &asked.key();
    // The asked span, before the provider is read off the series held.
    let reach = span.bounds(symbol, class, provider).1;
    let provenance = found.provenance.as_ref();
    let provider = provenance
        .and_then(super::store::ProvenanceRow::provider)
        .or(provider);
    // Intraday, a bar ends at its knowable stamp, its session's close where
    // that is sooner, as replay serves it.
    let end = |bar: &OHLCV| {
        if span.timeframe.is_intraday() {
            super::store::knowable::bar(
                span.timeframe,
                symbol,
                class,
                span.ask.session_for(class),
                bar.time,
            )
        } else {
            super::next_start(bar.time, span.timeframe)
        }
    };
    let mut known =
        super::store::knowable::stamps(span.timeframe, symbol, class, span.ask.session_for(class));
    // An intraday bar ended by `now` is knowable by then.
    let mut forming = |bar: &OHLCV| {
        if span.timeframe.is_intraday() {
            bar.time + span.timeframe.seconds() > now && known(bar.time) > now
        } else {
            super::shown_forming(
                symbol,
                class,
                span.timeframe,
                span.ask.session_for(class),
                bar.time,
                now,
            )
        }
    };
    let closed: Vec<OHLCV> = span
        .whole((symbol, class), found.rows, reach)
        .into_iter()
        .filter(|bar| !(span.cut && forming(bar)))
        .collect();
    let clamped = limit.is_some_and(|limit| closed.len() > limit);
    let skip = match (span.tail, limit) {
        (Some(_), Some(limit)) => closed.len().saturating_sub(limit),
        _ => 0,
    };
    let rows: Vec<OHLCV> = closed
        .into_iter()
        .skip(skip)
        .take(limit.unwrap_or(usize::MAX))
        .collect();
    let through_utc = rows.last().map(|bar| {
        let end = end(bar);
        if span.cut { end.min(now) } else { end }
    });
    let error = found
        .rest_after
        .zip(provider)
        .map(|(at, provider)| ReadError::RateLimited {
            tried: Vec::new(),
            provider,
            rest_after: Some(at),
            reason: format!("rate limited; ask again from {at}"),
        });
    let mut known =
        super::store::knowable::stamps(span.timeframe, symbol, class, span.ask.session_for(class));
    let knowable: Vec<i64> = rows.iter().map(|bar| known(bar.time)).collect();
    let bars_meta = BarsMeta {
        symbol: symbol.to_string(),
        provider,
        timeframe: span.timeframe,
        adjustment: found.adjustment,
        dataset_id: found.dataset_id,
    };
    let batch = bars_part_batch(&bars_meta, &rows, &knowable)
        .map_err(|reason| unpriced(provider, reason))?;
    let interval = Interval::of_item(span.timeframe, asked);
    let batch = if interval.is_hours() {
        let on = (symbol.as_str(), class, span.ask.session_for(class));
        let first = match span.tail {
            Some(_) => rows.first().map(|bar| bar.time),
            None => Some(span.from),
        };
        let last = if clamped || error.is_some() {
            through_utc
        } else {
            provenance.zip(provider).map(|(row, provider)| {
                super::held_through(provider, on, interval, &span.grants, row.fetched_at_utc())
                    .min(reach)
                    .min(now)
            })
        };
        let gaps = (first.zip(last)).map(|held| empty_hours(on, span.timeframe, &rows, held));
        with_gaps(batch, gaps.unwrap_or_default())
    } else {
        batch
    };
    Ok(Part {
        tried: Vec::new(),
        symbol: Some(asked.clone()),
        class: Some(class),
        provider,
        source: if found.source == "cache" {
            Source::Store
        } else {
            Source::Vendor
        },
        fetched_at_utc: provenance.map(super::store::ProvenanceRow::fetched_at_utc),
        through_utc,
        count: rows.len(),
        clamped,
        rows: Rows::Batch(batch),
        error,
        cost_usd: found.spent,
        segments: Vec::new(),
    })
}

/// A `quotes` get's `spread:` item's legs, `None` where it names none; a
/// spread beside another item is `BadAsk`, as its net is its own read.
fn legs_of(g: &Get) -> Option<Result<Vec<Leg>, ReadError>> {
    if g.product != DataProduct::Quotes {
        return None;
    }
    let spread = g
        .symbols
        .iter()
        .find(|item| matches!(item, Subject::Spread(_)))?;
    Some(match (spread, g.symbols.len()) {
        (Subject::Spread(legs), 1) => Ok(legs.clone()),
        _ => Err(ReadError::BadAsk {
            reason: format!("{spread} is its own quotes read"),
        }),
    })
}

/// A quotes-now or legs ask refused before any vendor: a timeframe or a word
/// `quotes` does not take is `BadAsk`; `store_only` is `NotServed`, as the
/// store holds no quote now.
fn quotes_refusal(g: &Get, policy: &Policy) -> Option<ReadError> {
    let takes = DataProduct::Quotes.takes();
    let bad = |reason: String| Some(ReadError::BadAsk { reason });
    if g.timeframe.is_some() {
        return bad("quotes take no timeframe".into());
    }
    if let Some(word) = unit_words(g, class_of(g))
        .keys()
        .find(|w| !takes.contains(&w.as_str()))
    {
        return bad(format!("quotes take {}; not {word}", takes.join(", ")));
    }
    policy.store_only.then(|| ReadError::NotServed {
        tried: Vec::new(),
        product: DataProduct::Quotes,
        class: class_of(g),
        skipped: Vec::new(),
        reason: "the store holds no quote now".into(),
    })
}

/// `legs` as the one `quotes` read now of its `spread:` item.
fn legs_ask(legs: &[Leg]) -> Get {
    let now = taji_types::clock::now().as_second();
    Get {
        at: Some(now),
        ..Get::new(
            DataProduct::Quotes,
            vec![Subject::Spread(legs.to_vec())],
            now,
        )
    }
}

/// A legs read's answer: one part, its `spread:` item, `net` its rows, each
/// leg's IV and greeks [`super::options::model_places`]d as a chain's are.
fn net_answer(legs: &[Leg], mut net: Net) -> Answer {
    for leg in &mut net.legs {
        super::options::model_places(&mut leg.row);
    }
    let part = part(
        Some(Subject::Spread(legs.to_vec())),
        Some(InstrumentClass::Option),
        net.provider,
        Source::Vendor,
        (net.net.ts)
            .unwrap_or_else(taji_types::clock::now)
            .as_second(),
        Rows::Legs(net),
    );
    Answer {
        product: DataProduct::Quotes,
        parts: vec![part],
        missing: Vec::new(),
    }
}

/// `legs`' net off `plane`: one legs read, its part's net.
///
/// # Errors
/// The read's refusal.
pub async fn read_net(plane: &dyn HistoryPlane, legs: &[Leg]) -> Result<Net, ReadError> {
    let part = sole_part(
        plane
            .fetch(&legs_ask(legs), &Policy::default(), &Paid::default())
            .await,
    )?;
    match part.rows {
        Rows::Legs(net) => Ok(net),
        _ => Err(source::unlinked(
            DataProduct::Quotes,
            Some(InstrumentClass::Option),
        )),
    }
}

/// When `net`'s book stood, to the second: its oldest leg's, each leg's its
/// book's ([`super::get::book_ts`]), else its vendor's last print's
/// (`last_ts`, never arrival); `None` where a leg has neither or the feed is
/// delayed. A print at t means the real-time book stood at t, so dating by it
/// can only overstate a leg's age.
#[must_use]
pub fn net_book_ts(net: &Net) -> Option<jiff::Timestamp> {
    if net.feed.as_deref().is_some_and(plugin::delayed_feed) {
        return None;
    }
    let oldest = net
        .legs
        .iter()
        .map(|leg| super::get::book_ts(Some(net.provider), &leg.row).or(leg.row.last_ts))
        .min()
        .flatten()?;
    jiff::Timestamp::from_second(oldest.as_second()).ok()
}

/// What a plane with no hub answers `g`: no provider for its class, a
/// pinned one not linked, a well-formed leg set's in its own words.
pub(super) fn unlinked(g: &Get, policy: &Policy) -> ReadError {
    match (legs_of(g), policy.provider) {
        (Some(Err(e)), _) => e,
        (Some(Ok(_)), _) => ReadError::NotServed {
            tried: Vec::new(),
            product: g.product,
            class: Some(InstrumentClass::Option),
            skipped: Vec::new(),
            reason: "no provider prices option legs here".into(),
        },
        (None, Some(provider)) => source::not_linked(provider, &[]),
        (None, None) => source::unlinked(g.product, class_of(g)),
    }
}

/// The words of `e`.
#[must_use]
pub fn reason(e: &ReadError) -> &str {
    match e {
        ReadError::BadAsk { reason }
        | ReadError::Lookahead { reason, .. }
        | ReadError::TooManyRows { reason }
        | ReadError::NotLinked { reason, .. }
        | ReadError::VaultLocked { reason, .. }
        | ReadError::NotListed { reason, .. }
        | ReadError::NotServed { reason, .. }
        | ReadError::FetchFirst { reason, .. }
        | ReadError::Budget { reason, .. }
        | ReadError::NoReplay { reason, .. }
        | ReadError::RateLimited { reason, .. }
        | ReadError::Pending { reason, .. }
        | ReadError::Seam { reason, .. }
        | ReadError::CursorExpired { reason }
        | ReadError::Timeout { reason, .. }
        | ReadError::Unknowable { reason }
        | ReadError::Vendor { reason, .. } => reason,
    }
}

/// A one-symbol read's part, else its refusal.
///
/// # Errors
/// The read's own, else the symbol's `missing` entry's.
pub fn sole_part(answer: Result<Answer, ReadError>) -> Result<Part, ReadError> {
    let answer = answer?;
    let product = answer.product;
    match (
        answer.parts.into_iter().next(),
        answer.missing.into_iter().next(),
    ) {
        (Some(part), _) => Ok(part),
        (None, Some(missing)) => Err(missing.error),
        (None, None) => Err(source::unlinked(product, Some(InstrumentClass::Equity))),
    }
}

/// A one-symbol native read's body, else its refusal.
///
/// # Errors
/// As [`sole_part`]; a part with no body is its class's `NotServed`.
pub fn sole_body(answer: Result<Answer, ReadError>) -> Result<Value, ReadError> {
    let answer = answer?;
    let product = answer.product;
    let part = sole_part(Ok(answer))?;
    match part.rows {
        Rows::Native(mut rows) if !rows.is_empty() => Ok(rows.swap_remove(0)),
        _ => Err(source::unlinked(product, part.class)),
    }
}

/// The first `get/instrument` row `provider` answers for `symbol` of `class`
/// off `plane`, `None` on any refusal: what the router reads per venue.
pub async fn instrument(
    plane: &dyn HistoryPlane,
    provider: ProviderId,
    class: InstrumentClass,
    symbol: &str,
) -> Option<Value> {
    let g = instrument_now(format!("{}:{symbol}", class.wire()).parse().ok()?);
    let pinned = Policy {
        provider: Some(provider),
        ..Policy::default()
    };
    sole_body(plane.fetch(&g, &pinned, &Paid::default()).await).ok()?["rows"]
        .get(0)
        .cloned()
}

/// `asked`'s `get/instrument` read now.
fn instrument_now(asked: Subject) -> Get {
    let now = taji_types::clock::now().as_second();
    Get {
        at: Some(now),
        ..Get::new(DataProduct::Instrument, vec![asked], now)
    }
}

/// `instrument`'s facts off `plane` ([`products::stated`]): Taji's table under
/// the vendor's half, read off the `get/instrument` row for `i.id()` on
/// `provider` (else the class's first point quoter): the row held since the
/// last session opened, else the read, which files it. One lookup every caller
/// shares.
pub async fn facts(
    plane: &dyn HistoryPlane,
    instrument: &Instrument,
    provider: Option<ProviderId>,
) -> Facts {
    let asked = || Subject::Instrument(instrument.clone());
    let quoter = || super::quoters(plane, instrument).ok()?.first().copied();
    let Some(provider) = provider.or_else(quoter) else {
        return Facts::table(instrument);
    };
    let pinned = Policy {
        provider: Some(provider),
        ..Policy::default()
    };
    let held = Policy {
        store_only: true,
        ..pinned
    };
    let paid = Paid::default();
    let held = match sole_body(plane.fetch(&instrument_now(asked()), &held, &paid).await) {
        Ok(body) => Ok(body),
        Err(_) => sole_body(plane.fetch(&instrument_now(asked()), &pinned, &paid).await),
    };
    let vendor = held
        .ok()
        .and_then(|body| serde_json::from_value(body["rows"][0]["facts"].clone()).ok())
        .unwrap_or_default();
    products::stated(Some(instrument), vendor)
}

/// A bars answer of `rows` for every symbol of `g`, off `provider`: what a
/// test plane answers a bars read with.
#[cfg(any(test, feature = "test-support"))]
#[must_use]
pub fn bars_answer(g: &Get, provider: Option<ProviderId>, rows: &[OHLCV]) -> Answer {
    let timeframe = g.timeframe.unwrap_or(Timeframe::OneMinute);
    let span = Span {
        timeframe,
        cut: false,
        tail: None,
        page: None,
        from: 0,
        to: 0,
        now: 0,
        ask: g.clone(),
        adjustment: None,
        grants: grants::Grants::default(),
    };
    let parts = g
        .symbols
        .iter()
        .map(|asked| {
            let found = History {
                rows: rows.to_vec(),
                source: provider.map_or("cache", ProviderId::wire).to_string(),
                adjustment: None,
                dataset_id: None,
                provenance: None,
                rest_after: None,
                spent: None,
            };
            bars_part(
                asked,
                classed(g, asked).expect("a bars item names its class"),
                provider,
                &span,
                found,
                g.limit,
                0,
            )
            .expect("a test plane's bars carry")
        })
        .collect();
    Answer {
        product: DataProduct::Bars,
        parts,
        missing: Vec::new(),
    }
}

/// A native answer of `body`, a vendor's own, for every symbol of `g` (else
/// one keyless part), off its `provider` word (else Alpaca): what a test plane
/// quotes and answers a product with.
#[cfg(any(test, feature = "test-support"))]
#[must_use]
pub fn native_answer(g: &Get, body: &Value) -> Answer {
    let provider = body["provider"]
        .as_str()
        .and_then(ProviderId::from_wire)
        .unwrap_or(ProviderId::register("alpaca").expect("a provider id"));
    let native = |asked: Option<&Subject>| {
        let rows = Rows::Native(vec![body.clone()]);
        part(
            asked.cloned(),
            class_of(g),
            provider,
            Source::Vendor,
            0,
            rows,
        )
    };
    let parts = if g.symbols.is_empty() {
        vec![native(None)]
    } else {
        g.symbols.iter().map(|asked| native(Some(asked))).collect()
    };
    Answer {
        product: g.product,
        parts,
        missing: Vec::new(),
    }
}

/// A `dry_run` answer: `provider` sells each symbol of `g` (else the one
/// keyless ask) at `cost`. What a test plane prices a product with.
#[cfg(any(test, feature = "test-support"))]
#[must_use]
pub fn priced_answer(g: &Get, provider: ProviderId, cost: Decimal) -> Answer {
    let symbols: Vec<Option<&Subject>> = if g.symbols.is_empty() {
        vec![None]
    } else {
        g.symbols.iter().map(Some).collect()
    };
    Answer {
        product: g.product,
        parts: symbols
            .into_iter()
            .map(|symbol| {
                priced(
                    &unit(g, symbol, &Policy::default()).expect("a well-formed ask"),
                    provider,
                    cost,
                    Source::Vendor,
                )
            })
            .collect(),
        missing: Vec::new(),
    }
}

/// A legs read answered by `net`: what a test plane nets with.
///
/// # Errors
/// `net`'s, else a plane's with no hub where `g` names no legs.
#[cfg(any(test, feature = "test-support"))]
pub fn netted(
    g: &Get,
    net: impl FnOnce(&[Leg]) -> Result<Net, ReadError>,
) -> Result<Answer, ReadError> {
    let legs = legs_of(g).unwrap_or_else(|| Err(unlinked(g, &Policy::default())))?;
    net(&legs).map(|net| net_answer(&legs, net))
}

/// Bars of `g` read as the hub reads them over `store`, any other product
/// unlinked, off a vendor that answers
/// `fetch`, states `tier` and charges `cost` a symbol; each symbol's ask is
/// shown to `seen` first. What a test plane with a store reads through.
///
/// # Errors
/// As [`Hub::fetch`].
#[cfg(any(test, feature = "test-support"))]
#[allow(clippy::too_many_arguments)]
pub async fn read_over(
    g: &Get,
    policy: &Policy,
    paid: &Paid,
    store: &Store,
    now: i64,
    (tier, cost): (Option<String>, Decimal),
    seen: &(dyn Fn(&HistoryAsk) + Sync),
    fetch: &(dyn Fn(Timeframe, i64, i64) -> Result<Vec<OHLCV>, TradingError> + Sync),
) -> Result<Answer, ReadError> {
    if g.product != DataProduct::Bars {
        return Err(unlinked(g, policy));
    }
    let tier = &tier;
    bars(
        g,
        now,
        true,
        grants::Grants::default(),
        move |class, asked: Vec<Subject>, span: Span| async move {
            let span = &span;
            let provider = policy.provider;
            let mut found = Vec::new();
            for asked in &asked {
                found.push(
                    async {
                        let history = span.history(asked, class, provider);
                        let symbol = history.item.key();
                        seen(&history);
                        let found = match provider {
                            Some(_) if policy.dry_run => {
                                let mut part = bars_part(
                                    asked,
                                    class,
                                    provider,
                                    span,
                                    History {
                                        rows: Vec::new(),
                                        source: "cache".into(),
                                        adjustment: None,
                                        dataset_id: None,
                                        provenance: None,
                                        rest_after: None,
                                        spent: None,
                                    },
                                    None,
                                    now,
                                )?;
                                part.cost_usd = Some(cost);
                                return Ok(part);
                            }
                            Some(p) if !policy.store_only => {
                                let refused = |e| {
                                    refusal(DataProduct::Bars, p, Some(class), e, &[], &[], now)
                                };
                                let pulls = super::SeriesPulls::new(
                                    &history,
                                    p,
                                    store,
                                    paid,
                                    now,
                                    (None, tier.clone()),
                                )
                                .map_err(refused)?;
                                let pulls = &pulls;
                                super::serve(
                                    &history,
                                    p,
                                    &grants::Grants::default(),
                                    store,
                                    paid,
                                    now,
                                    (None, tier.clone()),
                                    policy.refresh,
                                    move |timeframe, from, to| {
                                        pulls.called(timeframe, from, to, async move {
                                            fetch(timeframe, from, to)
                                        })
                                    },
                                )
                                .await
                                .map_err(refused)?
                            }
                            _ => held(&history, provider, store)?.ok_or_else(|| {
                                ReadError::NotServed {
                                    tried: Vec::new(),
                                    product: DataProduct::Bars,
                                    class: Some(class),
                                    skipped: Vec::new(),
                                    reason: format!("no source for {symbol}"),
                                }
                            })?,
                        };
                        bars_part(asked, class, provider, span, found, g.limit, now)
                    }
                    .await,
                );
            }
            Ok(found)
        },
    )
    .await
}

/// [`Hub::fetch`]'s quotes now over `order` (a class group's providers) and
/// `fetch` (one chunk off one provider).
async fn quotes_now<F: Future<Output = Chunk>>(
    g: &Get,
    now: i64,
    order: impl Fn(&Get, InstrumentClass) -> Result<Vec<ProviderId>, ReadError>,
    fetch: impl Fn(ProviderId, InstrumentClass, Vec<Subject>) -> F,
) -> Result<Answer, ReadError> {
    if g.product != DataProduct::Quotes || g.from.is_some() || g.symbols.is_empty() {
        return Err(ReadError::BadAsk {
            reason: "read serves bars, and quotes now over a symbol list or a leg set".into(),
        });
    }
    let mut groups: Vec<(InstrumentClass, Vec<Subject>)> = Vec::new();
    for asked in &g.symbols {
        let class = classed(g, asked)?;
        match groups.iter_mut().find(|(held, _)| *held == class) {
            Some((_, held)) if held.contains(asked) => {}
            Some((_, held)) => held.push(asked.clone()),
            None => groups.push((class, vec![asked.clone()])),
        }
    }
    let mut answered: HashMap<Subject, Part> = HashMap::new();
    let mut missed: HashMap<Subject, ReadError> = HashMap::new();
    let mut refused = Vec::new();
    let classes = groups.len();
    for (class, subjects) in groups {
        let mut pending: Vec<Subject> = subjects.clone();
        let asked = Get {
            symbols: subjects,
            ..g.clone()
        };
        let providers = match order(&asked, class) {
            Ok(providers) => providers,
            Err(e) => {
                refused.push(e.clone());
                missed.extend(pending.into_iter().map(|s| (s, e.clone())));
                continue;
            }
        };
        let mut why: HashMap<Subject, ReadError> = HashMap::new();
        for provider in providers {
            if pending.is_empty() {
                break;
            }
            let mut got = ask_provider(provider, class, &pending, &fetch).await;
            for (quote, trade) in got.values_mut().filter_map(|answer| answer.as_mut().ok()) {
                *quote = quote.take().and_then(stream::whole_quote);
                *trade = trade.take().and_then(stream::whole_trade);
            }
            pending.retain(|asked| match got.remove(asked) {
                Some(Ok((quote, trade))) if quote.is_some() || trade.is_some() => {
                    let row = QuoteRow::of_ticks(
                        &asked.key(),
                        Some(provider),
                        quote.as_ref(),
                        trade.as_ref(),
                    );
                    let rows = Rows::Batch(quotes_batch(&[row]));
                    let part = part(
                        Some(asked.clone()),
                        Some(class),
                        provider,
                        Source::Vendor,
                        now,
                        rows,
                    );
                    answered.insert(asked.clone(), part);
                    false
                }
                Some(Err(e)) => {
                    why.insert(asked.clone(), e);
                    true
                }
                Some(Ok(_)) | None => {
                    let reason = format!("{} answered no quote for {asked}", provider.wire());
                    why.insert(
                        asked.clone(),
                        ReadError::Vendor {
                            tried: Vec::new(),
                            provider,
                            reason,
                        },
                    );
                    true
                }
            });
        }
        for symbol in pending {
            let e = why.remove(&symbol).unwrap_or_else(|| {
                source::not_served(DataProduct::Quotes, Some(class), Vec::new())
            });
            missed.insert(symbol, e);
        }
    }
    if answered.is_empty() && refused.len() == classes {
        return Err(refused.swap_remove(0));
    }
    let mut parts = Vec::new();
    let mut missing = Vec::new();
    for asked in &g.symbols {
        if let Some(part) = answered.get(asked) {
            parts.push(part.clone());
        } else if let Some(error) = missed.get(asked) {
            missing.push(Missing {
                product: DataProduct::Quotes,
                symbol: asked.clone(),
                timeframe: None,
                error: error.clone(),
            });
        }
    }
    Ok(Answer {
        product: DataProduct::Quotes,
        parts,
        missing,
    })
}

/// `symbols` off `provider` in its batches, all at once: the provider's gate
/// ([`super::gate`]) bounds how many reach it. A chunk's refusal, a panic its
/// `Vendor` refusal, is each of its symbols'.
async fn ask_provider<F: Future<Output = Chunk>>(
    provider: ProviderId,
    class: InstrumentClass,
    symbols: &[Subject],
    fetch: &impl Fn(ProviderId, InstrumentClass, Vec<Subject>) -> F,
) -> HashMap<Subject, Result<Pair, ReadError>> {
    use futures_util::FutureExt;
    let chunks: Vec<&[Subject]> = symbols.chunks(batch(provider)).collect();
    // Collected first: a lazy `map` held across the await is a future rustc
    // cannot prove `Send` for.
    let asked: Vec<_> = chunks
        .iter()
        .map(|chunk| {
            std::panic::AssertUnwindSafe(fetch(provider, class, chunk.to_vec())).catch_unwind()
        })
        .collect();
    let answers = futures_util::future::join_all(asked).await;
    let mut got = HashMap::new();
    for (chunk, answer) in chunks.iter().zip(answers) {
        let answer = answer.unwrap_or_else(|_| {
            Err(ReadError::Vendor {
                tried: Vec::new(),
                provider,
                reason: "panicked".into(),
            })
        });
        match answer {
            Ok(rows) => got.extend(rows),
            Err(e) => got.extend(chunk.iter().map(|s| (s.clone(), Err(e.clone())))),
        }
    }
    got
}

fn part(
    asked: Option<Subject>,
    class: Option<InstrumentClass>,
    provider: ProviderId,
    source: Source,
    fetched_at_utc: i64,
    rows: Rows,
) -> Part {
    Part {
        tried: Vec::new(),
        symbol: asked,
        class,
        provider: Some(provider),
        source,
        fetched_at_utc: Some(fetched_at_utc),
        through_utc: None,
        count: 1,
        clamped: false,
        rows,
        error: None,
        cost_usd: None,
        segments: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    use super::*;
    use InstrumentClass::{Crypto, Equity};

    /// The vendor's refusal of the rest of a span rides beside the rows held:
    /// without it the part reads as whole.
    #[test]
    fn a_native_parts_error_is_its_bodys() {
        let asked = Unit {
            product: DataProduct::News,
            class: Equity,
            asked: Some("equity:AAPL".parse().expect("an item")),
            from: Some(NOW - 60),
            to: Some(NOW),
            limit: None,
            words: BTreeMap::new(),
            refresh: false,
        };
        let alpaca = taji_alpaca::provider();
        let body = json!({ "provider": alpaca.wire(), "rows": [], "error": "alpaca: 429" });
        let part = native_part(&asked, body);
        assert!(
            matches!(&part.error, Some(ReadError::Vendor { provider, reason, .. })
                if *provider == alpaca && reason == "alpaca: 429"),
            "{:?}",
            part.error
        );
        assert!(native_part(&asked, json!({ "rows": [] })).error.is_none());
    }

    /// A walk no provider answered refuses on the wire as its first failure,
    /// `tried` naming every provider and why.
    #[test]
    fn a_failed_walk_names_each_provider_tried() {
        let (alpaca, schwab) = (taji_alpaca::provider(), taji_schwab::provider());
        let tried = vec![
            Tried {
                provider: alpaca,
                why: "down".into(),
            },
            Tried {
                provider: schwab,
                why: "empty".into(),
            },
        ];
        let refused = ProductRefusal::Failed {
            error: TradingError::Vendor("down".into()),
            tried: tried.clone(),
        };
        let e = walk_refusal(
            DataProduct::Bars,
            Equity,
            "AAPL",
            (Some(alpaca), refused),
            &[],
            &[],
            |product, p, class, symbol, e| native_refusal(product, p, class, symbol, e, 0),
        );
        assert!(
            matches!(&e, ReadError::Vendor { provider, tried: named, .. } if *provider == alpaca && *named == tried),
            "{e:?}"
        );
        let wire = serde_json::to_value(&e).expect("a refusal's JSON");
        assert_eq!(
            wire["tried"][1],
            serde_json::json!({"provider": "schwab", "why": "empty"})
        );
    }

    /// A provider's own reason is quoted as its, never glued after "no source for".
    #[test]
    fn a_native_no_source_quotes_the_providers_reason() {
        let robinhood = taji_robinhood::provider();
        let e = native_refusal(
            DataProduct::Bars,
            robinhood,
            Equity,
            "AAPL",
            TradingError::NoSource("Robinhood Legend's charts all hold live 1m bars".into()),
            0,
        );
        assert!(
            matches!(&e, ReadError::NotListed { reason, .. }
                if reason == &source::said(robinhood, "Robinhood Legend's charts all hold live 1m bars")),
            "{e:?}"
        );
    }

    fn d(v: f64) -> rust_decimal::Decimal {
        taji_types::px::from_f64(v).unwrap()
    }

    fn run<T>(read: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime")
            .block_on(read)
    }

    // These shadow the module's async fns: each over sync fakes, run to its
    // end. A fake's panic is raised when its future is polled, as a vendor's.
    type Order<'a> = dyn Fn(&Get, InstrumentClass) -> Result<Vec<ProviderId>, ReadError> + 'a;

    fn quotes_now(
        ask: &Get,
        now: i64,
        order: &Order<'_>,
        fetch: &(dyn Fn(ProviderId, InstrumentClass, &[String]) -> Keyed + Sync),
    ) -> Result<Answer, ReadError> {
        run(super::quotes_now(
            ask,
            now,
            order,
            |provider, class, items: Vec<Subject>| async move {
                let keys: Vec<String> = items.iter().map(Subject::key).collect();
                fetch(provider, class, &keys).map(|rows| {
                    rows.into_iter()
                        .filter_map(|(key, row)| {
                            let item = items.iter().find(|item| item.key() == key)?;
                            Some((item.clone(), row))
                        })
                        .collect()
                })
            },
        ))
    }

    /// A fake vendor's answer, by the keys it was sent.
    type Keyed = Result<HashMap<String, Result<Pair, ReadError>>, ReadError>;

    #[allow(clippy::too_many_arguments)]
    fn read_over(
        ask: &Get,
        policy: &Policy,
        paid: &Paid,
        store: &Store,
        now: i64,
        priced: (Option<String>, Decimal),
        seen: &(dyn Fn(&HistoryAsk) + Sync),
        fetch: &(dyn Fn(Timeframe, i64, i64) -> Result<Vec<OHLCV>, TradingError> + Sync),
    ) -> Result<Answer, ReadError> {
        run(super::read_over(
            ask, policy, paid, store, now, priced, seen, fetch,
        ))
    }

    fn serve_read(
        ask: &Unit,
        provider: ProviderId,
        store: &Store,
        now: i64,
        read: &dyn Fn(&Unit) -> Result<Value, TradingError>,
    ) -> Result<Value, TradingError> {
        run(products::serve_read(
            ask,
            provider,
            store,
            now,
            |ask| async move { read(&ask) },
        ))
    }

    const NOW: i64 = 1_791_000_000;

    fn quotes(items: &[&str]) -> Get {
        Get::new(
            DataProduct::Quotes,
            items.iter().map(|item| item.parse().expect(item)).collect(),
            NOW,
        )
    }

    fn row(symbol: &str, class: InstrumentClass, provider: ProviderId, at_utc: i64) -> Pair {
        let trade = TradeTick {
            symbol: symbol.into(),
            class,
            provider,
            price: rust_decimal::Decimal::new(10_025, 2),
            size: None,
            exchange: None,
            conditions: Vec::new(),
            ts_event: Some((at_utc - 1) * 1_000_000_000),
            ts_init: at_utc * 1_000_000_000,
            delayed: Some(false),
            last_eligible: None,
            aggressor: None,
            off_exchange: None,
            bid: None,
            ask: None,
            side: None,
        };
        (None, Some(trade))
    }

    fn bars_of(part: &Part) -> Vec<OHLCV> {
        part.rows
            .batch()
            .map(taji_brokerage::read::ohlcv)
            .unwrap_or_default()
    }

    fn traded(rows: &Rows) -> Option<String> {
        let row = QuoteRow::of(rows.batch()?, 0)?;
        row.last.map(|_| row.symbol)
    }

    /// A provider answering every symbol it is asked but `refuses`, which it
    /// refuses, and `omits`, which it leaves out; each call logged.
    fn vendor<'a>(
        refuses: &'static [&'static str],
        omits: &'static [&'static str],
        calls: &'a Mutex<Vec<(ProviderId, usize)>>,
    ) -> impl Fn(ProviderId, InstrumentClass, &[String]) -> Keyed + Sync + 'a {
        move |provider, class, symbols| {
            lock(calls).push((provider, symbols.len()));
            Ok(symbols
                .iter()
                .filter(|s| !omits.contains(&s.as_str()))
                .map(|s| {
                    let answer = if refuses.contains(&s.as_str()) {
                        Err(ReadError::Vendor {
                            tried: Vec::new(),
                            provider,
                            reason: format!("{} refused {s}", provider.wire()),
                        })
                    } else {
                        Ok(row(s, class, provider, NOW))
                    };
                    (s.clone(), answer)
                })
                .collect())
        }
    }

    fn served(parts: &[Part]) -> Vec<(String, Option<ProviderId>, Source)> {
        parts
            .iter()
            .map(|p| (p.symbol.as_ref().unwrap().to_string(), p.provider, p.source))
            .collect()
    }

    /// A vendor's fractional share quote size is served rounded (10.5 to 10,
    /// half to even); a coin's reads back exactly.
    #[test]
    fn a_fractional_quote_size_is_rounded_but_a_coins() {
        use arrow::array::AsArray;
        let fraction = Some(rust_decimal::Decimal::new(105, 1));
        let sized = |provider, class, symbols: &[String]| -> Keyed {
            Ok(symbols
                .iter()
                .map(|s| {
                    let (_, trade) = row(s, class, provider, NOW);
                    let quote = taji_brokerage::QuoteTick {
                        volume: None,
                        day: None,
                        symbol: s.clone(),
                        class,
                        provider,
                        bid_price: Some(rust_decimal::Decimal::new(187, 0)),
                        ask_price: Some(rust_decimal::Decimal::new(188, 0)),
                        bid_size: fraction,
                        ask_size: None,
                        ts_event: None,
                        ts_init: NOW * 1_000_000_000,
                        delayed: Some(false),
                        halted: None,
                        session: None,
                    };
                    (s.clone(), Ok((Some(quote), trade)))
                })
                .collect())
        };
        let got = |symbol: &str| {
            let answer = quotes_now(
                &quotes(&[symbol]),
                NOW,
                &|_, _| Ok(vec![taji_alpaca::provider()]),
                &sized,
            );
            super::super::get::got(DataProduct::Quotes, answer.map(Ok))
        };
        let bid_size = |symbol: &str| {
            let Ok(taji_brokerage::Got::Rows(rows)) = got(symbol) else {
                panic!("{symbol}'s quote: {:?}", got(symbol));
            };
            let sizes = rows
                .column_by_name("bid_size")
                .expect("bid sizes")
                .as_primitive::<arrow::datatypes::Decimal128Type>();
            taji_brokerage::read::dec_at(sizes, 0)
        };
        assert_eq!(
            bid_size("equity:AAPL"),
            Some(rust_decimal::Decimal::from(10))
        );
        assert_eq!(bid_size("crypto:BTC/USD"), fraction);
    }

    #[test]
    fn a_basket_is_asked_in_the_providers_batches() {
        let symbols: Vec<String> = (0..250).map(|i| format!("S{i}")).collect();
        let ask = Get {
            symbols: symbols
                .iter()
                .map(|s| format!("equity:{s}").parse().unwrap())
                .collect(),
            ..quotes(&[])
        };
        let calls = Mutex::default();
        let answer = quotes_now(
            &ask,
            NOW,
            &|_, _| Ok(vec![taji_alpaca::provider()]),
            &vendor(&[], &[], &calls),
        )
        .expect("an answer");
        let mut sizes: Vec<usize> = lock(&calls).iter().map(|(_, n)| *n).collect();
        sizes.sort_unstable();
        assert_eq!(sizes, [50, 100, 100]);
        assert_eq!(answer.parts.len(), 250);
        assert!(answer.missing.is_empty());
        let asked: Vec<_> = answer
            .parts
            .iter()
            .map(|p| p.symbol.as_ref().unwrap().to_string())
            .collect();
        let shown: Vec<String> = symbols.iter().map(|s| format!("equity:{s}")).collect();
        assert_eq!(asked, shown, "the asked order");
        let first = &answer.parts[0];
        assert_eq!((first.source, first.count), (Source::Vendor, 1));
        assert_eq!(traded(&first.rows).as_deref(), Some("S0"));
    }

    #[test]
    fn a_symbol_one_provider_misses_falls_to_the_next() {
        let calls = Mutex::default();
        let first = vendor(&["ZZZ", "NONE"], &["OMIT"], &calls);
        let second = vendor(&["NONE"], &[], &calls);
        let answer = quotes_now(
            &quotes(&["equity:AAPL", "equity:ZZZ", "equity:OMIT", "equity:NONE"]),
            NOW,
            &|_, _| Ok(vec![taji_alpaca::provider(), taji_tradestation::provider()]),
            &|provider, class, symbols: &[String]| match provider {
                p if p == taji_alpaca::provider() => first(provider, class, symbols),
                _ => second(provider, class, symbols),
            },
        )
        .expect("an answer");
        assert_eq!(
            served(&answer.parts),
            [
                (
                    "equity:AAPL".into(),
                    Some(taji_alpaca::provider()),
                    Source::Vendor
                ),
                (
                    "equity:ZZZ".into(),
                    Some(taji_tradestation::provider()),
                    Source::Vendor
                ),
                (
                    "equity:OMIT".into(),
                    Some(taji_tradestation::provider()),
                    Source::Vendor
                ),
            ]
        );
        assert_eq!(
            lock(&calls).as_slice(),
            [
                (taji_alpaca::provider(), 4),
                (taji_tradestation::provider(), 3)
            ]
        );
        assert_eq!(answer.missing.len(), 1);
        assert_eq!(answer.missing[0].symbol.to_string(), "equity:NONE");
        assert_eq!(
            answer.missing[0].error,
            ReadError::Vendor {
                tried: Vec::new(),
                provider: taji_tradestation::provider(),
                reason: "tradestation refused NONE".into()
            }
        );
    }

    /// Equity to one provider and crypto to another, an option and a future
    /// option one symbol a call, the asked order kept; the answer is the wire
    /// schema's.
    fn mixed() -> Answer {
        let calls = Mutex::default();
        let mapped = vendor(&[], &[], &calls);
        let answer = quotes_now(
            &quotes(&[
                "crypto:BTC/USD",
                "option:AAPL240119C00190000",
                "equity:AAPL",
                "equity:MSFT",
                "future_option:NQZ26 C30750",
            ]),
            NOW,
            &|asked, class| {
                assert_eq!(class_of(asked), Some(class));
                Ok(vec![if class == Crypto {
                    taji_alpaca::provider()
                } else {
                    taji_tradestation::provider()
                }])
            },
            &|provider, class, symbols: &[String]| match class {
                InstrumentClass::Option | InstrumentClass::FutureOption => Ok(symbols
                    .iter()
                    .map(|s| (s.clone(), Ok(row(s, class, provider, NOW))))
                    .collect()),
                _ => mapped(provider, class, symbols),
            },
        )
        .expect("an answer");
        let mut asked = lock(&calls).clone();
        asked.sort_by_key(|(provider, _)| provider.wire());
        assert_eq!(
            asked,
            [
                (taji_alpaca::provider(), 1),
                (taji_tradestation::provider(), 2)
            ]
        );
        answer
    }

    #[test]
    fn mixed_classes_route_per_class_and_an_option_is_a_row() {
        let answer = mixed();
        for part in &answer.parts {
            let row = QuoteRow::of(part.rows.batch().expect("a batch"), 0);
            assert!(row.is_some_and(|row| row.priced()), "{part:?}");
        }
        assert_eq!(
            served(&answer.parts),
            [
                (
                    "crypto:BTC/USD".into(),
                    Some(taji_alpaca::provider()),
                    Source::Vendor
                ),
                (
                    "option:AAPL240119C00190000".into(),
                    Some(taji_tradestation::provider()),
                    Source::Vendor
                ),
                (
                    "equity:AAPL".into(),
                    Some(taji_tradestation::provider()),
                    Source::Vendor
                ),
                (
                    "equity:MSFT".into(),
                    Some(taji_tradestation::provider()),
                    Source::Vendor
                ),
                (
                    "future_option:NQZ26 C30750".into(),
                    Some(taji_tradestation::provider()),
                    Source::Vendor
                ),
            ]
        );
        assert_eq!(answer.parts[0].class, Some(Crypto));
        assert_eq!(answer.parts[1].class, Some(InstrumentClass::Option));
        assert_eq!(answer.parts[4].class, Some(InstrumentClass::FutureOption));
        assert_eq!(
            traded(&answer.parts[1].rows).as_deref(),
            Some("AAPL240119C00190000")
        );
        assert!(answer.missing.is_empty());
    }

    #[test]
    fn an_answer_is_the_wire_schemas() {
        let schema: Value = serde_json::from_str(include_str!(
            "../../../taji/tests/fixtures/wire/data-read.schema.json"
        ))
        .expect("the schema fixture");
        let validator = jsonschema::validator_for(&schema["Answer"]).expect("a schema");
        let (_, print) = row("AAPL", Equity, taji_alpaca::provider(), NOW);
        let mut answer = Answer {
            product: DataProduct::Trades,
            parts: vec![part(
                Some("equity:AAPL".parse().unwrap()),
                Some(Equity),
                taji_alpaca::provider(),
                Source::Vendor,
                NOW,
                Rows::Native(
                    print
                        .into_iter()
                        .map(|t| serde_json::to_value(t).expect("a print"))
                        .collect(),
                ),
            )],
            missing: Vec::new(),
        };
        answer.parts.push(part(
            Some("equity:SPY".parse().unwrap()),
            Some(Equity),
            taji_schwab::provider(),
            Source::Vendor,
            NOW,
            Rows::Native(vec![serde_json::json!({"symbol": "SPY"})]),
        ));
        let value = serde_json::to_value(&answer).expect("an answer prints");
        let errors: Vec<String> = validator
            .iter_errors(&value)
            .map(|e| e.to_string())
            .collect();
        assert!(errors.is_empty(), "{errors:?}\n{value}");
    }

    /// A chunk that panics is its symbols' `Vendor` refusal; the read answers
    /// the rest.
    #[test]
    fn a_panicked_chunk_is_its_symbols_refusal() {
        let symbols: Vec<String> = (0..150).map(|i| format!("S{i}")).collect();
        let ask = Get {
            symbols: symbols
                .iter()
                .map(|s| format!("equity:{s}").parse().unwrap())
                .collect(),
            ..quotes(&[])
        };
        let calls = Mutex::default();
        let answers = vendor(&[], &[], &calls);
        let answer = quotes_now(
            &ask,
            NOW,
            &|_, _| Ok(vec![taji_alpaca::provider()]),
            &|provider, class, chunk: &[String]| {
                assert!(chunk[0] != "S100", "the second chunk panics");
                answers(provider, class, chunk)
            },
        )
        .expect("the first chunk answered");
        assert_eq!(answer.parts.len(), 100);
        assert_eq!(answer.missing.len(), 50);
        assert_eq!(
            answer.missing[0].error,
            ReadError::Vendor {
                tried: Vec::new(),
                provider: taji_alpaca::provider(),
                reason: "panicked".into()
            }
        );
    }

    /// A day bar is closed with its session, hours before the next UTC
    /// midnight: answered a minute after the close, `through_utc` the read's
    /// instant; before the close it is cut.
    #[test]
    fn a_day_bar_is_answered_once_its_session_closes() {
        // 2024-01-03, a Wednesday, at UTC midnight; the bell is 21:00 UTC.
        const JAN3: i64 = 1_704_240_000;
        let bar = |time| OHLCV {
            time,
            open: d(1.0),
            high: d(1.0),
            low: d(1.0),
            close: d(1.0),
            volume: d(1.0),
            vwap: None,
            ..OHLCV::default()
        };
        let read = |now: i64| {
            let tmp = tempfile::tempdir().expect("a temp store");
            let store = Store::new(tmp.path().join("store"));
            let ask = Get {
                product: DataProduct::Bars,
                timeframe: Some(Timeframe::Daily),
                from: Some(JAN3 - 86_400),
                to: now,
                ..quotes(&["equity:AAPL"])
            };
            let pinned = Policy {
                provider: Some(taji_alpaca::provider()),
                ..Policy::default()
            };
            let answer = read_over(
                &ask,
                &pinned,
                &Paid::default(),
                &store,
                now,
                (None, Decimal::ZERO),
                &|_| {},
                &|_, _, _| Ok(vec![bar(JAN3 - 86_400), bar(JAN3)]),
            )
            .expect("an answer");
            let part = &answer.parts[0];
            let times: Vec<i64> = bars_of(part).iter().map(|b| b.time).collect();
            (times, part.through_utc)
        };
        let closed = JAN3 + 75_600 + 60;
        assert_eq!(read(closed), (vec![JAN3 - 86_400, JAN3], Some(closed)));
        assert_eq!(read(JAN3 + 72_000), (vec![JAN3 - 86_400], Some(JAN3)));
    }

    /// A bars part states each bar's knowable: a daily bar at its session's
    /// close, a minute at its end.
    #[test]
    fn a_bars_part_states_each_bars_knowable() {
        // 2024-01-03, a Wednesday, at UTC midnight; the bell is 21:00 UTC.
        const JAN3: i64 = 1_704_240_000;
        let bar = |time| OHLCV {
            time,
            open: d(1.0),
            high: d(1.0),
            low: d(1.0),
            close: d(1.0),
            volume: d(1.0),
            vwap: None,
            ..OHLCV::default()
        };
        let known = |timeframe, rows: Vec<OHLCV>| {
            let tmp = tempfile::tempdir().expect("a temp store");
            let store = Store::new(tmp.path().join("store"));
            let ask = Get {
                product: DataProduct::Bars,
                timeframe: Some(timeframe),
                from: Some(JAN3),
                to: JAN3 + 86_400,
                ..quotes(&["equity:AAPL"])
            };
            let pinned = Policy {
                provider: Some(taji_alpaca::provider()),
                ..Policy::default()
            };
            let answer = read_over(
                &ask,
                &pinned,
                &Paid::default(),
                &store,
                NOW,
                (None, Decimal::ZERO),
                &|_| {},
                &|_, _, _| Ok(rows.clone()),
            )
            .expect("an answer");
            match &answer.parts[0].rows {
                Rows::Batch(batch) => taji_brokerage::read::knowable(batch),
                rows => panic!("{rows:?}"),
            }
        };
        assert_eq!(known(Timeframe::Daily, vec![bar(JAN3)]), [JAN3 + 75_600]);
        let minute = JAN3 + 52_200;
        assert_eq!(
            known(Timeframe::OneMinute, vec![bar(minute)]),
            [minute + 60]
        );
    }

    /// A trades part's `ts_init` column.
    fn inits(rows: &Rows) -> Vec<i64> {
        let batch = rows.batch().expect("a trades batch");
        assert_eq!(batch.schema(), taji_brokerage::read::trades_schema());
        arrow::array::AsArray::as_primitive::<arrow::datatypes::Int64Type>(
            batch.column_by_name("ts_init").expect("ts_init"),
        )
        .values()
        .to_vec()
    }

    /// A `trades` span is classed as one tape: the stated side where given,
    /// else the tick rule against the print before it.
    #[test]
    fn a_trades_span_is_sided_as_one_tape() {
        use arrow::array::AsArray;
        let ask = Unit {
            product: DataProduct::Trades,
            class: Equity,
            asked: Some("equity:AAPL".parse().unwrap()),
            from: Some(NOW - 60),
            to: Some(NOW),
            limit: None,
            words: BTreeMap::new(),
            refresh: false,
        };
        let ticks: Vec<Value> = [
            (10.0, Some("buy")),
            (10.1, None),
            (10.0, None),
            (10.0, None),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (price, stated))| {
            let (_, trade) = row("AAPL", Equity, taji_alpaca::provider(), NOW - 60 + i as i64);
            let mut tick = serde_json::to_value(trade).expect("a tick");
            tick["price"] = price.to_string().into();
            tick["aggressor"] = stated.map_or(Value::Null, Into::into);
            tick
        })
        .collect();
        let part = native_part(&ask, json!({ "quotes": [], "trades": ticks }));
        let batch = part.rows.batch().expect("a batch");
        let side = batch.column_by_name("side").unwrap();
        let side = side.as_primitive::<arrow::datatypes::Int64Type>();
        assert_eq!(
            side.iter().collect::<Vec<_>>(),
            [Some(1), Some(1), Some(-1), Some(-1)]
        );
        let by = batch.column_by_name("side_by").unwrap().as_string::<i32>();
        assert_eq!(
            by.iter().collect::<Vec<_>>(),
            [Some("stated"), Some("tick"), Some("tick"), Some("tick")]
        );
    }

    /// An `option_flow` body is its prints classed into rows: each contract
    /// its own tape, the quote standing at a print its side, and the part's
    /// `through_utc` the second after the last print's.
    #[test]
    fn an_option_flow_body_is_classed_into_its_rows() {
        use arrow::array::AsArray;
        let ask = Unit {
            product: DataProduct::OptionFlow,
            class: InstrumentClass::Option,
            asked: Some("equity:SPY".parse().unwrap()),
            from: Some(NOW - 60),
            to: Some(NOW),
            limit: None,
            words: BTreeMap::new(),
            refresh: false,
        };
        let print = |contract: &str, quote: Option<(&str, &str)>, ts_init: i64| {
            json!({
                "symbol": "equity:SPY",
                "contract": contract,
                "price": "1.00",
                "bid": quote.map(|q| q.0),
                "ask": quote.map(|q| q.1),
                "ts_event": ts_init.to_string(),
                "ts_init": ts_init.to_string(),
            })
        };
        let at = NOW * 1_000_000_000;
        let part = native_part(
            &ask,
            json!({ "option_flow": [
                print("SPY   261218C00600000", Some(("0.90", "1.00")), at),
                print("SPY   261218P00600000", None, at + 1_500_000_000),
            ] }),
        );
        let batch = part.rows.batch().expect("a batch");
        let column = |name: &str| batch.column_by_name(name).expect("a column");
        let side = column("side");
        let side = side.as_primitive::<arrow::datatypes::Int64Type>();
        assert_eq!(side.iter().collect::<Vec<_>>(), [Some(1), None]);
        let by = column("side_by");
        assert_eq!(
            by.as_string::<i32>().iter().collect::<Vec<_>>(),
            [Some("quote"), None]
        );
        let contract = column("contract");
        assert_eq!(
            contract.as_string::<i32>().iter().collect::<Vec<_>>(),
            [
                Some("option:SPY261218C00600000"),
                Some("option:SPY261218P00600000")
            ]
        );
        assert_eq!(part.count, 2);
        assert_eq!(part.through_utc, Some(NOW + 2));
    }

    /// A clamped trades span's part states its `through_utc`, the second
    /// after its last print's; the page from it joins with no gap or repeat.
    #[test]
    fn a_tick_part_states_its_through() {
        let from = NOW - 3_600;
        let ask = |from, limit| Unit {
            product: DataProduct::Trades,
            class: Equity,
            asked: Some("equity:AAPL".parse().unwrap()),
            from: Some(from),
            to: Some(NOW - 3_540),
            limit: Some(limit),
            words: BTreeMap::new(),
            refresh: false,
        };
        // Three prints a second over six seconds.
        let ticks: Vec<Value> = (0..18)
            .map(|i| {
                let (_, trade) = row("AAPL", Equity, taji_alpaca::provider(), from);
                let mut tick = serde_json::to_value(trade).expect("a tick");
                tick["ts_init"] = ((from * 1_000_000_000 + i * 333_000_000).to_string()).into();
                tick
            })
            .collect();
        let tmp = tempfile::tempdir().expect("a temp store");
        let store = Store::new(tmp.path().join("store"));
        let read = |asked: &Unit| {
            let after = asked.from.unwrap_or_default() * 1_000_000_000;
            let inside: Vec<&Value> = ticks
                .iter()
                .filter(|tick| {
                    tick["ts_init"]
                        .as_str()
                        .and_then(|t| t.parse::<i64>().ok())
                        .unwrap_or_default()
                        >= after
                })
                .collect();
            Ok(json!({ "rows": inside }))
        };
        let page = |asked: &Unit| {
            let body =
                serve_read(asked, taji_alpaca::provider(), &store, NOW, &read).expect("a page");
            native_part(asked, body)
        };
        let prints = |part: &Part| inits(&part.rows);
        let first = page(&ask(from, 5));
        assert!(first.clamped, "{first:?}");
        let through = first.through_utc.expect("a through");
        let second = page(&ask(through, 5_000));
        let joined: Vec<i64> = prints(&first).into_iter().chain(prints(&second)).collect();
        assert_eq!(joined, prints(&page(&ask(from, 5_000))));
        assert_eq!(joined.len(), 18);
    }

    /// A second holding more prints than `limit` is one page, over the limit:
    /// paging on from `through_utc` loses and repeats nothing.
    #[test]
    fn a_second_wider_than_the_limit_is_one_page() {
        let from = NOW - 3_600;
        let ask = |from| Unit {
            product: DataProduct::Trades,
            class: Equity,
            asked: Some("equity:AAPL".parse().unwrap()),
            from: Some(from),
            to: Some(NOW - 3_540),
            limit: Some(3),
            words: BTreeMap::new(),
            refresh: false,
        };
        // Four prints in the first second, two in the next.
        let ticks: Vec<Value> = [0, 100, 200, 300, 1_000, 1_100]
            .into_iter()
            .map(|ms: i64| {
                let (_, trade) = row("AAPL", Equity, taji_alpaca::provider(), from);
                let mut tick = serde_json::to_value(trade).expect("a tick");
                tick["ts_init"] = ((from * 1_000_000_000 + ms * 1_000_000).to_string()).into();
                tick
            })
            .collect();
        let tmp = tempfile::tempdir().expect("a temp store");
        let store = Store::new(tmp.path().join("store"));
        let read = |asked: &Unit| {
            let after = asked.from.unwrap_or_default() * 1_000_000_000;
            let inside: Vec<&Value> = ticks
                .iter()
                .filter(|tick| {
                    tick["ts_init"]
                        .as_str()
                        .and_then(|t| t.parse::<i64>().ok())
                        .unwrap_or_default()
                        >= after
                })
                .collect();
            Ok(json!({ "rows": inside }))
        };
        let page = |asked: &Unit| {
            let body =
                serve_read(asked, taji_alpaca::provider(), &store, NOW, &read).expect("a page");
            native_part(asked, body)
        };
        let prints = |part: &Part| inits(&part.rows);
        let first = page(&ask(from));
        assert!(first.clamped, "{first:?}");
        assert_eq!(first.through_utc, Some(from + 1));
        assert_eq!(prints(&first).len(), 4);
        let second = page(&ask(from + 1));
        assert!(!second.clamped, "{second:?}");
        let joined: Vec<i64> = prints(&first).into_iter().chain(prints(&second)).collect();
        let all: Vec<i64> = ticks
            .iter()
            .filter_map(|t| t["ts_init"].as_str()?.parse::<i64>().ok())
            .collect();
        assert_eq!(joined, all);
    }

    /// A spread's bar is the sum of each leg's signed ratio times its close at
    /// the `t` every leg has; a `t` one leg lacks is dropped, and no common
    /// `t` is no row.
    #[test]
    fn a_spread_is_its_legs_net_bar_for_bar() {
        let spread = "buy:1:AAPL251017C00190000,sell:1:AAPL251017C00195000";
        let legs = taji_brokerage::parse_legs(spread).expect("two legs");
        let spread = &format!("spread:{spread}").parse().unwrap();
        let leg = |t: &[i64], c: &[f64]| {
            let rows: Vec<OHLCV> = t
                .iter()
                .zip(c)
                .map(|(&time, &close)| OHLCV {
                    time,
                    open: d(close),
                    high: d(close),
                    low: d(close),
                    close: d(close),
                    volume: d(1.0),
                    vwap: None,
                    ..OHLCV::default()
                })
                .collect();
            let ask = Get {
                product: DataProduct::Bars,
                timeframe: Some(Timeframe::OneMinute),
                ..quotes(&["option:AAPL251017C00190000"])
            };
            bars_answer(&ask, None, &rows).parts.remove(0)
        };
        let net = net_bars(
            spread,
            &legs,
            vec![
                leg(&[60, 120, 180], &[3.2, 3.3, 3.4]),
                leg(&[60, 180, 240], &[1.65, 1.7, 1.8]),
            ],
        )
        .expect("a net");
        assert_eq!(net.symbol.as_ref(), Some(spread));
        assert_eq!(net.source, Source::Store);
        let bars = bars_of(&net);
        let t: Vec<i64> = bars.iter().map(|b| b.time).collect();
        let c: Vec<_> = bars.iter().map(|b| b.close).collect();
        // Exact; f64 summed 1.5500000000000003 and rounded it to 8 dp.
        assert_eq!(
            (t.as_slice(), c.as_slice()),
            (&[60, 180][..], &[d(1.55), d(1.7)][..])
        );
        assert!(bars.iter().all(|b| b.high == b.close && b.volume == d(0.0)));
        assert_eq!(
            taji_brokerage::read::knowable(net.rows.batch().expect("a batch")),
            [120, 240]
        );
        let apart =
            net_bars(spread, &legs, vec![leg(&[60], &[3.2]), leg(&[120], &[1.7])]).expect("a net");
        assert_eq!((apart.count, apart.source), (0, Source::Store));
    }

    /// A vendor's running minute never reaches a span answer, which stops at
    /// the last closed bar.
    #[test]
    fn a_span_answer_omits_a_running_bar() {
        let tmp = tempfile::tempdir().expect("a temp store");
        let store = Store::new(tmp.path().join("store"));
        let bar = |time| OHLCV {
            time,
            open: d(1.0),
            high: d(1.0),
            low: d(1.0),
            close: d(1.0),
            volume: d(1.0),
            vwap: None,
            ..OHLCV::default()
        };
        let ask = Get {
            product: DataProduct::Bars,
            timeframe: Some(Timeframe::OneMinute),
            from: Some(NOW - 120),
            to: NOW - 30,
            ..quotes(&["crypto:BTC/USD"])
        };
        let pinned = Policy {
            provider: Some(taji_alpaca::provider()),
            ..Policy::default()
        };
        let answer = read_over(
            &ask,
            &pinned,
            &Paid::default(),
            &store,
            NOW - 30,
            (None, Decimal::ZERO),
            &|_| {},
            &|_, _, _| Ok(vec![bar(NOW - 120), bar(NOW - 60)]),
        )
        .expect("an answer");
        let part = &answer.parts[0];
        assert_eq!(
            bars_of(part).iter().map(|b| b.time).collect::<Vec<_>>(),
            [NOW - 120]
        );
        assert_eq!(part.through_utc, Some(NOW - 60));
    }

    #[test]
    fn a_refused_source_is_each_symbols_and_all_groups_refused_the_err() {
        let refusal = source::not_served(
            DataProduct::Bars,
            Some(Equity),
            vec![(taji_alpaca::provider(), "no".into())],
        );
        let calls = Mutex::default();
        let refuse_equity = |_: &Get, class| match class {
            Equity => Err(refusal.clone()),
            _ => Ok(vec![taji_alpaca::provider()]),
        };
        let answer = quotes_now(
            &quotes(&["equity:AAPL", "crypto:BTC/USD"]),
            NOW,
            &refuse_equity,
            &vendor(&[], &[], &calls),
        )
        .expect("crypto answered");
        assert_eq!(answer.parts.len(), 1);
        assert_eq!(answer.missing[0].error, refusal);
        let all = quotes_now(
            &quotes(&["equity:AAPL"]),
            NOW,
            &refuse_equity,
            &vendor(&[], &[], &calls),
        );
        assert_eq!(all, Err(refusal.clone()));
        let bars = Get {
            product: DataProduct::Bars,
            ..quotes(&["equity:AAPL"])
        };
        assert!(matches!(
            quotes_now(&bars, NOW, &refuse_equity, &vendor(&[], &[], &calls),),
            Err(ReadError::BadAsk { .. })
        ));
    }

    /// Order safety: a leg is dated by its book, else, off a real-time feed,
    /// by its last print, never by arrival; one undated leg, or a delayed
    /// feed, leaves the net undated.
    #[test]
    fn a_nets_legs_are_dated_by_book_else_real_time_print() {
        use taji_brokerage::chain::ChainRow;
        use taji_brokerage::spread::{NetLeg, NetQuote};
        let at = |s| jiff::Timestamp::from_second(s).expect("an instant");
        let arrived = at(1_800_000_010);
        // `ts` is the row's own: the vendor's book time for Alpaca, arrival
        // for TradeStation.
        let row = |contract, ts: Option<i64>, print: Option<i64>| {
            let mut row = ChainRow::listing("SPY", contract).expect("a contract");
            row.ts = ts.map(at);
            row.last_ts = print.map(at);
            row
        };
        let received = Some(arrived.as_second());
        let net = |provider, feed: Option<&str>, rows: [ChainRow; 2]| Net {
            net: NetQuote {
                bid: d(1.0),
                ask: d(1.0),
                mid: d(1.0),
                ts: Some(arrived),
            },
            legs: rows
                .into_iter()
                .map(|row| NetLeg {
                    instrument: row.instrument(),
                    side: Side::Buy,
                    ratio: 1,
                    row,
                })
                .collect(),
            provider,
            spot: None,
            feed: feed.map(String::from),
        };
        let (short, long) = ("SPY261016P00500000", "SPY261016P00495000");
        let printed = net(
            taji_tradestation::provider(),
            None,
            [
                row(short, received, Some(1_800_000_008)),
                row(long, received, Some(1_800_000_009)),
            ],
        );
        assert_eq!(net_book_ts(&printed), Some(at(1_800_000_008)));
        let unprinted = net(
            taji_tradestation::provider(),
            None,
            [
                row(short, received, Some(1_800_000_009)),
                row(long, received, None),
            ],
        );
        assert_eq!(net_book_ts(&unprinted), None);
        // Books undated, prints dated: real-time, the prints date the net;
        // delayed, nothing does.
        let printed_only = || {
            [
                row(short, None, Some(1_800_000_009)),
                row(long, None, Some(1_800_000_008)),
            ]
        };
        let real_time = net(taji_alpaca::provider(), Some("opra"), printed_only());
        assert_eq!(net_book_ts(&real_time), Some(at(1_800_000_008)));
        let delayed = net(taji_alpaca::provider(), Some("indicative"), printed_only());
        assert_eq!(net_book_ts(&delayed), None);
        let booked = net(
            taji_alpaca::provider(),
            Some("opra"),
            [
                row(short, Some(1_800_000_007), Some(1_800_000_009)),
                row(long, Some(1_800_000_009), Some(1_800_000_005)),
            ],
        );
        assert_eq!(net_book_ts(&booked), Some(at(1_800_000_007)));
    }

    /// A history-quote source answering ticks at `TO - 3 ..= TO + 1` seconds
    /// whatever it is asked, each ask kept.
    struct Tailed(Arc<Mutex<Vec<Unit>>>);

    const TO: i64 = 1_704_205_860;

    static TAILED: super::super::plugin::Facts = super::super::plugin::Facts {
        id: "quote-tail",
        reads: &[(Equity, DataProduct::Quotes, products::Span::History)],
        ..super::super::plugin::Facts::NONE
    };

    #[async_trait::async_trait]
    impl super::super::plugin::Source for Tailed {
        fn facts(&self) -> &'static super::super::plugin::Facts {
            &TAILED
        }

        fn seat(&self, _: &super::super::plugin::Cx) -> Option<super::super::plugin::Seated> {
            Some(super::super::plugin::Seated {
                history: None,
                live: None,
                kept: true,
            })
        }

        async fn probe(&self, _: &super::super::plugin::Cx) -> Option<super::super::plugin::Plan> {
            None
        }

        async fn read(
            &self,
            _: &super::super::plugin::Cx,
            ask: &Unit,
        ) -> Result<Value, taji_plugin::vendor::VendorError> {
            self.0.lock().expect("the asks").push(ask.clone());
            let provider = ProviderId::from_wire(TAILED.id).expect("registered");
            let rows: Vec<Value> = (TO - 3..=TO + 1)
                .map(|second| {
                    let tick = QuoteTick {
                        volume: None,
                        day: None,
                        symbol: "AAPL".into(),
                        class: Equity,
                        provider,
                        bid_price: Some(Decimal::from(second - TO + 10)),
                        ask_price: Some(Decimal::from(second - TO + 11)),
                        bid_size: None,
                        ask_size: None,
                        ts_event: Some(second * 1_000_000_000),
                        ts_init: second * 1_000_000_000,
                        delayed: None,
                        halted: None,
                        session: None,
                    };
                    serde_json::to_value(tick).expect("a tick")
                })
                .collect();
            Ok(json!({ "rows": rows }))
        }
    }

    /// `g` off a hub whose one source is [`Tailed`]: its part's tick seconds,
    /// and each ask the source saw.
    async fn tailed(g: Get) -> (Vec<i64>, Vec<Unit>) {
        let (part, seen) = tailed_on(Store::temp(), g, None).await;
        (tick_seconds(&part), seen)
    }

    /// [`tailed`] over `store`, pinned to `pin` where set: its one part.
    async fn tailed_on(store: Store, g: Get, pin: Option<ProviderId>) -> (Part, Vec<Unit>) {
        let asks = Arc::new(Mutex::new(Vec::new()));
        let source = Arc::new(Tailed(asks.clone())) as Arc<dyn super::super::plugin::Source>;
        let hub = Hub::sourced(
            Vec::new(),
            vec![source],
            tokio::runtime::Handle::current(),
            store,
        );
        hub.reseat(ProviderId::from_wire(TAILED.id).expect("registered"));
        let policy = Policy {
            provider: pin,
            ..Policy::default()
        };
        let answer = hub
            .fetch(&g, &policy, &Paid::default())
            .await
            .expect("an answer");
        assert_eq!(answer.missing.len(), 0, "{:?}", answer.missing);
        let seen = asks.lock().expect("the asks").clone();
        (answer.parts.into_iter().next().expect("a part"), seen)
    }

    /// The seconds of a quotes part's ticks.
    fn tick_seconds(part: &Part) -> Vec<i64> {
        use arrow::array::TimestampMicrosecondArray;
        let batch = part.rows.batch().expect("a batch");
        let ts = batch["ts"]
            .as_any()
            .downcast_ref::<TimestampMicrosecondArray>()
            .expect("micros");
        ts.values().iter().map(|us| us / 1_000_000).collect()
    }

    /// A quote tail reaches the source with its `limit` and no `from`, and
    /// answers the newest `limit` quotes at or before `to`, oldest first.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_quote_tail_carries_its_limit_to_the_source() {
        let g = Get {
            limit: Some(2),
            ..crate::hub::fake::reference_get(DataProduct::Quotes, Equity, &["AAPL"], &[], None)
        };
        let g = Get { to: TO, ..g };
        let (seconds, seen) = tailed(g).await;
        assert_eq!(seconds, [TO - 1, TO]);
        let asked: Vec<_> = seen.iter().map(|u| (u.from, u.to, u.limit)).collect();
        assert_eq!(asked, [(None, Some(TO), Some(2))]);
    }

    /// A quote span reaches the source with no `limit`: the hub pages it,
    /// a page ending on a whole second.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_quote_span_reaches_the_source_unlimited() {
        let g = Get {
            from: Some(TO - 10),
            to: TO,
            limit: Some(2),
            ..crate::hub::fake::reference_get(DataProduct::Quotes, Equity, &["AAPL"], &[], None)
        };
        let (seconds, seen) = tailed(g).await;
        assert_eq!(seconds, [TO - 3]);
        let asked: Vec<_> = seen.iter().map(|u| (u.from, u.to, u.limit)).collect();
        assert_eq!(asked, [(Some(TO - 10), Some(TO), None)]);
    }

    /// AAPL's quote tail at [`TO`], `limit` deep.
    fn tail_get(limit: usize) -> Get {
        Get {
            limit: Some(limit),
            to: TO,
            ..crate::hub::fake::reference_get(DataProduct::Quotes, Equity, &["AAPL"], &[], None)
        }
    }

    /// `provider`'s tape of AAPL's quotes, a row at each of `seconds`, the
    /// quote standing there received at `received(second)`.
    fn taped(
        store: &Store,
        provider: ProviderId,
        seconds: std::ops::Range<i64>,
        received: impl Fn(i64) -> i64,
    ) {
        let aapl: Subject = "equity:AAPL".parse().expect("an item");
        let key = crate::hub::store::ProductKey::tape(provider, DataProduct::Quotes, &aapl)
            .expect("a class");
        let rows: Vec<_> = seconds
            .clone()
            .map(|second| {
                let at = received(second);
                let tick = QuoteTick {
                    volume: None,
                    day: None,
                    symbol: "AAPL".into(),
                    class: Equity,
                    provider,
                    bid_price: Some(Decimal::from(at)),
                    ask_price: Some(Decimal::from(at + 1)),
                    bid_size: None,
                    ask_size: None,
                    ts_event: None,
                    ts_init: at * 1_000_000_000,
                    delayed: Some(false),
                    halted: None,
                    session: None,
                };
                (second, serde_json::to_string(&tick).expect("a tick"))
            })
            .collect();
        store.keep(&key, &rows, seconds.end).expect("kept");
        store.settled().expect("landed");
    }

    /// [`Tailed`]'s provider, registered before its hub is built.
    fn tailed_provider() -> ProviderId {
        ProviderId::register(TAILED.id).expect("an id")
    }

    /// A tail whose `to` the tape holds is the store's: the source is not
    /// asked and the pull log gains no row.
    #[tokio::test(flavor = "multi_thread")]
    async fn tape_tail_at_a_recorded_to_reads_the_store() {
        let store = Store::temp();
        taped(&store, tailed_provider(), TO - 5..TO + 1, |s| s);
        let pulls = store.pull_rows().expect("the log").len();
        let (part, seen) = tailed_on(store.clone(), tail_get(3), None).await;
        assert!(seen.is_empty(), "{seen:?}");
        assert_eq!(
            (part.source, part.provider),
            (Source::Store, Some(tailed_provider()))
        );
        assert_eq!(tick_seconds(&part), [TO - 2, TO - 1, TO]);
        assert_eq!(store.pull_rows().expect("the log").len(), pulls);
    }

    /// A tail whose `to` the tape lacks asks the vendor as before.
    #[tokio::test(flavor = "multi_thread")]
    async fn tape_tail_at_an_unrecorded_to_asks_the_vendor() {
        let store = Store::temp();
        taped(&store, tailed_provider(), TO - 5..TO, |s| s);
        let (part, seen) = tailed_on(store, tail_get(2), None).await;
        assert_eq!(seen.len(), 1);
        assert_eq!(part.source, Source::Vendor);
        assert_eq!(tick_seconds(&part), [TO - 1, TO]);
    }

    /// A pin whose tape holds nothing asks the vendor, though another
    /// provider's tape holds `to`.
    #[tokio::test(flavor = "multi_thread")]
    async fn tape_tail_pinned_to_a_holder_of_nothing_asks_the_vendor() {
        let store = Store::temp();
        taped(&store, taji_alpaca::provider(), TO - 5..TO + 1, |s| s);
        let (part, seen) = tailed_on(store, tail_get(2), Some(tailed_provider())).await;
        assert_eq!(seen.len(), 1);
        assert_eq!(
            (part.source, part.provider),
            (Source::Vendor, Some(tailed_provider()))
        );
    }

    /// A quote standing across seconds repeats in the tape and is answered
    /// once.
    #[tokio::test(flavor = "multi_thread")]
    async fn tape_tail_repeats_collapse() {
        let store = Store::temp();
        taped(&store, tailed_provider(), TO - 4..TO + 1, |s| {
            if s < TO - 1 { TO - 5 } else { TO - 2 }
        });
        let (part, seen) = tailed_on(store, tail_get(5), None).await;
        assert!(seen.is_empty(), "{seen:?}");
        assert_eq!(tick_seconds(&part), [TO - 5, TO - 2]);
    }
}
