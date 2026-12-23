//! [`Hub::series`]: one symbol's bars from an instant, then live, as one
//! series with its gaps ([`coverage`]). Its base is the minute (a seconds
//! series' the second, [`super::feed::base`]), named minutes below. A gap is found on an event (a read
//! landing, a stream span breaking, a span's first close) and asked once per
//! span, and again the second its providers hold through its end
//! ([`super::held_from`]); one still a gap then is asked again on a backoff
//! ([`ASKS`]), never before a vendor's `rest_after`. Each ask is a deadline
//! on the hub's clock that needs no live close. What stays unfilled is
//! reported.
//!
//! What a level and the stream vouch may still lack bars: a dense series'
//! runs its calendar expects and no bar sent fills ([`coverage::suspect`]), an
//! upper level's judged at the size its bars fold from ([`Series::tier`]),
//! found at the history and each close, are gaps too, asked as the rest with
//! `refresh` off the level's provider. One read answered once complete is
//! the vendor's answer: its run is verified, no longer a gap. A metered
//! provider's are reported, never asked.
//!
//! The stream vouches spans for this series alone, in memory. A span opens at
//! the base after each break, a delayed feed's delay before it: the hold
//! opening, a re-dial or the relay's lag at [`Feed::landed`], the hold's lag
//! at the second it was seen, a lapse at the second the hold re-opens; never
//! inside the span before it. Each closed bar moves its end past it; one before its
//! start never does. A minute forwarded forming and never closed before a
//! later close ends the span at that minute.
//!
//! History vouches what the store holds, but a first load's only up to its
//! tip, its last bar's end: the minute that just closed may not have been out
//! yet. That stretch is filled, with `refresh`, at the first span's first
//! close, by when every minute in it has closed.
//!
//! Where no provider streams the bars, no close comes: the history past the
//! tip is read each minute its provider holds more of, and its whole bars are
//! the closes ([`Series::tailed`]). A metered provider's never is.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use taji_brokerage::calendar::SessionCalendar;
use taji_brokerage::read::meta;
use taji_brokerage::{
    DataProduct, EquitySession, Get, InstrumentClass, Interval, Miss, Part, Policy, ProviderId,
    ReadError, Segment, StreamAsk, Subject,
};
use taji_types::{Adjustment, OHLCV, Timeframe, bar_start};
use tokio::sync::broadcast;

use super::store::Store;
use super::{Feed, FeedEvent, Hub, compose, coverage, products, source, store};

/// A lapsed hold's re-opens never wait longer than this, so a refusing
/// vendor is not hammered.
const RETRY_CAP: Duration = Duration::from_secs(5);

/// The most calendar days an intraday scroll-back chunk reaches past its
/// bars' own span: a weekend plus a holiday.
const CLOSED_MARKET_DAYS: i64 = 3;

const DAY: i64 = 86_400;

/// The reads one ask of a series sends at most, its chunks widening past
/// that: three 4h viewports are 142 chunks of 1,000 minutes, against a
/// provider's 200 requests a minute.
const CHART_READS: usize = 20;

/// The minutes a first read of a tier folded from them holds at most
/// (`FIRST_PAINT_MAX` in `taji::data`).
const FOLDED_MINUTES: usize = 1_000;

/// A daily equity series re-reads its forming day at most this often while
/// minutes close.
const DAY_EVERY_S: i64 = 60;

/// How long a forming-day read may take before it counts as refused.
const DAY_READ: Duration = Duration::from_secs(5);

/// The asks of one gap, once its end is complete, per span: the first
/// [`BACKOFF_S`] after the one before, doubling to [`BACKOFF_CAP_S`].
const ASKS: u32 = 6;
const BACKOFF_S: i64 = 60;
const BACKOFF_CAP_S: i64 = 900;

/// An unstreamed series' tail is read once a minute ([`Series::tailed`]), this
/// long after the provider first holds one: a vendor publishes its bar seconds
/// after the close.
const POLL_S: i64 = 60;
const POLL_AFTER_S: i64 = 3;

pub use taji_plugin::vendor::Day;

/// What [`Hub::series`] is asked.
#[derive(Debug, Clone, PartialEq)]
pub struct SeriesAsk {
    pub symbol: Subject,
    pub timeframe: Timeframe,
    /// `None` is the basis the hub's walk answers.
    pub adjustment: Option<Adjustment>,
    pub session: EquitySession,
    pub from: i64,
}

/// What a [`Series`] delivers.
#[derive(Debug, Clone, PartialEq)]
pub enum SeriesEvent {
    /// The bars at the ask's timeframe; above intraday, `minutes` are today's
    /// 1m bars from the session open, the fold's seed. Sent again after a
    /// D/W/M hold re-opens or a daily gap fills.
    History {
        bars: Vec<OHLCV>,
        minutes: Vec<OHLCV>,
        gaps: Vec<(i64, i64)>,
        /// Which provider answers each stretch of a composed history.
        segments: Vec<Segment>,
    },
    /// A base bar, 1m or a seconds series' 1 s ([`super::feed::base`]):
    /// live, or a fill's.
    Closed(OHLCV),
    Forming(OHLCV),
    /// The whole current set, sent when it changes.
    Gaps(Vec<(i64, i64)>),
    /// [`Series::segments`], sent as a close grows the stream's span.
    Segments(Vec<Segment>),
    Refused(ReadError),
    /// A daily equity's forming day inside today's session: after each
    /// `History`, then on a close at most every [`DAY_EVERY_S`]; `None` where
    /// no ranked provider serves one. Once more at each session's end, any
    /// class's ([`Series::at_session_end`]): the bar is final from then.
    Day(Option<Day>),
}

/// One symbol's bars and its live base side, 1m or 1 s ([`Hub::series`]).
pub struct Series {
    hub: Arc<Hub>,
    /// The hub's store, as this series' reads see it: with what they queued.
    landing: Store,
    ask: SeriesAsk,
    policy: Policy,
    started: bool,
    feed: Option<Feed>,
    events: Option<broadcast::Receiver<FeedEvent>>,
    /// The upstream's [`Feed::landed`] last seen.
    landed: Option<i64>,
    /// The provider the hold opened on.
    stream: Option<ProviderId>,
    /// On an equity's `24h` series, whether the hold opened overnight.
    night: Option<bool>,
    /// While a lapsed hold is closed: when it is opened again.
    retry: Option<tokio::time::Instant>,
    /// The re-opens refused, or lapsed with nothing delivered, since the
    /// hold last delivered a bar.
    refusals: u32,
    /// Whether the hold delivered a bar since it opened.
    delivered: bool,
    spans: Spans,
    /// The 1m level: on the 1m tier the history's; on a 5m or 30m tier from
    /// its last bar's start; above intraday today's seed.
    minutes: Level,
    /// The level of a tier above 1m: 5m, 30m or D.
    upper: Option<Level>,
    /// The basis every read after the first asks: the first's.
    basis: Option<Adjustment>,
    /// The seam a read was refused at: no read reaches before its `at`, a
    /// scroll-back that would is refused with it, and the gaps state the span
    /// it cut off.
    seam: Option<Seam>,
    /// Each gap a fill asked for since the last span's first close; a gap
    /// inside one asked is that ask's ([`Self::tried`]).
    tried: BTreeMap<(i64, i64), Tried>,
    /// The upper level's and the minute level's gaps a fill was refused for,
    /// until a read of them answers: a refused read may still have stored
    /// its bars, so the store would vouch them.
    refused: Refusals,
    /// The wall second the next gap is asked ([`Self::due`]), as of the last
    /// [`Self::recompute`].
    due: Option<i64>,
    /// No fill asks before this wall second: a vendor's latest `rest_after`.
    rest: i64,
    /// While no hold ever opened: the wall second the tail is read next
    /// ([`Self::tailed`]).
    poll: Option<i64>,
    /// Where the last tail answered ended.
    polled: Option<i64>,
    sent: Vec<(i64, i64)>,
    /// The bar starts sent: an upper level's at the size they fold from
    /// ([`Series::tier`]), else the history's and each close.
    shown: BTreeSet<i64>,
    /// The suspect runs less those verified, as of the last [`Self::suspected`].
    suspects: Vec<(i64, i64)>,
    /// Suspect runs a read answered once complete: the vendor's answer.
    verified: Vec<(i64, i64)>,
    /// The wall second of the last forming-day read.
    day_at: Option<i64>,
    /// The last forming day served this session.
    held: Option<Day>,
    /// The end of the session a daily series' bar runs in.
    ends: Option<i64>,
    out: VecDeque<SeriesEvent>,
    /// What the seed's failures have said, so a repeat is not said again.
    seeding: SeedLog,
}

/// The seed's log line: said when its reason differs from the last said, and
/// once more when a seed succeeds after one.
#[derive(Default)]
struct SeedLog {
    said: Option<String>,
}

impl SeedLog {
    /// The line to log for a seed that `failed` with a reason, or succeeded.
    fn note(&mut self, failed: Option<String>) -> Option<String> {
        match failed {
            Some(why) if self.said.as_ref() == Some(&why) => None,
            Some(why) => {
                let line = format!("no seed minutes: {why}");
                self.said = Some(why);
                Some(line)
            }
            None => self.said.take().map(|_| "seed minutes read again".into()),
        }
    }
}

impl Hub {
    /// `ask`'s series; nothing is read until its first [`Series::recv`].
    /// History reads go on `policy`, later ones pinned to the provider that
    /// answered the first unless it was composed. A `policy.provider` pin
    /// holds every read and the stream: nothing falls through to another
    /// provider. The session is the ask's view of its class's bars
    /// ([`EquitySession::for_bars`]).
    #[must_use]
    pub fn series(self: &Arc<Self>, ask: &SeriesAsk, policy: &Policy) -> Series {
        let session = (ask.symbol.class()).map_or(EquitySession::Regular, |class| {
            ask.session.for_bars(class, ask.timeframe)
        });
        Series {
            hub: self.clone(),
            landing: self.store.landing(),
            ask: SeriesAsk {
                session,
                ..ask.clone()
            },
            policy: *policy,
            started: false,
            feed: None,
            events: None,
            landed: None,
            stream: None,
            night: None,
            retry: None,
            refusals: 0,
            delivered: false,
            spans: Spans::new(super::feed::base(ask.timeframe).seconds()),
            minutes: Level::new(
                None,
                if base_tier(&ask.symbol, ask.timeframe) {
                    ask.timeframe
                } else {
                    super::feed::base(ask.timeframe)
                },
                ask.from,
            ),
            upper: None,
            basis: ask.adjustment,
            seam: None,
            tried: BTreeMap::new(),
            refused: (Vec::new(), Vec::new()),
            due: None,
            rest: i64::MIN,
            poll: None,
            polled: None,
            sent: Vec::new(),
            shown: BTreeSet::new(),
            suspects: Vec::new(),
            verified: Vec::new(),
            day_at: None,
            held: None,
            ends: None,
            out: VecDeque::new(),
            seeding: SeedLog::default(),
        }
    }
}

impl Series {
    /// The next event; the first call loads the history and opens the
    /// stream. Not cancel-safe while a read runs: a dropped call loses it.
    pub async fn recv(&mut self) -> SeriesEvent {
        match self.recv_or(std::future::pending::<Infallible>()).await {
            Ok(event) => event,
            Err(never) => match never {},
        }
    }

    /// [`Self::recv`], or `other`'s output should it finish while the series
    /// waits on its stream or a re-open, never while a read runs: a caller
    /// races its own asks against the series and loses nothing.
    pub async fn recv_or<T>(&mut self, other: impl Future<Output = T>) -> Result<SeriesEvent, T> {
        tokio::pin!(other);
        loop {
            if let Some(event) = self.out.pop_front() {
                return Ok(event);
            }
            if !self.started {
                self.started = true;
                self.load().await;
                continue;
            }
            let at = |at| tokio::time::Instant::now() + self.hub.until(at);
            let (due, poll) = (self.due.map(at), self.poll.map(at));
            let Some(events) = self.events.as_mut() else {
                if self.retry.is_none() && due.is_none() && poll.is_none() {
                    return Err(other.await);
                }
                tokio::select! {
                    () = sleep_to(self.retry) => self.retried().await,
                    () = sleep_to(due) => self.ripened().await,
                    () = sleep_to(poll) => self.tailed().await,
                    out = &mut other => return Err(out),
                }
                continue;
            };
            let got = tokio::select! {
                got = events.recv() => got,
                () = sleep_to(due) => {
                    self.ripened().await;
                    continue;
                }
                out = &mut other => return Err(out),
            };
            match got {
                Ok(FeedEvent::Closed {
                    bar,
                    confirmed: true,
                }) => {
                    (self.delivered, self.refusals) = (true, 0);
                    self.closed(bar).await;
                }
                // An unconfirmed close stays unclosed here: the vendor's own
                // close of it, else the next close cutting it out as a gap
                // history fills, closes it.
                Ok(
                    FeedEvent::Forming(bar)
                    | FeedEvent::Closed {
                        bar,
                        confirmed: false,
                    },
                ) => {
                    (self.delivered, self.refusals) = (true, 0);
                    self.redialed();
                    self.spans.forming(bar.time);
                    if self.kept(&bar) {
                        self.out.push_back(SeriesEvent::Forming(bar));
                    }
                }
                Ok(FeedEvent::Lapsed(why)) => {
                    log::info!("series {}: lapsed ({why}), re-opening", self.ask.symbol);
                    self.lapsed().await;
                }
                Ok(FeedEvent::PlanRefused(why)) => {
                    log::info!("series {}: refused ({why}), re-routing", self.ask.symbol);
                    self.refused().await;
                }
                // A minute wire's is for good (a continuous its provider
                // states no contract of): no re-open, as a refused open.
                Ok(FeedEvent::Refused(why)) => {
                    self.spans.close();
                    (self.feed, self.events) = (None, None);
                    self.out.push_back(SeriesEvent::Refused(why));
                }
                Err(broadcast::error::RecvError::Lagged(lost)) => {
                    log::warn!("series {}: lagged by {lost} events", self.ask.symbol);
                    self.broke(self.hub.wall());
                    self.recompute();
                }
                Err(broadcast::error::RecvError::Closed) => self.lapsed().await,
            }
        }
    }

    /// The hold the stream is on; `None` while none is.
    #[must_use]
    pub fn feed(&self) -> Option<&Feed> {
        self.feed.as_ref()
    }

    /// The provider the history at the ask's timeframe was read off.
    #[must_use]
    pub fn provider(&self) -> Option<ProviderId> {
        self.upper.as_ref().unwrap_or(&self.minutes).provider
    }

    /// Which provider answers each stretch at the ask's timeframe: the
    /// history's, then, on an intraday one, the stream's vouched span, named
    /// and never checked (the two share no stored minute at the first close).
    /// Empty where one series' history is all there is.
    #[must_use]
    pub fn segments(&self) -> Vec<Segment> {
        let level = self.upper.as_ref().unwrap_or(&self.minutes);
        let spans = self.spans.all();
        let mut vouched = spans.iter().filter(|(start, end)| start < end);
        let (Some(provider), Some(&(from_utc, _)), Some(&(_, to_utc)), true) = (
            self.stream,
            vouched.clone().next(),
            vouched.next_back(),
            self.ask.timeframe.is_intraday(),
        ) else {
            return level.segments.clone();
        };
        let whole = level.provider.map(|provider| Segment {
            provider,
            from_utc: level.from,
            to_utc: from_utc,
        });
        let history = if level.segments.is_empty() {
            whole.as_slice()
        } else {
            &level.segments
        };
        let stream = Segment {
            provider,
            from_utc,
            to_utc,
        };
        joined(&cut_at(history, from_utc), &[stream])
    }

    /// Where the series starts now.
    #[must_use]
    pub fn start(&self) -> i64 {
        self.upper.as_ref().unwrap_or(&self.minutes).from
    }

    /// `[from, start)` back from the series' start in [`Self::chunk_starts`]'
    /// chunks, all read at once: [`Self::extend`] without its widening, so
    /// the series starts where asked, never before a refused seam.
    ///
    /// # Errors
    /// [`Self::extend`]'s.
    pub async fn reach(
        &mut self,
        from: i64,
        newer: impl FnMut(Vec<OHLCV>, Option<ProviderId>, &[Segment]),
    ) -> Result<(Vec<OHLCV>, Option<ProviderId>), ReadError> {
        let level = self.upper.as_ref().unwrap_or(&self.minutes);
        let starts = self.chunk_starts(from, level.from, level.provider);
        self.extend(&starts, false, newer).await
    }

    /// [`Self::reach`] with [`Self::extend`]'s widening: a scroll-back.
    ///
    /// # Errors
    /// [`Self::extend`]'s.
    pub async fn scroll(
        &mut self,
        from: i64,
        newer: impl FnMut(Vec<OHLCV>, Option<ProviderId>, &[Segment]),
    ) -> Result<(Vec<OHLCV>, Option<ProviderId>), ReadError> {
        let level = self.upper.as_ref().unwrap_or(&self.minutes);
        let starts = self.chunk_starts(from, level.from, level.provider);
        self.extend(&starts, true, newer).await
    }

    /// Each chunk's start of a read of `[from, to)`, newest first, the last
    /// `from`: `provider`'s first-paint size ([`Self::first_bars`]), wider
    /// where that is more than [`CHART_READS`] reads; one read off a provider
    /// with no such size. A boundary is a bar's start.
    fn chunk_starts(&self, from: i64, to: i64, provider: Option<ProviderId>) -> Vec<i64> {
        let Some(bars) = (self.first_bars(provider)).filter(|_| self.ask.timeframe.is_intraday())
        else {
            return vec![from];
        };
        let starts = self.cut(from, to, bars);
        if starts.len() <= CHART_READS {
            return starts;
        }
        self.cut(from, to, (starts.len() * bars).div_ceil(CHART_READS))
    }

    /// Each start of `[from, start)` cut back from `start` into chunks of
    /// `bars` bars off the session calendar, newest first, the last `from`.
    fn cut(&self, from: i64, start: i64, bars: usize) -> Vec<i64> {
        let Some(class) = self.ask.symbol.class() else {
            return vec![from];
        };
        let (symbol, tf, session) = (self.ask.symbol.key(), self.ask.timeframe, self.ask.session);
        let mut starts = Vec::new();
        let mut at = start;
        loop {
            let next = super::tail_start(&symbol, class, tf, session, bars, at);
            if next <= from || next >= at {
                break;
            }
            starts.push(next);
            at = next;
        }
        starts.push(from);
        starts
    }

    /// The bars of the ask's timeframe a first paint's request of `provider`
    /// holds ([`taji_brokerage::data_request::ProviderCap::first`]), at least
    /// one; `None` one request. An hour tier folded from its vendor's 30m is
    /// cut at 30m's size, the bars it asks.
    fn first_bars(&self, provider: Option<ProviderId>) -> Option<usize> {
        let interval = Interval::of_item(self.ask.timeframe, &self.ask.symbol);
        let cap = super::bars_cap(provider?)?;
        let asked = match (interval.is_hours(), provider, self.ask.symbol.class()) {
            (true, Some(provider), Some(class)) => Interval::of(
                super::fetched(provider, class, self.ask.session, interval),
                None,
            ),
            _ => interval,
        };
        let per = self.ask.timeframe.seconds() / asked.timeframe().seconds();
        Some((cap.first(asked)? / usize::try_from(per).ok()?.max(1)).max(1))
    }

    /// The provider a read of the ask ranks first: its pin, else the hub's
    /// best.
    fn ranked(&self, now: i64) -> Option<ProviderId> {
        let class = self.ask.symbol.class()?;
        self.policy.provider.or_else(|| {
            let g = Get {
                timeframe: Some(self.ask.timeframe),
                session: Some(self.read_session(self.ask.timeframe, now)),
                ..Get::new(DataProduct::Bars, vec![self.ask.symbol.clone()], now)
            };
            let ranked = (self.hub).source(&g, products::Span::History, class, &self.policy);
            ranked.ok()?.first().copied()
        })
    }

    /// On an intraday equity `24h` series no provider reads the history of,
    /// `extended`, where one does: its hours nest in `24h`'s, the night left
    /// a gap.
    fn nested(&self, now: i64) -> Option<EquitySession> {
        if !self.h24() || !self.ask.timeframe.is_intraday() {
            return None;
        }
        let ranks = |session| {
            let g = Get {
                timeframe: Some(self.ask.timeframe),
                session: Some(session),
                ..Get::new(DataProduct::Bars, vec![self.ask.symbol.clone()], now)
            };
            let class = InstrumentClass::Equity;
            (self
                .hub
                .source(&g, products::Span::History, class, &self.policy))
            .is_ok_and(|ranked| !ranked.is_empty())
        };
        let extended = EquitySession::Extended;
        (!ranks(EquitySession::H24) && ranks(extended)).then_some(extended)
    }

    /// The session every read at `tf` asks: an intraday one the series'
    /// minutes' ([`Self::minute_session`]), or [`Self::nested`]'s where
    /// that ranks; a coarser one the ask's own.
    fn read_session(&self, tf: Timeframe, now: i64) -> EquitySession {
        if tf.is_intraday() {
            (self.nested(now)).unwrap_or_else(|| self.minute_session())
        } else {
            self.ask.session
        }
    }

    /// The chunks `[starts[k], starts[k - 1])` back from the series' start
    /// (`starts` newest first) at the ask's timeframe, read at once and
    /// applied newest first, the series' start moved past each: every chunk
    /// but the walk's last goes to `newer` as soon as it and every newer one
    /// have landed, with the history's segments after it; the last is
    /// returned, with the provider that answered. A refusal, or the series
    /// starting at a seam, ends the walk: the older chunks are dropped.
    ///
    /// Each read checks the joins in its `(from, before]`, the one with the
    /// bars on screen among them, and a seam inside a chunk is read again
    /// from it. A refused intraday chunk of one series is what the store
    /// holds of it, off no provider; a composed one's read already answered
    /// all its members hold. With `widen`, the oldest chunk, intraday, widens
    /// a day at a time while it holds fewer bars than its span does, by
    /// [`CLOSED_MARKET_DAYS`] at most, as its store answer does: the newer
    /// ones have the next chunk past them. Nothing before a refused seam is
    /// read.
    ///
    /// # Errors
    /// A chunk's refusal, where the store holds no bar of it or it is
    /// composed; the seam's, where the series starts at it.
    pub async fn extend(
        &mut self,
        starts: &[i64],
        widen: bool,
        mut newer: impl FnMut(Vec<OHLCV>, Option<ProviderId>, &[Segment]),
    ) -> Result<(Vec<OHLCV>, Option<ProviderId>), ReadError> {
        use futures_util::StreamExt;
        let level = self.upper.as_ref().unwrap_or(&self.minutes);
        let (start, mut segments) = (level.from, level.segments.clone());
        let share = self.hub.reach_share(level.provider, &self.ask.symbol);
        let mut last = Ok((Vec::new(), level.provider));
        let (mut landed, mut shown) = (Vec::new(), Vec::new());
        let chunks: Vec<_> = (starts.iter().enumerate())
            .map(|(k, &from)| {
                let before = k.checked_sub(1).map_or(start, |n| starts[n].min(start));
                self.chunk(from, before, widen && k + 1 == starts.len())
            })
            .collect();
        let mut reads = futures_util::stream::iter(chunks).buffered(share.max(1));
        while let Some(chunk) = reads.next().await {
            let ends = chunk.ends || landed.len() + 1 == starts.len();
            let got = chunk.got.map(|(bars, provider, read)| {
                segments = joined(&cut_at(&read, chunk.before), &segments);
                (bars, provider)
            });
            landed.push((chunk.from, chunk.seams, got.is_ok()));
            if let Ok((bars, _)) = &got {
                shown.extend(bars.iter().map(|bar| bar.time));
            }
            match got {
                Ok((bars, provider)) if !ends => newer(bars, provider, &segments),
                got => {
                    last = got;
                    break;
                }
            }
        }
        drop(reads);
        let mut from = start;
        for (at, seams, applied) in landed {
            for (asked, why) in seams {
                self.floored(asked, &Err(why));
            }
            if applied {
                from = from.min(at);
            }
        }
        if from < start {
            let (symbol, session) = (self.ask.symbol.clone(), self.ask.session);
            let level = self.upper.as_mut().unwrap_or(&mut self.minutes);
            level.from = from;
            level.segments = segments;
            level
                .refresh(&self.landing, &symbol, session, self.hub.wall())
                .await;
        }
        let shown = self.starts(shown, (from, start)).await;
        self.shown.extend(shown);
        self.recompute();
        last
    }

    /// `[from, before)` read for [`Self::extend`], not applied; with
    /// `widen`, widened and reaching the store past its span.
    async fn chunk(&self, from: i64, before: i64, widen: bool) -> Chunk {
        let tf = self.ask.timeframe;
        let level = self.upper.as_ref().unwrap_or(&self.minutes);
        let provider = level.pin();
        let composed = !level.segments.is_empty();
        let mut floor = self.floor();
        let mut seams = Vec::new();
        let refused = |why, seams| Chunk {
            from,
            before,
            got: Err(why),
            seams,
            ends: true,
        };
        if from < floor
            && floor >= before
            && let Some(seam) = &self.seam
        {
            return refused(seam.error(), seams);
        }
        let mut from = from.max(floor);
        if from >= before {
            return Chunk {
                from: before,
                before,
                got: Ok((Vec::new(), level.provider, Vec::new())),
                seams,
                ends: false,
            };
        }
        // A seam a read is refused at floors every later one, as `floored` will.
        let seamed =
            |asked: i64, got: &Result<Read, ReadError>, floor: &mut i64, seams: &mut Vec<_>| {
                if let Err(why @ ReadError::Seam { at, .. }) = got {
                    *floor = (*floor).max(*at);
                    seams.push((asked, why.clone()));
                }
            };
        let got = loop {
            let got = self.later(tf, from, before, provider).await;
            seamed(from, &got, &mut floor, &mut seams);
            match &got {
                Err(ReadError::Seam { at, .. }) if (from + 1..before).contains(at) => from = *at,
                _ => break got,
            }
        };
        let count = usize::try_from((before - from) / tf.seconds().max(1)).unwrap_or(0);
        let mut start = from;
        let (mut bars, mut answered, mut segments) = match got {
            Ok(read) => (read.bars, read.provider, read.segments),
            Err(why) if tf.is_intraday() && !composed && !matches!(why, ReadError::Seam { .. }) => {
                if widen {
                    start = (from - CLOSED_MARKET_DAYS * DAY).max(floor);
                }
                // No bar stored stays the refusal, else the start moves past a span never read.
                match self.stored(start, before).await {
                    Some(bars) if !bars.is_empty() => (bars, None, Vec::new()),
                    _ => return refused(why, seams),
                }
            }
            Err(why) => return refused(why, seams),
        };
        let mut days = 0;
        while widen
            && tf.is_intraday()
            && start == from - days * DAY
            && days < CLOSED_MARKET_DAYS
            && from - (days + 1) * DAY >= floor
            && bars.len() < count
        {
            days += 1;
            let wider = self.later(tf, from - days * DAY, before, provider).await;
            seamed(from - days * DAY, &wider, &mut floor, &mut seams);
            match wider {
                Ok(wider) => {
                    (bars, answered, segments, start) = (
                        wider.bars,
                        wider.provider,
                        wider.segments,
                        from - days * DAY,
                    )
                }
                Err(_) => break,
            }
        }
        bars.retain(|bar| (start..before).contains(&bar.time));
        Chunk {
            from: start,
            before,
            got: Ok((bars, answered, segments)),
            seams,
            ends: start <= floor,
        }
    }

    /// The instant no read reaches before: a refused seam's.
    fn floor(&self) -> i64 {
        self.seam.as_ref().map_or(i64::MIN, |seam| seam.at)
    }

    /// `got`, a read from `from`, refused at a seam past the floor: the
    /// floor moved to it.
    fn floored(&mut self, from: i64, got: &Result<Read, ReadError>) {
        if let Err(ReadError::Seam {
            providers,
            at,
            reason,
        }) = got
            && *at > self.floor()
        {
            let asked = (self.seam.as_ref()).map_or(from, |seam| seam.asked.min(from));
            self.seam = Some(Seam {
                asked,
                at: *at,
                providers: providers.clone(),
                reason: reason.clone(),
            });
        }
    }

    /// A read back from `to`, the series' start, pinned to `provider`,
    /// checking the joins in `(from, to]`; refused, asked again unpinned
    /// unless the series is: a sim symbol's store answers no pin.
    async fn later(
        &self,
        tf: Timeframe,
        from: i64,
        to: i64,
        provider: Option<ProviderId>,
    ) -> Result<Read, ReadError> {
        let pinned = Policy {
            provider: provider.or(self.policy.provider),
            joins: Some((from + 1, to)),
            ..self.policy
        };
        match self.read(tf, from, to, &pinned).await {
            Err(_) if provider.is_some() && self.policy.provider.is_none() => {
                let unpinned = Policy {
                    provider: None,
                    ..pinned
                };
                self.read(tf, from, to, &unpinned).await
            }
            got => got,
        }
    }

    /// The session the series' minutes read in: an intraday series' own
    /// view; a coarser one's its class's 1m default, so a future's day folds
    /// its whole Globex tape.
    fn minute_session(&self) -> EquitySession {
        match self.ask.symbol.class() {
            Some(class) if !self.ask.timeframe.is_intraday() => {
                EquitySession::default_for(class, Timeframe::OneMinute)
            }
            _ => self.ask.session,
        }
    }

    /// Whether the minute `bar` is in the series' session, as the store cuts it.
    pub(super) fn kept(&self, bar: &OHLCV) -> bool {
        self.ask.symbol.class().is_none_or(|class| {
            let session = self.minute_session();
            !store::cut(vec![*bar], &self.ask.symbol.key(), class, session).is_empty()
        })
    }

    /// The wire the series streams and its base level reads: 1 s under a
    /// whole minute, else 1m ([`super::feed::base`]).
    fn base(&self) -> Timeframe {
        super::feed::base(self.ask.timeframe)
    }

    async fn load(&mut self) {
        let bars = match self.first().await {
            Ok(bars) => bars,
            Err(e) => return self.out.push_back(SeriesEvent::Refused(e)),
        };
        // A 5m or 30m tier's last bar may still be forming: its minutes are
        // the existing fill's, from its start.
        if self.ask.timeframe.is_intraday()
            && let (Some(upper), Some(last)) = (&self.upper, bars.last())
        {
            let mut minutes = Level::new(upper.provider, self.base(), last.time);
            minutes.tip = Some(last.time);
            self.minutes = minutes;
        }
        let opened = self.open();
        self.publish(bars).await;
        if let Err(e) = opened {
            // A provider down (a window still starting) may come up: retry as a lapse does.
            let class = self.ask.symbol.class();
            if class.is_some_and(|class| !self.hub.down(class).is_empty()) {
                self.wait();
            }
            self.unstreamed();
            self.out.push_back(SeriesEvent::Refused(e));
        }
    }

    /// The history just sent has no stream after it: its tail is read on a
    /// deadline ([`Self::tailed`]) from the start of its last minute, which may
    /// have been forming; an intraday tier's minutes start there already.
    fn unstreamed(&mut self) {
        if self.upper.is_none() || !self.ask.timeframe.is_intraday() {
            let (width, from) = (self.base().seconds(), self.minutes.from);
            self.minutes.tip = (self.minutes.tip).map(|tip| (tip - width).max(from));
        }
        self.poll = self.next_poll();
    }

    /// The providers the history past the minute level's tip is read off.
    fn tail_providers(&self) -> Vec<ProviderId> {
        let end = self.minutes.tip.unwrap_or(i64::MAX);
        self.minutes.providers((end - 1, end))
    }

    /// The first wall second after now a provider's history holds another
    /// whole [`POLL_S`] of the base bars; `None` off a metered provider.
    fn next_poll(&self) -> Option<i64> {
        let (class, now) = (self.ask.symbol.class()?, self.hub.wall());
        let providers = self.tail_providers();
        if providers.iter().copied().any(products::metered) {
            return None;
        }
        let (interval, grants) = (
            Interval::of_item(self.base(), &self.ask.symbol),
            self.hub.grants(),
        );
        let late = (providers.into_iter())
            .map(|provider| super::held_from(provider, class, interval, &grants, 0))
            .max()
            .unwrap_or(0)
            + POLL_AFTER_S;
        Some((now + POLL_S - (now - late).rem_euclid(POLL_S)).max(self.rest))
    }

    /// [`Self::poll`] has come: the history past the minute level's tip is
    /// read, its whole bars sent as closes and the one still forming as it
    /// stands; in a shut market until one answer ends past the close. A series
    /// showing the store's bars, its vendor having refused, asks it again while
    /// its market trades.
    async fn tailed(&mut self) {
        let (Some(class), now) = (self.ask.symbol.class(), self.hub.wall()) else {
            return;
        };
        let key = self.ask.symbol.key();
        match self.minutes.tip {
            Some(tip) => {
                let on = (key.as_str(), class, self.minute_session());
                let interval = Interval::of_item(self.base(), &self.ask.symbol);
                let grants = self.hub.grants();
                let whole = (self.tail_providers().into_iter())
                    .map(|p| super::held_through(p, on, interval, &grants, now))
                    .min()
                    .unwrap_or(now);
                let traded = |end: i64| {
                    let (symbol, class, session) = on;
                    super::chart_session(symbol, class, session, end - POLL_S).is_some()
                };
                if whole > tip && (traded(whole) || self.polled.is_none_or(traded)) {
                    self.caught_up(tip, whole, now).await;
                }
            }
            None if super::trade_live(&key, class, now) => self.reread().await,
            None => {}
        }
        self.poll = self.next_poll();
    }

    /// The base bars from `tip`, whole through `whole`, read and sent.
    async fn caught_up(&mut self, tip: i64, whole: i64, now: i64) {
        let policy = Policy {
            provider: self.minutes.pin().or(self.policy.provider),
            refresh: true,
            joins: Some((tip, now)),
            ..self.policy
        };
        let got = self.read(self.base(), tip, now, &policy).await;
        self.rested(&got);
        let read = match got {
            Ok(read) => read,
            Err(e) => {
                // Nothing traded since the tip: an answer.
                if matches!(e, ReadError::NotListed { .. }) {
                    self.polled = Some(whole);
                }
                return log::info!("series {}: tail unread: {e:?}", self.ask.symbol);
            }
        };
        self.polled = Some(whole);
        for bar in read.bars.into_iter().filter(|bar| bar.time >= tip) {
            if !self.kept(&bar) {
                continue;
            }
            let end = bar.time + self.base().seconds();
            if end > whole {
                self.out.push_back(SeriesEvent::Forming(bar));
                continue;
            }
            self.minutes.tip = Some(end);
            if self.upper.is_none() {
                self.shown.insert(bar.time);
            }
            self.out.push_back(SeriesEvent::Closed(bar));
        }
        let (symbol, session) = (self.ask.symbol.clone(), self.ask.session);
        self.minutes.dataset = self.minutes.dataset.take().or(read.dataset);
        (self.minutes)
            .refresh(&self.landing, &symbol, session, now)
            .await;
        let level = self.upper.as_mut().unwrap_or(&mut self.minutes);
        if self.ask.timeframe.is_intraday() && !level.segments.is_empty() {
            level.segments = joined(&level.segments, &read.segments);
            self.out.push_back(SeriesEvent::Segments(self.segments()));
        }
        self.recompute();
        self.refresh_day().await;
    }

    /// The history from the ask's `from` to now at its timeframe, set as its
    /// level: one refused at a seam asked again from it, and a refusal is the store's
    /// newest bars at any age. A tier its provider folds from minutes reads
    /// [`FOLDED_MINUTES`] of them at most.
    async fn first(&mut self) -> Result<Vec<OHLCV>, ReadError> {
        let (tf, now) = (self.ask.timeframe, self.hub.wall());
        let mut from = self.ask.from.max(self.floor());
        let ranked = self.ranked(now);
        let interval = Interval::of_item(tf, &self.ask.symbol);
        let session = self.read_session(tf, now);
        if let (Some(provider), Some(class)) = (ranked, self.ask.symbol.class())
            && interval != Interval::OneMinute
            && interval.is_intraday()
            && super::fetched(provider, class, session, interval) == Timeframe::OneMinute
        {
            let symbol = self.ask.symbol.key();
            let one = Timeframe::OneMinute;
            from = from.max(super::tail_start(
                &symbol,
                class,
                one,
                session,
                FOLDED_MINUTES,
                now,
            ));
        }
        // To `now`, not through its second: the bar opening in it is the stream's, forming.
        let mut got = self.paged(tf, from, now, ranked).await;
        self.rested(&got);
        self.floored(from, &got);
        while let Err(ReadError::Seam { at, .. }) = &got {
            if *at <= from {
                break;
            }
            from = *at;
            got = self.read(tf, from, now, &self.policy).await;
            self.floored(from, &got);
        }
        let (read, mut level) = match got {
            Ok(read) if !read.bars.is_empty() => {
                let mut level = Level::new(read.provider, tf, from);
                // A base tip is the last bar's end; a wider intraday last bar
                // may still be forming.
                level.tip = read.bars.last().filter(|_| tf.is_intraday()).map(|last| {
                    if tf == self.base() {
                        last.time + tf.seconds()
                    } else {
                        last.time
                    }
                });
                (read, level)
            }
            got => {
                let why = got.err().unwrap_or_else(|| ReadError::NotListed {
                    tried: Vec::new(),
                    symbol: self.ask.symbol.to_string(),
                    reason: format!("no bars for {} since {from}", self.ask.symbol),
                });
                let tail = self.tail().await.ok_or(why)?;
                let start = tail.bars.first().map_or(from, |bar| bar.time);
                let level = Level::new(tail.provider, tf, start);
                (tail, level)
            }
        };
        level.dataset = read.dataset;
        if !read.segments.is_empty() {
            (level.segments, level.basis) = (read.segments, read.basis);
        }
        level
            .refresh(
                &self.landing,
                &self.ask.symbol,
                self.ask.session,
                self.hub.wall(),
            )
            .await;
        self.basis = self.basis.or(level.basis);
        if base_tier(&self.ask.symbol, tf) {
            self.minutes = level;
        } else {
            self.upper = Some(level);
        }
        Ok(read.bars)
    }

    /// The history sent, above intraday with today's minutes. A daily one
    /// whose last ended session it holds no bar of seeds that session's
    /// minutes too, then sends its [`SeriesEvent::Day`]: its vendor day, else
    /// none (the minutes' bar as it stood at the session's end).
    async fn publish(&mut self, bars: Vec<OHLCV>) {
        let unheld = self.unheld_session(&bars);
        let minutes = if self.ask.timeframe.is_intraday() {
            Vec::new()
        } else {
            self.seed(unheld.map(|session| session.open)).await
        };
        let first = bars.first().map_or(i64::MAX, |bar| bar.time);
        self.shown.retain(|time| *time < first);
        let shown = bars.iter().map(|bar| bar.time).collect();
        let shown = self.starts(shown, (first, i64::MAX)).await;
        self.shown.extend(shown);
        self.suspected();
        self.sent = self.gaps();
        self.out.push_back(SeriesEvent::History {
            bars,
            minutes,
            gaps: self.sent.clone(),
            segments: self.segments(),
        });
        if let Some(session) = unheld {
            let day = match self.read_day().await {
                Some(Ok(Some(day))) => Some(day),
                _ => None,
            };
            self.held = None;
            let day = day.filter(|day| bar_start(day.bar.time, Timeframe::Daily) == session.date);
            self.out.push_back(SeriesEvent::Day(day));
        }
        if let Some(day) = self.day().await {
            self.out.push_back(SeriesEvent::Day(day.unwrap_or(None)));
        }
        self.recompute();
    }

    /// The last session a daily series' bar ended in by now, where `bars`
    /// hold no bar of it: a vendor's D history may serve none yet.
    fn unheld_session(&self, bars: &[OHLCV]) -> Option<super::Session> {
        let class = (self.ask.symbol.class()).filter(|_| self.ask.timeframe == Timeframe::Daily)?;
        let (symbol, now) = (self.ask.symbol.key(), self.hub.wall());
        let running =
            super::feed::closing_session(&symbol, class, jiff::Timestamp::from_second(now).ok()?)?;
        let day = super::tail_start(
            &symbol,
            class,
            Timeframe::Daily,
            EquitySession::Regular,
            1,
            running.date,
        );
        let ended =
            super::trade_session(&symbol, class, super::session_end(&symbol, class, day) - 1)?;
        (bars.last())
            .is_none_or(|bar| bar_start(bar.time, Timeframe::Daily) < ended.date)
            .then_some(ended)
    }

    /// Today's forming day where the series reads one (a daily equity's,
    /// inside its regular session: no post-market print enters it).
    async fn day(&mut self) -> Option<Result<Option<Day>, ()>> {
        let now = self.hub.wall();
        super::trade_session(&self.ask.symbol.key(), InstrumentClass::Equity, now)
            .filter(|session| session.open < now && now < session.close)?;
        self.read_day().await
    }

    /// A daily equity's forming day, under [`DAY_READ`]; `Err` a refusal,
    /// logged.
    async fn read_day(&mut self) -> Option<Result<Option<Day>, ()>> {
        let now = self.hub.wall();
        let symbol = &self.ask.symbol;
        if self.ask.timeframe != Timeframe::Daily || symbol.class() != Some(InstrumentClass::Equity)
        {
            return None;
        }
        self.day_at = Some(now);
        let read = self.hub.forming_day(symbol, &self.policy);
        let why = match tokio::time::timeout(DAY_READ, read).await {
            Ok(Ok(day)) => {
                if day.is_some() {
                    self.held.clone_from(&day);
                }
                return Some(Ok(day));
            }
            Ok(Err(e)) => format!("{e:?}"),
            Err(_) => "timed out".to_string(),
        };
        log::info!("series {symbol}: no forming day: {why}");
        Some(Err(()))
    }

    /// A daily series past the end of the session its bar runs in, on the
    /// caller's clock tick: one [`SeriesEvent::Day`], an equity's forming day
    /// read for the session just ended, else the last one served; `None`
    /// where neither is (a class with no forming day).
    pub async fn at_session_end(&mut self) {
        let (now, item) = (self.hub.wall(), &self.ask.symbol);
        let Some(class) = item
            .class()
            .filter(|_| self.ask.timeframe == Timeframe::Daily)
        else {
            return;
        };
        let ended = self.ends.is_some_and(|end| now >= end);
        if self.ends.is_none() || ended {
            self.ends = jiff::Timestamp::from_second(now)
                .ok()
                .and_then(|ts| super::feed::closing_session(&item.key(), class, ts))
                .map(|session| session.close);
        }
        if !ended {
            return;
        }
        let day = match self.read_day().await {
            Some(Ok(Some(day))) => Some(day),
            _ => self.held.take(),
        };
        self.held = None;
        self.out.push_back(SeriesEvent::Day(day));
    }

    /// An equity's `24h` series on the caller's clock tick: across 20:00 or
    /// 04:00 ET ([`super::overnight`]) its hold re-opens where the hub now
    /// ranks another provider first, so the night moves it onto a provider
    /// that streams it and the morning back to the live one.
    pub async fn at_overnight_edge(&mut self) {
        let Some(was) = self.night.filter(|_| self.feed.is_some()) else {
            return;
        };
        let night = super::overnight(self.hub.wall());
        if was == night {
            return;
        }
        self.night = Some(night);
        let held = self.feed.as_ref().map(Feed::provider);
        let judged = self.hold(true).ok().map(|feed| feed.provider());
        if judged.is_some() && judged != held {
            let word = |p: Option<ProviderId>| p.map_or("none", ProviderId::wire);
            log::info!(
                "series {}: {} to {} at the overnight edge",
                self.ask.symbol,
                word(held),
                word(judged)
            );
            self.reopen().await;
        }
    }

    /// The 1m bars from `from`, else from today's session open, on the
    /// stream's provider where it serves them, else unpinned, set as the
    /// minute level; none on a day with no session.
    async fn seed(&mut self, from: Option<i64>) -> Vec<OHLCV> {
        let now = self.hub.wall();
        let open = from
            .or_else(|| {
                (self.ask.symbol.class())
                    .and_then(|class| super::trade_session(&self.ask.symbol.key(), class, now))
                    .map(|session| session.open)
            })
            .filter(|open| *open < now);
        let provider = (self.stream)
            .or(self.upper.as_ref().and_then(|upper| upper.provider))
            .filter(|provider| self.serves_base(*provider, open, now));
        let Some(open) = open else {
            self.minutes = Level::new(provider, self.base(), i64::MAX);
            return Vec::new();
        };
        let mut level = Level::new(provider, self.base(), open);
        level.tip = Some(open);
        let policy = Policy {
            provider: provider.or(self.policy.provider),
            ..self.policy
        };
        // To `now`, not through its second, as [`Self::first`].
        let got = self.read(self.base(), open, now, &policy).await;
        self.rested(&got);
        let mut minutes = match got {
            Ok(read) => {
                if let Some(line) = self.seeding.note(None) {
                    log::info!("series {}: {line}", self.ask.symbol);
                }
                let width = self.base().seconds();
                level.tip = Some(read.bars.last().map_or(open, |last| last.time + width));
                level.provider = read.provider.or(provider);
                level.dataset = read.dataset;
                level
                    .refresh(
                        &self.landing,
                        &self.ask.symbol,
                        self.ask.session,
                        self.hub.wall(),
                    )
                    .await;
                read.bars
            }
            Err(e) => {
                if let Some(line) = self.seeding.note(Some(format!("{e:?}"))) {
                    log::info!("series {}: {line}", self.ask.symbol);
                }
                Vec::new()
            }
        };
        self.minutes = level;
        minutes.retain(|bar| self.kept(bar));
        minutes
    }

    /// Whether `provider` serves the history of the series' base tier from
    /// `from`, its plan's depth reaching it.
    fn serves_base(&self, provider: ProviderId, from: Option<i64>, now: i64) -> bool {
        let Some(class) = self.ask.symbol.class() else {
            return false;
        };
        let g = Get {
            timeframe: Some(self.base()),
            session: Some(self.read_session(self.base(), now)),
            from,
            ..Get::new(DataProduct::Bars, vec![self.ask.symbol.clone()], now)
        };
        let pinned = Policy {
            provider: Some(provider),
            ..self.policy
        };
        (self.hub.source(&g, products::Span::History, class, &pinned))
            .is_ok_and(|ranked| ranked.contains(&provider))
    }

    /// Whether this is an equity's `24h` series, whose provider may change at
    /// 20:00 and 04:00 ET ([`Self::at_overnight_edge`]).
    fn h24(&self) -> bool {
        self.ask.session == EquitySession::H24
            && self.ask.symbol.class() == Some(InstrumentClass::Equity)
    }

    /// The base upstream ([`super::feed::base`]), on the series' pin, else
    /// preferring the history's provider; else lagged. A `dry` one names its
    /// provider, opening nothing.
    fn hold(&self, dry: bool) -> Result<Feed, ReadError> {
        let ask = StreamAsk {
            timeframe: Some(self.base()),
            ..super::minutes(&self.ask.symbol, self.ask.session)
        };
        let history = self.upper.as_ref().unwrap_or(&self.minutes).provider;
        let policy = Policy {
            provider: self.policy.provider,
            prefer: history.or(self.policy.prefer),
            dry_run: dry,
            ..Policy::default()
        };
        let lagged = Policy {
            lagged: true,
            ..policy
        };
        // A `24h` pane admits a delayed plan at once: the hub ranks the live
        // first, and overnight a delayed one may be all that streams.
        let first = if self.h24() { &lagged } else { &policy };
        (self.hub.stream(&ask, first)).or_else(|_| self.hub.stream(&ask, &lagged))
    }

    /// The hold on the base upstream ([`Self::hold`]); a span opens now.
    fn open(&mut self) -> Result<(), ReadError> {
        let mut feed = self.hold(false)?;
        self.night = self.h24().then(|| super::overnight(self.hub.wall()));
        self.events = Some(feed.events());
        self.landed = feed.landed();
        self.stream = Some(feed.provider());
        self.feed = Some(feed);
        self.delivered = false;
        self.broke(self.hub.wall());
        Ok(())
    }

    /// A break seen at the wall second `at`: the span opens there less a
    /// delayed feed's delay, which its minutes run behind, so the first close
    /// after it fills from where the stream left off.
    fn broke(&mut self, at: i64) {
        let delay = self.feed.as_ref().and_then(Feed::delay_s).unwrap_or(0);
        self.spans.open_at(at - delay);
    }

    /// A lapsed hold re-opened at once if it delivered a bar since it
    /// opened; else, as a subscription refused after its open, at the next
    /// [`retry_wait`].
    async fn lapsed(&mut self) {
        if self.delivered {
            return self.reopen().await;
        }
        self.spans.close();
        (self.feed, self.events) = (None, None);
        self.wait();
    }

    /// The stream's provider refused it at its open: learned, as a live hold
    /// learns it ([`Hub::reroute`]), and the hold re-opened at once on the
    /// next provider routing allows.
    async fn refused(&mut self) {
        if let (Some(provider), Some(class)) = (self.stream, self.ask.symbol.class()) {
            let live = super::products::Span::Live;
            self.hub
                .learn_refusal(provider, class, DataProduct::Bars, live);
        }
        self.reopen().await;
    }

    /// The hold re-opened at once, and after a refusal at the next
    /// [`retry_wait`], [`Self::recv_or`] free meanwhile.
    async fn reopen(&mut self) {
        self.spans.close();
        (self.feed, self.events) = (None, None);
        self.retry = Some(tokio::time::Instant::now());
        self.retried().await;
    }

    /// The next re-open, [`retry_wait`] from now.
    fn wait(&mut self) {
        self.retry = Some(tokio::time::Instant::now() + retry_wait(self.refusals));
        self.refusals += 1;
    }

    /// The re-open due now. Above intraday the history is read again once it
    /// opens: the vendor moved its last bar on during the lapse.
    async fn retried(&mut self) {
        if self.retry.is_none() {
            return;
        }
        if let Err(e) = self.open() {
            log::info!("series {}: re-open refused: {e:?}", self.ask.symbol);
            return self.wait();
        }
        self.retry = None;
        if self.ask.timeframe.is_intraday() {
            return self.recompute();
        }
        self.reread().await;
    }

    /// The history read again from the ask's `from`, what a reach or scroll-back
    /// read before it kept: the next one goes on from there.
    async fn reread(&mut self) {
        let now = self.hub.wall();
        let whole = |level: &Level| {
            let one = level.provider.map(|provider| Segment {
                provider,
                from_utc: level.from,
                to_utc: now,
            });
            if level.segments.is_empty() {
                one.into_iter().collect()
            } else {
                level.segments.clone()
            }
        };
        let level = self.upper.as_ref().unwrap_or(&self.minutes);
        let (start, provider, composed) = (level.from, level.provider, !level.segments.is_empty());
        let reached = whole(level);
        let bars = match self.first().await {
            Ok(bars) => bars,
            Err(e) => return self.out.push_back(SeriesEvent::Refused(e)),
        };
        let (symbol, session) = (self.ask.symbol.clone(), self.ask.session);
        let level = self.upper.as_mut().unwrap_or(&mut self.minutes);
        if start < level.from {
            if composed || !level.segments.is_empty() || provider != level.provider {
                level.segments = joined(&cut_at(&reached, level.from), &whole(level));
            }
            level.from = start;
            level.refresh(&self.landing, &symbol, session, now).await;
        }
        self.publish(bars).await;
        if self.stream.is_none() {
            self.unstreamed();
        }
    }

    /// A re-dial the upstream landed since last seen breaks the span there.
    fn redialed(&mut self) {
        let landed = self.feed.as_ref().and_then(Feed::landed);
        if landed == self.landed {
            return;
        }
        self.landed = landed;
        if let Some(at) = landed {
            self.broke(at);
            self.recompute();
        }
    }

    async fn closed(&mut self, bar: OHLCV) {
        self.redialed();
        let kept = self.kept(&bar);
        if kept && self.upper.is_none() {
            self.shown.insert(bar.time);
        }
        if self.spans.closed(bar.time) {
            // The history-to-stream stretch is filled before it is reported.
            if self.minutes.tip.is_none() {
                self.recompute();
            }
            // A break: every gap is asked again.
            self.tried.clear();
            self.fill().await;
            self.recompute();
        } else {
            self.recompute();
            if self.ripe() {
                self.fill().await;
                self.recompute();
            }
        }
        if kept {
            self.out.push_back(SeriesEvent::Closed(bar));
        }
        if self.ask.timeframe.is_intraday() {
            self.out.push_back(SeriesEvent::Segments(self.segments()));
        }
        self.refresh_day().await;
    }

    /// The forming day read again, [`DAY_EVERY_S`] after the last.
    async fn refresh_day(&mut self) {
        let now = self.hub.wall();
        if self.day_at.is_none_or(|at| now - at >= DAY_EVERY_S)
            && let Some(Ok(day)) = self.day().await
        {
            self.out.push_back(SeriesEvent::Day(day));
        }
    }

    /// Whether `gap` at `tf` is asked: not since the last span's first close,
    /// or its next ask has come ([`Self::next_ask`]).
    fn asks(&self, gap: (i64, i64), tf: Timeframe) -> bool {
        self.tried(gap).is_none()
            || (self.next_ask(gap, tf)).is_some_and(|at| at <= self.hub.wall())
    }

    /// The narrowest ask `gap` lies inside: a gap a fill shrank keeps its ask.
    fn tried(&self, gap: (i64, i64)) -> Option<&Tried> {
        (self.tried.iter())
            .filter(|((from, to), _)| *from <= gap.0 && gap.1 <= *to)
            .min_by_key(|((from, to), _)| to - from)
            .map(|(_, tried)| tried)
    }

    /// Records `gap` at `tf` asked now: once complete, the next ask a
    /// backoff after it. Whether it is complete.
    fn ask(&mut self, gap: (i64, i64), tf: Timeframe) -> bool {
        let complete = self.complete(gap, tf);
        let asks = self.tried(gap).map_or(0, |tried| tried.asks) + u32::from(complete);
        let wait = BACKOFF_S << asks.saturating_sub(1).min(4);
        let at = self.hub.wall() + wait.min(BACKOFF_CAP_S);
        self.tried.insert(gap, Tried { complete, asks, at });
        complete
    }

    /// No fill asks before the vendor's `rest_after` of `got`.
    fn rested(&mut self, got: &Result<Read, ReadError>) {
        let rest = match got {
            Ok(read) => read.rest_after,
            Err(e) => rest_after(e),
        };
        self.rest = self.rest.max(rest.unwrap_or(i64::MIN));
    }

    /// The size an upper level's bars fold from as the store reads them: a
    /// future's RTH ones [`super::read::rth_base`]'s, else their [`Interval`]'s.
    fn tier(&self) -> Timeframe {
        let (symbol, tf) = (&self.ask.symbol, self.ask.timeframe);
        if self.rth() {
            super::read::rth_base(tf, SessionCalendar::of_item(symbol))
        } else {
            Interval::of_item(tf, symbol).timeframe()
        }
    }

    /// Whether the series is a future's intraday RTH view.
    fn rth(&self) -> bool {
        self.ask.symbol.class() == Some(InstrumentClass::Future)
            && self.ask.session == EquitySession::Regular
            && self.ask.timeframe.is_intraday()
    }

    /// `shown`, the bar starts sent over `[from, to)`; where an upper level's
    /// fold from a finer [`Self::tier`], that tier's the store holds there.
    async fn starts(&self, shown: Vec<i64>, (from, to): (i64, i64)) -> Vec<i64> {
        let (tier, symbol) = (self.tier(), self.ask.symbol.clone());
        let Some(upper) = (self.upper.as_ref()).filter(|_| tier != self.ask.timeframe) else {
            return shown;
        };
        let mut segments = upper.segments.clone();
        if segments.is_empty() {
            segments.extend(upper.provider.map(|provider| Segment {
                provider,
                from_utc: from,
                to_utc: to,
            }));
        }
        let basis = upper.basis.unwrap_or(Adjustment::SplitSpinoff);
        let (session, now) = (self.ask.session, self.hub.wall());
        let read = self.landing.blocking(move |store| {
            let on = (tier, basis, session);
            compose::starts(&store, &symbol, &segments, on, (from, to), now)
        });
        read.await.unwrap_or_default()
    }

    /// The level `tf`'s gaps are of.
    fn level_of(&self, tf: Timeframe) -> &Level {
        if base_tier(&self.ask.symbol, tf) {
            &self.minutes
        } else {
            self.upper.as_ref().unwrap_or(&self.minutes)
        }
    }

    /// Whether `provider` holds the series at `tf` through `end` now
    /// ([`super::held_through`]), and the wall second it first does: its
    /// lateness past the tier's bar boundary at or after `end`
    /// ([`super::held_from`]). The series reads a provider's lateness here
    /// alone.
    fn holds(
        &self,
        provider: ProviderId,
        class: InstrumentClass,
        tf: Timeframe,
        end: i64,
    ) -> (bool, i64) {
        let symbol = self.ask.symbol.key();
        let on = (symbol.as_str(), class, self.ask.session);
        let interval = Interval::of_item(tf, &self.ask.symbol);
        let grants = &self.hub.grants();
        let through = super::held_through(provider, on, interval, grants, self.hub.wall());
        let boundary = super::tier_ceil(super::tape(on, interval), interval, end);
        (
            through >= end,
            super::held_from(provider, class, interval, grants, boundary),
        )
    }

    /// Whether every provider `gap` of `tf`'s level waits on
    /// ([`Level::providers`]) holds all before its end now; off no provider,
    /// the store's, it does.
    fn complete(&self, gap: (i64, i64), tf: Timeframe) -> bool {
        let Some(class) = self.ask.symbol.class() else {
            return true;
        };
        (self.level_of(tf).providers(gap).into_iter())
            .all(|provider| self.holds(provider, class, tf, gap.1).0)
    }

    /// Whether a provider `gap` of `tf`'s level waits on is metered: never
    /// asked on a deadline.
    fn metered(&self, gap: (i64, i64), tf: Timeframe) -> bool {
        (self.level_of(tf).providers(gap).into_iter()).any(products::metered)
    }

    /// The wall second `gap` at `tf` is asked next, `None` until a span's
    /// first close. Not asked since that close, or asked before its end was
    /// complete: once complete, a bar past its end, as a close would see it;
    /// intraday, else, the second its latest provider holds through it.
    /// Asked complete and still a gap: its backoff, while [`ASKS`] remain and
    /// no provider is metered. Never before a vendor's `rest_after`.
    fn next_ask(&self, gap: (i64, i64), tf: Timeframe) -> Option<i64> {
        let class = self.ask.symbol.class()?;
        let at = match self.tried(gap) {
            Some(tried) if tried.complete => {
                (tried.asks < ASKS && !self.metered(gap, tf)).then_some(tried.at)?
            }
            _ if self.complete(gap, tf) => gap.1 + self.base().seconds(),
            _ => {
                let providers = self.level_of(tf).providers(gap).into_iter();
                let at = providers.map(|provider| self.holds(provider, class, tf, gap.1).1);
                at.max()
                    .filter(|at| tf.is_intraday() && *at > self.hub.wall())?
            }
        };
        Some(at.max(self.rest))
    }

    /// Whether a gap's next ask has come: a fill asked on this close.
    fn ripe(&self) -> bool {
        let (upper, minutes) = self.levels();
        let now = self.hub.wall();
        let ripe = |gap: &(i64, i64), tf| self.next_ask(*gap, tf).is_some_and(|at| at <= now);
        minutes.iter().any(|gap| ripe(gap, self.base()))
            || upper.iter().any(|gap| ripe(gap, self.tier()))
    }

    /// The wall second of the first gap's next ask ([`Self::next_ask`]) off
    /// no metered provider.
    fn due(&self) -> Option<i64> {
        let (upper, minutes) = self.levels();
        let at = |gap: &(i64, i64), tf| {
            (!self.metered(*gap, tf))
                .then(|| self.next_ask(*gap, tf))
                .flatten()
        };
        let tier = self.tier();
        let upper = upper.iter().filter_map(|gap| at(gap, tier));
        (minutes.iter().filter_map(|gap| at(gap, self.base())))
            .chain(upper)
            .min()
    }

    /// [`Self::due`] has come: what is ripe is filled.
    async fn ripened(&mut self) {
        if self.ripe() {
            self.fill().await;
        }
        self.recompute();
    }

    /// Each gap [`Self::asks`], once, read checking the joins at both its
    /// edges and between them: a minute one's bars sent as closes, an upper
    /// one's as the history sent again. A refused one, a seam's too, sends no
    /// bar, moves no floor, and stays a gap until a read of it answers. None
    /// is asked before a vendor's `rest_after`. A suspect run is read with
    /// `refresh`, the store holding it, and verified by an answer once
    /// complete. The minute level's tip, once
    /// a stream close follows it and every gap past it is filled, is vouched
    /// as the store holds it.
    pub(super) async fn fill(&mut self) {
        if self.hub.wall() < self.rest {
            return;
        }
        let (upper, minutes) = self.levels();
        let tip = self.minutes.tip;
        // The stretch past the tip is confirmed by a stream close and an answer for each gap in it.
        let mut confirmed = self.spans.all().iter().any(|(start, end)| start < end);
        for gap in minutes {
            let suspect = self.suspect_in(gap, self.base());
            if !self.asks(gap, self.base()) || suspect.as_ref().is_some_and(Vec::is_empty) {
                confirmed &= tip.is_none_or(|tip| gap.1 <= tip);
                continue;
            }
            let complete = self.ask(gap, self.base());
            let policy = Policy {
                provider: self.minutes.pin().or(self.policy.provider),
                refresh: tip.is_some() || suspect.is_some(),
                joins: Some(gap),
                ..self.policy
            };
            let got = self.read(self.base(), gap.0, gap.1, &policy).await;
            self.rested(&got);
            match got {
                Ok(read) => {
                    forget(&mut self.refused.1, gap);
                    self.minutes.dataset = self.minutes.dataset.take().or(read.dataset);
                    for bar in read.bars {
                        if (gap.0..gap.1).contains(&bar.time) && self.kept(&bar) {
                            if self.upper.is_none() {
                                self.shown.insert(bar.time);
                            }
                            self.out.push_back(SeriesEvent::Closed(bar));
                        }
                    }
                    self.verify(suspect.filter(|_| complete));
                }
                Err(e) => {
                    confirmed = false;
                    self.refused.1 = store::union(&self.refused.1, gap);
                    log::info!("series {}: {gap:?} unfilled: {e:?}", self.ask.symbol);
                }
            }
        }
        if confirmed {
            self.minutes.tip = None;
        }
        (self.minutes)
            .refresh(
                &self.landing,
                &self.ask.symbol,
                self.ask.session,
                self.hub.wall(),
            )
            .await;
        let provider = (self.upper.as_ref().and_then(Level::pin)).or(self.policy.provider);
        let (tier, mut landed) = (self.tier(), false);
        for gap in upper {
            let suspect = self.suspect_in(gap, tier);
            if !self.asks(gap, tier) || suspect.as_ref().is_some_and(Vec::is_empty) {
                continue;
            }
            let complete = self.ask(gap, tier);
            let policy = Policy {
                provider,
                refresh: suspect.is_some(),
                joins: Some(gap),
                ..self.policy
            };
            let got = self.read(tier, gap.0, gap.1, &policy).await;
            self.rested(&got);
            match got {
                Ok(read) => {
                    forget(&mut self.refused.0, gap);
                    landed |= suspect.is_none()
                        || read
                            .bars
                            .iter()
                            .any(|bar| (gap.0..gap.1).contains(&bar.time));
                    self.verify(suspect.filter(|_| complete));
                }
                Err(e) => {
                    self.refused.0 = store::union(&self.refused.0, gap);
                    log::info!("series {}: {gap:?} unfilled: {e:?}", self.ask.symbol);
                }
            }
        }
        if landed {
            self.reread().await;
        }
    }

    /// The upper level's gaps and the minute level's, each over its own
    /// `[from, newest vouched)` and with its refused ones; the top level's
    /// with its suspect runs.
    #[allow(clippy::type_complexity)] // every caller destructures it: an alias would name nothing
    fn levels(&self) -> (Vec<(i64, i64)>, Vec<(i64, i64)>) {
        let spans = self.spans.all();
        let upper = self.upper.as_ref().map_or_else(Vec::new, |upper| {
            coverage::gaps(&upper.vouched(), &[], upper.from, i64::MAX)
        });
        let from = (spans.iter().map(|span| span.0)).fold(self.minutes.from, i64::min);
        let minutes = coverage::gaps(&self.minutes.vouched(), &spans, from, i64::MAX);
        let with =
            |gaps: Vec<_>, refused: &[_]| (refused.iter()).fold(gaps, |g, r| store::union(&g, *r));
        let (upper, minutes) = (with(upper, &self.refused.0), with(minutes, &self.refused.1));
        if self.upper.is_some() {
            (with(upper, &self.suspects), minutes)
        } else {
            (upper, with(minutes, &self.suspects))
        }
    }

    /// The runs of the top level's bars its calendar expects inside what it
    /// and, on a base tier, the stream vouch, which no bar shown fills
    /// ([`coverage::suspect`]), less those verified.
    fn suspected(&mut self) {
        let Some(class) = self.ask.symbol.class() else {
            return;
        };
        let level = self.upper.as_ref().unwrap_or(&self.minutes);
        let mut vouched = level.vouched();
        let mut tf = self.tier();
        if self.upper.is_none() {
            vouched.extend(self.spans.all());
            tf = level.timeframe;
        }
        let shown: Vec<i64> = self.shown.iter().copied().collect();
        let symbol = self.ask.symbol.key();
        let on = (symbol.as_str(), class, self.ask.session);
        let runs = coverage::suspect(&shown, &vouched, on, tf);
        self.suspects = less(&runs, &self.verified);
    }

    /// The suspect runs inside `gap` at `tf`, `None` where it holds none;
    /// empty where its provider is metered: reported, never asked.
    fn suspect_in(&self, gap: (i64, i64), tf: Timeframe) -> Option<Vec<(i64, i64)>> {
        let runs: Vec<(i64, i64)> = (self.suspects.iter())
            .filter(|run| run.0 < gap.1 && gap.0 < run.1)
            .copied()
            .collect();
        if runs.is_empty() {
            return None;
        }
        Some(if self.metered(gap, tf) {
            Vec::new()
        } else {
            runs
        })
    }

    /// `runs`, answered once complete, verified: no longer gaps.
    fn verify(&mut self, runs: Option<Vec<(i64, i64)>>) {
        for run in runs.into_iter().flatten() {
            self.verified = store::union(&self.verified, run);
        }
    }

    /// Every level's gaps, and what a seam cut off the history.
    fn gaps(&self) -> Vec<(i64, i64)> {
        let (mut gaps, minutes) = self.levels();
        gaps.extend(minutes);
        gaps.extend((self.seam.as_ref()).map(|seam| (seam.asked, seam.at)));
        gaps.retain(|(from, to)| from < to);
        gaps.sort_unstable();
        gaps
    }

    /// The suspect runs found again, the gaps sent where they changed, and
    /// the next deadline set.
    fn recompute(&mut self) {
        self.suspected();
        let gaps = self.gaps();
        if gaps != self.sent {
            self.sent = gaps.clone();
            self.out.push_back(SeriesEvent::Gaps(gaps));
        }
        self.due = self.due();
    }

    /// [`Self::read`] of `[from, to)` under the series' policy, in
    /// [`Self::chunk_starts`]' chunks all in flight at once where it holds
    /// fewer, joined where each is one provider's whole answer; one read where
    /// one chunk holds it all, or any chunk is refused or composed.
    async fn paged(
        &self,
        tf: Timeframe,
        from: i64,
        to: i64,
        provider: Option<ProviderId>,
    ) -> Result<Read, ReadError> {
        let starts = self.chunk_starts(from, to, provider);
        if starts.len() > 1 {
            let reads = (starts.iter().enumerate()).map(|(k, &start)| {
                let before = k.checked_sub(1).map_or(to, |n| starts[n]);
                self.read(tf, start, before, &self.policy)
            });
            let reads: Vec<_> = futures_util::future::join_all(reads).await;
            if let Some(read) = pages_joined(reads) {
                return Ok(read);
            }
        }
        self.read(tf, from, to, &self.policy).await
    }

    /// `[from, to)` at `tf` through the hub's one get, on the series' basis.
    async fn read(
        &self,
        tf: Timeframe,
        from: i64,
        to: i64,
        policy: &Policy,
    ) -> Result<Read, ReadError> {
        let now = self.hub.wall();
        let g = Get {
            timeframe: Some(tf),
            adjustment: self.basis,
            session: Some(self.read_session(tf, now)),
            from: Some(from),
            ..Get::new(DataProduct::Bars, vec![self.ask.symbol.clone()], to)
        };
        match (self.hub.get_in(self.landing.clone(), &g, policy, now)).await {
            Ok(Ok(answer)) => Ok(Read::of(super::sole_part(Ok(answer))?)),
            Ok(Err(miss)) => Err(refusal(&miss, DataProduct::Bars, &self.ask.symbol)),
            Err(e) => Err(e),
        }
    }

    /// The store's newest bars of the series' session at any age, a pinned
    /// series' its pin's alone.
    async fn tail(&self) -> Option<Read> {
        let (item, tf, session) = (
            self.ask.symbol.clone(),
            self.ask.timeframe,
            self.ask.session,
        );
        let now = self.hub.wall();
        let adjustment = self.basis.or_else(|| {
            (item.class() == Some(InstrumentClass::Equity)).then(|| {
                let ask = Get::new(DataProduct::Bars, vec![item.clone()], now);
                let ranked = (self.hub)
                    .source(
                        &ask,
                        products::Span::History,
                        InstrumentClass::Equity,
                        &self.policy,
                    )
                    .unwrap_or_default();
                source::unasked_basis(&ranked)
            })
        });
        let g = Get {
            timeframe: Some(tf),
            adjustment,
            session: Some(session),
            limit: Some(tail_len(tf)),
            ..Get::new(DataProduct::Bars, vec![item], now)
        };
        let grants = self.hub.grants();
        let now = taji_types::clock::now().as_second();
        let policy = self.policy;
        let part = self.hub.store.blocking(move |store| {
            super::sole_part(super::read::held_bars_at(
                &store, &g, &policy, true, &grants, now,
            ))
            .ok()
        });
        part.await.ok().flatten().map(Read::of)
    }

    /// `[from, to)` off the stored series that reaches furthest, read in the
    /// series' session, a pinned series' its pin's alone; `None` where it holds
    /// nothing in that session. A
    /// future's RTH view folds its Globex tape's [`super::read::rth_base`] tier.
    pub(super) async fn stored(&self, from: i64, to: i64) -> Option<Vec<OHLCV>> {
        let (symbol, tf, session) = (self.ask.symbol.key(), self.ask.timeframe, self.ask.session);
        let basis = self.basis.unwrap_or(Adjustment::SplitSpinoff);
        let rth = self.rth();
        let base = if rth { self.tier() } else { tf };
        let interval = Interval::of_item(base, &self.ask.symbol);
        let provider = self.policy.provider;
        let read = self.hub.store.blocking(move |store| {
            let held = (store.find(&symbol, interval, basis, provider, session))
                .filter(|p| !p.held().is_empty())?;
            let rows = store.read(&held, base, from, to).ok()?;
            Some(if rth {
                let future = InstrumentClass::Future;
                super::aggregate_session(&rows, tf, &symbol, future, session)
            } else {
                rows
            })
        });
        read.await.ok().flatten()
    }
}

/// Sleeps until `at`; forever where there is none.
async fn sleep_to(at: Option<tokio::time::Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// The upper level's and the minute level's refused gaps.
type Refusals = (Vec<(i64, i64)>, Vec<(i64, i64)>);

/// A chunk's bars, the provider that answered and its segments.
type Bars = (Vec<OHLCV>, Option<ProviderId>, Vec<Segment>);

/// A chunk [`Series::extend`] read, not yet applied.
struct Chunk {
    /// Where the series starts once it is applied.
    from: i64,
    before: i64,
    got: Result<Bars, ReadError>,
    /// Each read refused at a seam, and the start it asked.
    seams: Vec<(i64, ReadError)>,
    /// The walk ends at it: refused, or the series starting at a seam.
    ends: bool,
}

/// [`Series::paged`]'s chunks, newest first, as one read: `None` unless
/// each is one provider's, the same one's, answer.
fn pages_joined(reads: Vec<Result<Read, ReadError>>) -> Option<Read> {
    let mut reads = reads.into_iter().collect::<Result<Vec<_>, _>>().ok()?;
    let provider = reads.first()?.provider;
    if reads
        .iter()
        .any(|r| !r.segments.is_empty() || r.provider != provider)
    {
        return None;
    }
    let mut bars: Vec<OHLCV> = reads
        .iter()
        .rev()
        .flat_map(|r| r.bars.iter().copied())
        .collect();
    bars.dedup_by_key(|bar| bar.time);
    let mut read = reads.swap_remove(0);
    read.bars = bars;
    Some(read)
}

/// Whether `symbol` at `tf` reads a base tier, 1 s or 1m ([`Interval::of`]).
fn base_tier(symbol: &Subject, tf: Timeframe) -> bool {
    matches!(
        Interval::of_item(tf, symbol),
        Interval::OneSecond | Interval::OneMinute
    )
}

/// A refused seam ([`ReadError::Seam`]) and the earliest start asked of it.
struct Seam {
    asked: i64,
    at: i64,
    providers: Vec<ProviderId>,
    reason: String,
}

impl Seam {
    fn error(&self) -> ReadError {
        ReadError::Seam {
            providers: self.providers.clone(),
            at: self.at,
            reason: self.reason.clone(),
        }
    }
}

/// One answer's bars, provider, store series, basis and segments, and when
/// a vendor that rate limited part of it may be asked again.
struct Read {
    bars: Vec<OHLCV>,
    provider: Option<ProviderId>,
    dataset: Option<String>,
    basis: Option<Adjustment>,
    segments: Vec<Segment>,
    rest_after: Option<i64>,
}

impl Read {
    fn of(part: Part) -> Self {
        let batch = part.rows.batch();
        let word = |key| batch.and_then(|batch| meta::of(batch, key));
        Self {
            bars: batch.map(taji_brokerage::read::ohlcv).unwrap_or_default(),
            dataset: word(meta::DATASET_ID).map(str::to_string),
            basis: word(meta::ADJUSTMENT).and_then(taji_brokerage::adjustment_of_word),
            provider: part.provider,
            segments: part.segments,
            rest_after: part.error.as_ref().and_then(rest_after),
        }
    }
}

/// A rate limit's `rest_after`.
fn rest_after(e: &ReadError) -> Option<i64> {
    match e {
        ReadError::RateLimited { rest_after, .. } => *rest_after,
        _ => None,
    }
}

/// A gap's asks since the last span's first close.
#[derive(Debug, Clone, Copy)]
struct Tried {
    /// Whether its end was complete at the last ask ([`Series::complete`]).
    complete: bool,
    /// The asks made of it while complete.
    asks: u32,
    /// Asked complete, no ask before this wall second: the backoff after it.
    at: i64,
}

/// What one store series, or a composed read's members' together, vouches
/// for a series, from `from`.
#[derive(Debug)]
struct Level {
    provider: Option<ProviderId>,
    timeframe: Timeframe,
    dataset: Option<String>,
    from: i64,
    /// Nothing at or past it is vouched yet: a first load's unconfirmed end.
    tip: Option<i64>,
    held: Vec<(i64, i64)>,
    basis: Option<Adjustment>,
    /// A composed read's providers by stretch; empty where one series answers.
    segments: Vec<Segment>,
}

impl Level {
    fn new(provider: Option<ProviderId>, timeframe: Timeframe, from: i64) -> Self {
        Self {
            provider,
            timeframe,
            dataset: None,
            from,
            tip: None,
            held: Vec::new(),
            basis: None,
            segments: Vec::new(),
        }
    }

    /// The provider a later read is pinned to: none where composed, so it
    /// crosses the seams.
    fn pin(&self) -> Option<ProviderId> {
        self.provider.filter(|_| self.segments.is_empty())
    }

    /// The providers whose lateness `gap` waits on: a composed level's
    /// members answering inside it, else its own.
    fn providers(&self, gap: (i64, i64)) -> Vec<ProviderId> {
        let inside: Vec<ProviderId> = (self.segments.iter())
            .filter(|s| s.from_utc < gap.1 && gap.0 < s.to_utc)
            .map(|s| s.provider)
            .collect();
        if inside.is_empty() {
            self.provider.into_iter().collect()
        } else {
            inside
        }
    }

    fn vouched(&self) -> Vec<(i64, i64)> {
        (self.held.iter())
            .map(|&(start, end)| (start, self.tip.map_or(end, |tip| end.min(tip))))
            .filter(|(start, end)| start < end)
            .collect()
    }

    /// `held` and the basis as `store` holds its series at `now`, in `session`;
    /// composed, only `held`: every member's of `symbol` together on the
    /// level's basis ([`compose::held`]).
    async fn refresh(&mut self, store: &Store, symbol: &Subject, session: EquitySession, now: i64) {
        if !self.segments.is_empty() {
            let (interval, class, symbol) = (
                Interval::of_item(self.timeframe, symbol),
                symbol.class().unwrap_or(InstrumentClass::Equity),
                symbol.clone(),
            );
            // Only an equity's composed read states its basis; any other
            // class's series are each on its provider's own.
            let basis = self.basis.unwrap_or(Adjustment::SplitSpinoff);
            let from = (self.segments.iter().map(|s| s.from_utc)).fold(self.from, i64::min);
            let held = store.blocking(move |store| {
                compose::held(
                    &store,
                    &symbol,
                    class,
                    interval,
                    (basis, from),
                    session,
                    now,
                )
            });
            if let Ok(held) = held.await {
                self.held = held;
            }
            return;
        }
        let Some(id) = self.dataset.clone() else {
            return;
        };
        let found = store.blocking(move |store| store.find_id(&id));
        if let Some(p) = found.await.ok().flatten().map(|p| p.view(session)) {
            self.held = p.held().to_vec();
            self.basis = p.request().map(|request| request.adjustment);
        }
    }
}

/// The stream's spans: closed ones, and the open one.
#[derive(Debug)]
struct Spans {
    /// The base bar's width in seconds, the grid a span is kept at.
    width: i64,
    done: Vec<(i64, i64)>,
    open: Option<(i64, i64)>,
    /// Minutes forwarded forming past the open span's end, not closed yet.
    formed: BTreeSet<i64>,
}

impl Spans {
    fn new(width: i64) -> Self {
        Self {
            width,
            done: Vec::new(),
            open: None,
            formed: BTreeSet::new(),
        }
    }

    /// A break at `at`: the open span ends, the next opens at the base after.
    fn open_at(&mut self, at: i64) {
        self.close();
        let width = self.width;
        let start = at + (width - at.rem_euclid(width)) % width;
        // A delayed feed's break can fall inside what the last span vouched.
        let start = self.done.last().map_or(start, |&(_, end)| start.max(end));
        self.open = Some((start, start));
    }

    fn close(&mut self) {
        if let Some(span) = self.open.take().filter(|(start, end)| start < end) {
            self.done.push(span);
        }
        self.formed.clear();
    }

    fn forming(&mut self, time: i64) {
        if self.open.is_some_and(|(_, end)| time >= end) {
            self.formed.insert(time);
        }
    }

    /// The minute at `time` closed: whether it is its span's first close.
    fn closed(&mut self, time: i64) -> bool {
        let Some((start, end)) = self.open.filter(|(start, _)| time >= *start) else {
            return false;
        };
        self.formed.remove(&time);
        if let Some(&unclosed) = self.formed.range(..time).next() {
            self.formed = self.formed.split_off(&time);
            if start < unclosed {
                self.done.push((start, unclosed));
            }
            self.open = Some((time, time + self.width));
            return true;
        }
        self.open = Some((start, end.max(time + self.width)));
        start == end
    }

    fn all(&self) -> Vec<(i64, i64)> {
        self.done.iter().copied().chain(self.open).collect()
    }
}

/// `segments` cut at `end`.
fn cut_at(segments: &[Segment], end: i64) -> Vec<Segment> {
    (segments.iter())
        .filter(|s| s.from_utc < end)
        .map(|&s| Segment {
            to_utc: s.to_utc.min(end),
            ..s
        })
        .collect()
}

/// `earlier`'s segments then `later`'s, adjacent ones of one provider merged
/// into one, even across a gap between them.
fn joined(earlier: &[Segment], later: &[Segment]) -> Vec<Segment> {
    let mut out = earlier.to_vec();
    for &next in later {
        match out.last_mut() {
            Some(last) if last.provider == next.provider => {
                last.to_utc = last.to_utc.max(next.to_utc);
            }
            _ => out.push(next),
        }
    }
    out
}

/// The wait after `refusals` re-opens refused or lapsed with nothing
/// delivered: 250 ms doubling to [`RETRY_CAP`].
fn retry_wait(refusals: u32) -> Duration {
    Duration::from_millis(250)
        .saturating_mul(1 << refusals.min(5))
        .min(RETRY_CAP)
}

/// Drops each refused span `gap` answered: [`Series::levels`] merged any
/// overlapping it into it.
fn forget(refused: &mut Vec<(i64, i64)>, gap: (i64, i64)) {
    refused.retain(|span| span.1 <= gap.0 || gap.1 <= span.0);
}

/// `runs` less every span of `verified`, sorted and disjoint.
fn less(runs: &[(i64, i64)], verified: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    for &(mut from, to) in runs {
        for &(start, end) in verified {
            if end <= from || to <= start {
                continue;
            }
            if start > from {
                out.push((from, start));
            }
            from = from.max(end);
        }
        if from < to {
            out.push((from, to));
        }
    }
    out
}

/// How many bars a refused first load draws off the store: 30 ETH sessions
/// of intraday, about a year of daily.
fn tail_len(tf: Timeframe) -> usize {
    const SESSIONS: i64 = 30;
    const ETH_SESSION_SECS: i64 = 16 * 3_600;
    if tf.is_intraday() {
        let per_session = (ETH_SESSION_SECS / tf.seconds().max(1)).max(1);
        usize::try_from(SESSIONS * per_session).unwrap_or(usize::MAX)
    } else {
        250
    }
}

/// A get's [`Miss`] of `product` as its refusal: `fetch_first` over its
/// gaps' hull, else nothing serves it.
pub(super) fn refusal(miss: &Miss, product: DataProduct, item: &Subject) -> ReadError {
    let Some(first) = miss.gaps.first() else {
        return source::not_served(product, item.class(), Vec::new());
    };
    ReadError::FetchFirst {
        provider: first.provider,
        from: miss
            .gaps
            .iter()
            .map(|gap| gap.from)
            .min()
            .unwrap_or(first.from),
        to: miss.gaps.iter().map(|gap| gap.to).max().unwrap_or(first.to),
        gaps: miss.gaps.clone(),
        quote_usd: miss.quote_usd,
        reason: miss.reason.clone().unwrap_or_else(|| {
            format!(
                "the store does not hold {} span(s) of this read: fetch them first",
                miss.gaps.len()
            )
        }),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_seed_failing_the_same_way_ten_times_logs_once() {
        let mut log = SeedLog::default();
        let said: Vec<String> = (0..10)
            .filter_map(|_| log.note(Some("no provider".into())))
            .collect();
        assert_eq!(
            said,
            ["no provider"].map(|w| format!("no seed minutes: {w}"))
        );
        let other = log.note(Some("timed out".into()));
        assert_eq!(other.as_deref(), Some("no seed minutes: timed out"));
        assert_eq!(log.note(None).as_deref(), Some("seed minutes read again"));
        assert_eq!(log.note(None), None);
    }

    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
    use std::time::Duration;

    use rust_decimal::Decimal;
    use taji_brokerage::data_request::Access;
    use taji_brokerage::traits::{HistoricalData, LiveStream};
    use taji_brokerage::{BarEvent, BrokerageError, ProviderId, StreamStatus};
    use taji_ibkr::ibapi::contracts::{Contract, ContractDetails};
    use taji_ibkr::ibapi::market_data::realtime::Bar as RealtimeBar;
    use taji_ibkr::ibapi::subscriptions::SubscriptionItem;
    use taji_types::BarSnapshot;

    use super::super::tests::{FakeStream, store};
    use super::*;
    use crate::hub::UpstreamStatus;

    /// 10:31 ET Tuesday 2026-09-15: the hour before it is the regular session's.
    const T0: i64 = 1_789_482_660;

    fn bar(time: i64) -> OHLCV {
        let px = Decimal::from(100);
        OHLCV {
            time,
            open: px,
            high: px,
            low: px,
            close: px,
            volume: Decimal::from(1_000),
            vwap: None,
            ..OHLCV::default()
        }
    }

    fn forming(time: i64) -> BarEvent {
        BarEvent::Live(BarSnapshot {
            symbol: "AAPL".into(),
            timeframe: Timeframe::OneMinute,
            bar: bar(time),
            is_closed: false,
        })
    }

    type Fut<'a, T> =
        std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, BrokerageError>> + Send + 'a>>;

    /// A vendor's minutes and daily bars, a minute at or past `out_before`
    /// not out yet; every read refused while `refuse` holds, and one over
    /// `refused_at`, and one starting at or past `slow_from` answered once
    /// `slow_after` reads have begun (a fast read answers as it begins), each
    /// `pause_s` on tokio's clock; the next read over `limited`'s instant
    /// rate limited from it. Keeps the start of each read in the order
    /// answered, with its span and bars, and the most reads in flight at once.
    struct Tape {
        bars: BTreeMap<i64, OHLCV>,
        days: BTreeMap<i64, OHLCV>,
        out_before: AtomicI64,
        refuse: AtomicBool,
        refused_at: AtomicI64,
        slow_from: AtomicI64,
        /// A hub and the seconds after a bar's close it is out, on that hub's
        /// clock; a tier's bars are then the minutes on its grid.
        late: std::sync::OnceLock<(std::sync::Weak<Hub>, i64)>,
        slow_after: AtomicUsize,
        pause_s: std::sync::atomic::AtomicU64,
        /// An instant, and the wait a read over it is told: the bars from it
        /// land, the rest are refused.
        limited: std::sync::Mutex<Option<(i64, u64)>>,
        begun: tokio::sync::Notify,
        answered: std::sync::Mutex<Vec<i64>>,
        spans: std::sync::Mutex<Vec<(i64, i64, usize)>>,
        flying: AtomicUsize,
        most: AtomicUsize,
    }

    impl Tape {
        fn of(times: impl IntoIterator<Item = i64>) -> Arc<Self> {
            Self::with_days(times, [])
        }

        fn with_days(
            times: impl IntoIterator<Item = i64>,
            days: impl IntoIterator<Item = i64>,
        ) -> Arc<Self> {
            Arc::new(Self {
                bars: times.into_iter().map(|t| (t, bar(t))).collect(),
                days: days.into_iter().map(|t| (t, bar(t))).collect(),
                out_before: AtomicI64::new(i64::MAX),
                refuse: AtomicBool::new(false),
                refused_at: AtomicI64::new(i64::MIN),
                slow_from: AtomicI64::new(i64::MAX),
                late: std::sync::OnceLock::new(),
                slow_after: AtomicUsize::new(0),
                pause_s: std::sync::atomic::AtomicU64::new(0),
                limited: std::sync::Mutex::new(None),
                begun: tokio::sync::Notify::new(),
                answered: std::sync::Mutex::new(Vec::new()),
                spans: std::sync::Mutex::new(Vec::new()),
                flying: AtomicUsize::new(0),
                most: AtomicUsize::new(0),
            })
        }
    }

    impl HistoricalData for Tape {
        fn get_bars(
            &self,
            _: &Subject,
            tf: Timeframe,
            start: i64,
            end: i64,
        ) -> Fut<'_, Vec<OHLCV>> {
            if self.refuse.load(Ordering::Relaxed)
                || (start..end).contains(&self.refused_at.load(Ordering::Relaxed))
            {
                return Box::pin(async { Err(BrokerageError::Provider("refused".into())) });
            }
            let width = tf.seconds();
            let late = (self.late.get())
                .and_then(|(hub, late)| Some(hub.upgrade()?.wall() - late - width + 1))
                .unwrap_or(i64::MAX);
            let out = self.out_before.load(Ordering::Relaxed).min(late);
            let held = if tf == Timeframe::Daily {
                &self.days
            } else {
                &self.bars
            };
            let bars: Vec<OHLCV> = (held.range(start..end))
                .map(|(_, bar)| *bar)
                .filter(|bar| bar.time < out)
                .filter(|bar| self.late.get().is_none() || bar.time.rem_euclid(width) == 0)
                .collect();
            let span = (start, end, bars.len());
            let slow = start >= self.slow_from.load(Ordering::Relaxed);
            let pause = Duration::from_secs(self.pause_s.load(Ordering::Relaxed));
            let limited =
                super::super::lock(&self.limited).take_if(|(at, _)| (start..end).contains(at));
            Box::pin(async move {
                tokio::time::sleep(pause).await;
                let flying = self.flying.fetch_add(1, Ordering::Relaxed) + 1;
                self.most.fetch_max(flying, Ordering::Relaxed);
                self.begun.notify_waiters();
                if slow {
                    let after = self.slow_after.load(Ordering::Relaxed);
                    loop {
                        let begun = self.begun.notified();
                        let answered = super::super::lock(&self.answered).len();
                        if self.flying.load(Ordering::Relaxed) + answered >= after {
                            break;
                        }
                        begun.await;
                    }
                }
                self.flying.fetch_sub(1, Ordering::Relaxed);
                super::super::lock(&self.answered).push(start);
                super::super::lock(&self.spans).push(span);
                match limited {
                    Some((from, retry_after_ms)) => Err(BrokerageError::RateLimitedPart {
                        retry_after_ms,
                        bars: bars.into_iter().filter(|bar| bar.time >= from).collect(),
                        from,
                    }),
                    None => Ok(bars),
                }
            })
        }

        fn get_bars_adjusted(
            &self,
            item: &Subject,
            timeframe: Timeframe,
            start: i64,
            end: i64,
            _: Adjustment,
        ) -> Fut<'_, Vec<OHLCV>> {
            self.get_bars(item, timeframe, start, end)
        }

        fn get_bars_session(
            &self,
            item: &Subject,
            timeframe: Timeframe,
            start: i64,
            end: i64,
            _: Adjustment,
            _: EquitySession,
        ) -> Fut<'_, Vec<OHLCV>> {
            self.get_bars(item, timeframe, start, end)
        }
    }

    /// A hub streaming `provider` off `stream` and reading its history off
    /// `tape`, and the temp store it writes.
    fn rig(
        provider: ProviderId,
        stream: Arc<dyn LiveStream>,
        tape: &Arc<Tape>,
    ) -> (Arc<Hub>, tempfile::TempDir) {
        let (tmp, store) = store();
        let hub = Hub::stored(
            vec![(provider, stream)],
            tokio::runtime::Handle::current(),
            store,
        );
        hub.seat(provider, tape.clone());
        (hub, tmp)
    }

    /// Holds the clock at `now`: read a year ahead, `elapsed` saturates at zero.
    fn at(hub: &Hub, now: i64) {
        let read = tokio::time::Instant::now() + Duration::from_secs(365 * DAY.unsigned_abs());
        *super::super::lock(&hub.clock) = Some((now, read));
    }

    /// A stream opened a second past a pinned minute's start spans from the
    /// next minute, so a stall on a loaded machine must not move the pin.
    #[tokio::test(start_paused = true)]
    async fn a_pinned_clock_holds_through_a_stall() {
        let hub = Hub::quiet(tokio::runtime::Handle::current());
        at(&hub, T0);
        tokio::time::advance(Duration::from_millis(1_100)).await;
        assert_eq!(hub.wall(), T0);
    }

    async fn next(series: &mut Series) -> SeriesEvent {
        tokio::time::timeout(crate::hub::fake::HANG, series.recv())
            .await
            .expect("an event")
    }

    /// Events up to the first `done` holds of.
    async fn until(series: &mut Series, done: impl Fn(&SeriesEvent) -> bool) -> Vec<SeriesEvent> {
        let mut seen = Vec::new();
        loop {
            let event = next(series).await;
            let stop = done(&event);
            seen.push(event);
            if stop {
                return seen;
            }
        }
    }

    fn closed_at(time: i64) -> impl Fn(&SeriesEvent) -> bool {
        move |event| matches!(event, SeriesEvent::Closed(bar) if bar.time == time)
    }

    fn gaps_of(events: &[SeriesEvent]) -> Vec<Vec<(i64, i64)>> {
        events
            .iter()
            .filter_map(|event| match event {
                SeriesEvent::Gaps(gaps) => Some(gaps.clone()),
                _ => None,
            })
            .collect()
    }

    fn closes(events: &[SeriesEvent]) -> Vec<i64> {
        events
            .iter()
            .filter_map(|event| match event {
                SeriesEvent::Closed(bar) => Some(bar.time),
                _ => None,
            })
            .collect()
    }

    /// A daily series says its bar stopped forming once, at its session's
    /// end: a future's 17:00 ET, a pair's 00:00 UTC, neither with a vendor day.
    #[tokio::test]
    async fn a_daily_series_stops_forming_at_its_session_end() {
        for (symbol, end) in [
            ("future:ESZ26", 1_789_506_000),   // 2026-09-15 17:00 EDT
            ("crypto:BTC/USD", 1_789_948_800), // 2026-09-21 00:00Z
        ] {
            let hub = Hub::quiet(tokio::runtime::Handle::current());
            at(&hub, end - 3_600);
            let ask = SeriesAsk {
                symbol: symbol.parse().expect("an item"),
                timeframe: Timeframe::Daily,
                adjustment: None,
                session: EquitySession::Regular,
                from: end - 30 * DAY,
            };
            let mut series = hub.series(&ask, &Policy::default());
            for now in [end - 3_600, end - 1] {
                at(&hub, now);
                series.at_session_end().await;
            }
            assert!(series.out.is_empty(), "{symbol}");
            at(&hub, end);
            series.at_session_end().await;
            assert_eq!(
                series.out.drain(..).collect::<Vec<_>>(),
                [SeriesEvent::Day(None)]
            );
            at(&hub, end + 60);
            series.at_session_end().await;
            assert!(series.out.is_empty(), "once: {symbol}");
        }
    }

    /// A `24h` series held across 20:00 ET moves off live TradeStation, which
    /// has no night, onto Alpaca Basic's delayed `overnight` tape, and back to
    /// TradeStation at 04:00 ET.
    #[tokio::test]
    async fn a_24h_series_moves_provider_at_the_overnight_edges() {
        // Tuesday 2026-11-03 19:59 and 20:00 ET; Wednesday 04:00 ET.
        let (day, night, morning) = (1_793_753_940, 1_793_754_000, 1_793_782_800);
        let (_tmp, store) = store();
        let hub = Hub::stored(
            vec![
                (taji_tradestation::provider(), FakeStream::new()),
                (taji_alpaca::provider(), FakeStream::new()),
            ],
            tokio::runtime::Handle::current(),
            store,
        );
        let tape = Tape::of((day - 3_600..day).step_by(60));
        hub.seat(taji_tradestation::provider(), tape.clone());
        hub.seat(taji_alpaca::provider(), tape);
        hub.seat_grants(taji_alpaca::provider(), taji_alpaca::source::plan(false));
        at(&hub, day);
        let ask = SeriesAsk {
            symbol: "equity:AAPL".parse().expect("an item"),
            timeframe: Timeframe::OneMinute,
            adjustment: None,
            session: EquitySession::H24,
            from: day - 3_600,
        };
        let mut series = hub.series(&ask, &Policy::default());
        let _history = next(&mut series).await;
        let on = |series: &Series| series.feed().map(Feed::provider);
        assert_eq!(on(&series), Some(taji_tradestation::provider()));
        for (now, want) in [
            (night, taji_alpaca::provider()),
            (night + 60, taji_alpaca::provider()),
            (morning, taji_tradestation::provider()),
        ] {
            at(&hub, now);
            series.at_overnight_edge().await;
            assert_eq!(on(&series), Some(want), "{now}");
        }
    }

    /// Alpaca and TradeStation linked, each streaming and reading an hour of AAPL
    /// minutes, and the hub's live ranking's first for an equity's bars.
    fn two_streamers() -> (Arc<Hub>, ProviderId, tempfile::TempDir) {
        let (tmp, store) = store();
        let both = [taji_alpaca::provider(), taji_tradestation::provider()];
        let streams = both.map(|p| {
            let stream: Arc<dyn LiveStream> = FakeStream::new();
            (p, stream)
        });
        let hub = Hub::stored(streams.into(), tokio::runtime::Handle::current(), store);
        let tape = Tape::of(hour());
        for p in both {
            hub.seat(p, tape.clone());
        }
        at(&hub, T0);
        let g = Get::new(DataProduct::Bars, vec!["equity:AAPL".parse().unwrap()], T0);
        let live = hub.source(
            &g,
            products::Span::Live,
            InstrumentClass::Equity,
            &Policy::default(),
        );
        (hub, live.expect("a streamer")[0], tmp)
    }

    fn aapl_minutes() -> SeriesAsk {
        SeriesAsk {
            symbol: "equity:AAPL".parse().expect("an item"),
            timeframe: Timeframe::OneMinute,
            adjustment: None,
            session: EquitySession::Regular,
            from: T0 - 3_600,
        }
    }

    /// An equity chart preferring its live ranking's first, as the window's
    /// door names it (`taji::data::first_named`), reads its history and
    /// streams off it.
    #[tokio::test]
    async fn a_chart_reads_and_streams_off_its_live_provider() {
        let (hub, live, _tmp) = two_streamers();
        let prefer = Policy {
            prefer: Some(live),
            ..Policy::default()
        };
        let mut series = hub.series(&aapl_minutes(), &prefer);
        let first = next(&mut series).await;
        assert!(matches!(first, SeriesEvent::History { .. }), "{first:?}");
        assert_eq!(series.provider(), Some(live));
        assert_eq!(series.feed().map(Feed::provider), Some(live));
    }

    /// A pin holds the history and the stream on it.
    #[tokio::test]
    async fn a_pinned_chart_reads_and_streams_off_its_pin() {
        let (hub, live, _tmp) = two_streamers();
        let pinned = [taji_alpaca::provider(), taji_tradestation::provider()]
            .into_iter()
            .find(|p| *p != live)
            .expect("a second provider");
        let pin = Policy {
            provider: Some(pinned),
            ..Policy::default()
        };
        let mut series = hub.series(&aapl_minutes(), &pin);
        let first = next(&mut series).await;
        assert!(matches!(first, SeriesEvent::History { .. }), "{first:?}");
        assert_eq!(series.provider(), Some(pinned));
        assert_eq!(series.feed().map(Feed::provider), Some(pinned));
    }

    /// A daily series opened after its session ended, Tuesday 2026-09-15
    /// (AAPL at 16:30 ET, ESZ26 at 18:00 ET, before 00:00Z): a D history
    /// holding Tuesday's bar is sent as it is; one ending Monday seeds
    /// Tuesday's minutes and sends its day, none here (the minutes' bar).
    #[tokio::test]
    async fn a_daily_series_opened_after_the_close_sends_the_ended_session() {
        let (monday, tuesday) = (1_789_344_000, 1_789_430_400);
        for (provider, symbol, minutes, now) in [
            // 09:30 and 15:59 EDT; 16:30 EDT.
            (
                taji_alpaca::provider(),
                "equity:AAPL",
                [1_789_479_000, 1_789_502_340],
                1_789_504_200,
            ),
            // Monday 18:00 and Tuesday 16:59 EDT; 18:00 EDT.
            (
                taji_tradestation::provider(),
                "future:ESZ26",
                [1_789_423_200, 1_789_505_940],
                1_789_509_600,
            ),
        ] {
            for held in [false, true] {
                let days = [monday].into_iter().chain(held.then_some(tuesday));
                let tape = Tape::with_days(minutes, days);
                let (hub, _tmp) = rig(provider, FakeStream::new(), &tape);
                at(&hub, now);
                let ask = SeriesAsk {
                    symbol: symbol.parse().expect("an item"),
                    timeframe: Timeframe::Daily,
                    adjustment: None,
                    session: EquitySession::Regular,
                    from: now - 30 * DAY,
                };
                let mut series = hub.series(&ask, &Policy::default());
                let SeriesEvent::History {
                    bars,
                    minutes: seed,
                    ..
                } = next(&mut series).await
                else {
                    panic!("{symbol}: no history first");
                };
                let last = bars.last().map(|bar| bar.time);
                let seeded: Vec<i64> = seed.iter().map(|bar| bar.time).collect();
                let rest: Vec<SeriesEvent> = series.out.drain(..).collect();
                if held {
                    assert_eq!(last, Some(tuesday), "{symbol}");
                    assert_eq!(rest, [], "{symbol}");
                } else {
                    assert_eq!(last, Some(monday), "{symbol}");
                    assert_eq!(seeded, minutes, "{symbol}");
                    assert_eq!(rest, [SeriesEvent::Day(None)], "{symbol}");
                }
            }
        }
    }

    /// AAPL's 1m series from an hour before `now`, its history in with no gap
    /// and landed.
    async fn opened(hub: &Arc<Hub>, now: i64) -> Series {
        at(hub, now);
        let ask = SeriesAsk {
            symbol: "equity:AAPL".parse().expect("an item"),
            timeframe: Timeframe::OneMinute,
            adjustment: None,
            session: EquitySession::Regular,
            from: now - 3_600,
        };
        let mut series = hub.series(&ask, &Policy::default());
        match next(&mut series).await {
            SeriesEvent::History { gaps, .. } => assert_eq!(gaps, [], "{gaps:?}"),
            other => panic!("{other:?}"),
        }
        hub.store.settled().expect("landed");
        series
    }

    /// Yields until the relay subscribed `vendor`, never sleeping.
    async fn subscribed(vendor: &FakeStream) {
        while vendor.asked().is_empty() {
            tokio::task::yield_now().await;
        }
    }

    /// `T0` closed, live, with no gap.
    async fn live_at_t0(hub: &Arc<Hub>, vendor: &FakeStream, series: &mut Series) {
        subscribed(vendor).await;
        at(hub, T0 + 61);
        vendor.publish(FakeStream::closed_bar(T0, 1.0));
        let first = until(series, closed_at(T0)).await;
        assert_eq!(gaps_of(&first), Vec::<Vec<_>>::new(), "{first:?}");
    }

    /// A series pinned to a provider not linked is refused for it, never
    /// read off the linked one.
    #[tokio::test]
    async fn a_pinned_series_never_falls_through() {
        let tape = Tape::of(hour());
        let (hub, _tmp) = rig(taji_alpaca::provider(), FakeStream::new(), &tape);
        at(&hub, T0);
        let ask = SeriesAsk {
            symbol: "equity:AAPL".parse().expect("an item"),
            timeframe: Timeframe::OneMinute,
            adjustment: None,
            session: EquitySession::Regular,
            from: T0 - 3_600,
        };
        let pin = Policy {
            provider: Some(taji_tradestation::provider()),
            ..Policy::default()
        };
        let mut series = hub.series(&ask, &pin);
        let got = next(&mut series).await;
        assert!(
            matches!(
                got,
                SeriesEvent::Refused(ReadError::NotLinked { provider, .. })
                    if provider == taji_tradestation::provider()
            ),
            "{got:?}"
        );
        assert!(super::super::lock(&tape.answered).is_empty());
        assert!(series.feed().is_none());
    }

    /// Bars another provider's read left in the store opened under a pin that
    /// cannot answer, its refusal unsaid; the pin's own still open.
    #[tokio::test]
    async fn a_pinned_series_never_opens_on_anothers_stored_bars() {
        let alpaca = taji_alpaca::provider();
        let tape = Tape::of(hour());
        let (hub, _tmp) = rig(alpaca, FakeStream::new(), &tape);
        opened(&hub, T0).await;
        tape.refuse.store(true, Ordering::Relaxed);
        let ask = SeriesAsk {
            symbol: "equity:AAPL".parse().expect("an item"),
            timeframe: Timeframe::OneMinute,
            adjustment: None,
            session: EquitySession::Regular,
            // Past the hour stored, so each read asks its provider.
            from: T0 - 7_200,
        };
        for (pin, opens) in [(taji_tradestation::provider(), false), (alpaca, true)] {
            let policy = Policy {
                provider: Some(pin),
                ..Policy::default()
            };
            let mut series = hub.series(&ask, &policy);
            let got = next(&mut series).await;
            assert_eq!(matches!(got, SeriesEvent::History { .. }), opens, "{got:?}");
            assert_eq!(matches!(got, SeriesEvent::Refused(_)), !opens, "{got:?}");
            let older = series.stored(T0 - 3_600, T0).await;
            assert_eq!(older.is_some(), opens, "{older:?}");
        }
    }

    fn hour() -> impl Iterator<Item = i64> {
        (T0 - 3_600..T0 + 600).step_by(60)
    }

    /// A 30m series off TradeStation, which serves the tier native, opened at
    /// 10:31: its history ends at the 10:00 bar, the forming 10:30 one never
    /// stored, and the first close fills minutes from that bar's start, not
    /// from the series' own.
    #[tokio::test(start_paused = true)]
    async fn a_coarse_series_fills_its_last_bar_from_minutes() {
        let open = T0 - 3_660;
        let vendor = FakeStream::new();
        let tape = Tape::of((open..T0 + 600).step_by(60));
        let (hub, _tmp) = rig(taji_tradestation::provider(), vendor.clone(), &tape);
        at(&hub, T0);
        let ask = SeriesAsk {
            symbol: "equity:AAPL".parse().expect("an item"),
            timeframe: Timeframe::ThirtyMinute,
            adjustment: None,
            session: EquitySession::Regular,
            from: open,
        };
        let mut series = hub.series(&ask, &Policy::default());
        let SeriesEvent::History { bars, .. } = next(&mut series).await else {
            panic!("no history first");
        };
        let last = open + 1_800;
        assert_eq!(times(&bars), [open, last]);
        subscribed(&vendor).await;
        at(&hub, T0 + 61);
        vendor.publish(FakeStream::closed_bar(T0, 1.0));
        let events = until(&mut series, closed_at(T0)).await;
        let minutes: Vec<i64> = (last..=T0).step_by(60).collect();
        assert_eq!(closes(&events), minutes, "{events:?}");
    }

    /// A series whose load fetches off the vendor sends its history while the
    /// writer is held, no gap over what it fetched: its coverage is read back
    /// through the series' own landing.
    #[test]
    fn a_series_load_that_fetches_answers_while_a_write_is_held() {
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let _inside = rt.enter();
        let tape = Tape::of(hour());
        let (hub, _tmp) = rig(taji_alpaca::provider(), FakeStream::new(), &tape);
        let release = crate::hub::fake::hold_writer(&hub.store);
        let (done, loaded) = std::sync::mpsc::channel();
        let handle = rt.handle().clone();
        at(&hub, T0);
        let ask = SeriesAsk {
            symbol: "equity:AAPL".parse().expect("an item"),
            timeframe: Timeframe::OneMinute,
            adjustment: None,
            session: EquitySession::Regular,
            from: T0 - 3_600,
        };
        let mut series = hub.series(&ask, &Policy::default());
        let loading = std::thread::spawn(move || {
            let _ = done.send(handle.block_on(next(&mut series)));
        });
        let first = loaded.recv_timeout(crate::hub::fake::HANG);
        release.send(()).expect("the writer waits");
        loading.join().expect("the load");
        match first.expect("the load waited on the writer") {
            SeriesEvent::History { gaps, .. } => assert_eq!(gaps, [], "{gaps:?}"),
            other => panic!("{other:?}"),
        }
        assert!(
            !super::super::lock(&tape.answered).is_empty(),
            "the load fetched"
        );
    }

    /// A re-dial loses the minutes it was down for: one gap from the old
    /// span's end to the base after it landed, filled at the next span's first
    /// close. The clock is paused and never moves: nothing waits on a timer.
    #[tokio::test(start_paused = true)]
    async fn a_redial_drop_is_one_gap_until_filled_and_no_timer_runs() {
        let started = tokio::time::Instant::now();
        let vendor = FakeStream::new();
        let tape = Tape::of(hour());
        let (hub, _tmp) = rig(taji_tradestation::provider(), vendor.clone(), &tape);
        let mut series = opened(&hub, T0).await;
        live_at_t0(&hub, &vendor, &mut series).await;

        vendor.announce(StreamStatus::Reconnecting);
        vendor.announce(StreamStatus::Connected);
        at(&hub, T0 + 200);
        vendor.publish(FakeStream::closed_bar(T0 + 180, 1.0));
        // Read before the clock moves, so the relay lands it at T0 + 200.
        let landed = until(&mut series, closed_at(T0 + 180)).await;
        at(&hub, T0 + 301);
        vendor.publish(FakeStream::closed_bar(T0 + 240, 1.0));
        let healed = [landed, until(&mut series, closed_at(T0 + 240)).await].concat();
        assert_eq!(
            gaps_of(&healed),
            [vec![(T0 + 60, T0 + 240)], vec![]],
            "{healed:?}"
        );
        assert_eq!(
            closes(&healed),
            [T0 + 180, T0 + 60, T0 + 120, T0 + 180, T0 + 240]
        );
        assert_eq!(tokio::time::Instant::now(), started, "a timer ran");
    }

    /// A hold that lags lost what it skipped: one gap from its span's end to
    /// the base after the lag was seen.
    #[tokio::test]
    async fn a_lag_is_one_gap_until_filled() {
        let vendor = FakeStream::new();
        let tape = Tape::of(hour());
        let (hub, _tmp) = rig(taji_tradestation::provider(), vendor.clone(), &tape);
        let mut series = opened(&hub, T0).await;
        live_at_t0(&hub, &vendor, &mut series).await;

        // More forming frames than the hold buffers, the series not reading.
        at(&hub, T0 + 90);
        for _ in 0..600 {
            vendor.publish(forming(T0 + 60));
            while vendor.queued() > 0 {
                tokio::task::yield_now().await;
            }
        }
        at(&hub, T0 + 150);
        let lagged = until(&mut series, |event| {
            matches!(event, SeriesEvent::Forming(_))
        })
        .await;
        assert_eq!(gaps_of(&lagged), Vec::<Vec<_>>::new());
        at(&hub, T0 + 241);
        vendor.publish(FakeStream::closed_bar(T0 + 180, 1.0));
        let healed = until(&mut series, closed_at(T0 + 180)).await;
        assert_eq!(
            gaps_of(&healed),
            [vec![(T0 + 60, T0 + 180)], vec![]],
            "{healed:?}"
        );
        // The relay closes T0 + 60 itself as the next minute arrives; it is
        // before the span, so the fill sends it again.
        assert_eq!(closes(&healed), [T0 + 60, T0 + 60, T0 + 120, T0 + 180]);
    }

    /// A relay behind the vendor's own channel lost what it skipped: a re-dial,
    /// the span breaking where the next event was forwarded. The vendor's
    /// history holds every minute it streamed: mid-session, a dense answer
    /// short of its ask is minutes not out yet.
    #[tokio::test]
    async fn a_vendor_channel_lag_is_one_gap_until_filled() {
        let vendor = FakeStream::new();
        let tape = Tape::of((T0 - 3_600..T0 + 1_380).step_by(60));
        let (hub, _tmp) = rig(taji_tradestation::provider(), vendor.clone(), &tape);
        let mut series = opened(&hub, T0).await;
        live_at_t0(&hub, &vendor, &mut series).await;

        // More closes than the vendor's channel holds, the relay not reading.
        at(&hub, T0 + 1_261);
        for minute in 1..=20 {
            vendor.publish(FakeStream::closed_bar(T0 + minute * 60, 1.0));
        }
        let lagged = until(&mut series, closed_at(T0 + 1_200)).await;
        at(&hub, T0 + 1_381);
        vendor.publish(FakeStream::closed_bar(T0 + 1_320, 1.0));
        let healed = [lagged, until(&mut series, closed_at(T0 + 1_320)).await].concat();
        assert_eq!(
            gaps_of(&healed),
            [vec![(T0 + 60, T0 + 1_320)], vec![]],
            "{healed:?}"
        );
    }

    /// `T0`'s span re-dialed and its first close at `T0 + 240` with the
    /// vendor refusing the fill: the gap `[T0 + 60, T0 + 240)` stays.
    async fn refused_fill(hub: &Arc<Hub>, vendor: &FakeStream, tape: &Tape, series: &mut Series) {
        vendor.announce(StreamStatus::Reconnecting);
        vendor.announce(StreamStatus::Connected);
        at(hub, T0 + 200);
        vendor.publish(FakeStream::closed_bar(T0 + 180, 1.0));
        let landed = until(series, closed_at(T0 + 180)).await;
        tape.refuse.store(true, Ordering::Relaxed);
        at(hub, T0 + 301);
        vendor.publish(FakeStream::closed_bar(T0 + 240, 1.0));
        let refused = [landed, until(series, closed_at(T0 + 240)).await].concat();
        tape.refuse.store(false, Ordering::Relaxed);
        assert_eq!(
            gaps_of(&refused),
            [vec![(T0 + 60, T0 + 240)]],
            "{refused:?}"
        );
    }

    /// A refused fill is asked again at the first close once the provider
    /// holds through its end (Alpaca on Basic, 960 s behind; the stream
    /// TradeStation's, as it happens), and not before; the seam that lateness
    /// leaves at the open fills with it.
    #[tokio::test]
    async fn a_refused_fill_is_asked_again_once_its_end_is_complete() {
        let vendor = FakeStream::new();
        let tape = Tape::of(hour());
        let (alpaca, ts) = (taji_alpaca::provider(), taji_tradestation::provider());
        let (_tmp, store) = store();
        let hub = Hub::stored(
            vec![(ts, vendor.clone() as Arc<dyn LiveStream>)],
            tokio::runtime::Handle::current(),
            store,
        );
        hub.seat(alpaca, tape.clone());
        super::super::lock(&hub.wanted).push(alpaca);
        hub.seat_grants(alpaca, taji_alpaca::source::plan(false));
        hub.seat_grants(ts, crate::hub::grants::tradestation_entitled());
        let mut series = opened(&hub, T0).await;
        let seam = (T0 - 900, T0);
        subscribed(&vendor).await;
        at(&hub, T0 + 61);
        vendor.publish(FakeStream::closed_bar(T0, 1.0));
        let first = until(&mut series, closed_at(T0)).await;
        assert_eq!(gaps_of(&first), [vec![seam]], "{first:?}");
        vendor.announce(StreamStatus::Reconnecting);
        vendor.announce(StreamStatus::Connected);
        at(&hub, T0 + 200);
        vendor.publish(FakeStream::closed_bar(T0 + 180, 1.0));
        let landed = until(&mut series, closed_at(T0 + 180)).await;
        tape.refuse.store(true, Ordering::Relaxed);
        at(&hub, T0 + 301);
        vendor.publish(FakeStream::closed_bar(T0 + 240, 1.0));
        let refused = [landed, until(&mut series, closed_at(T0 + 240)).await].concat();
        tape.refuse.store(false, Ordering::Relaxed);
        let fill = (T0 + 60, T0 + 240);
        assert_eq!(gaps_of(&refused), [vec![seam, fill]], "{refused:?}");

        at(&hub, T0 + 361);
        vendor.publish(FakeStream::closed_bar(T0 + 300, 1.0));
        let early = until(&mut series, closed_at(T0 + 300)).await;
        assert_eq!(
            closes(&early),
            [T0 + 300],
            "asked before its end is complete"
        );
        at(&hub, T0 + 1_261);
        vendor.publish(FakeStream::closed_bar(T0 + 1_200, 1.0));
        let healed = until(&mut series, closed_at(T0 + 1_200)).await;
        assert_eq!(gaps_of(&healed).last(), Some(&vec![]), "{healed:?}");
        let filled: Vec<i64> = (seam.0..seam.1)
            .chain(fill.0..fill.1)
            .step_by(60)
            .chain([T0 + 1_200])
            .collect();
        assert_eq!(closes(&healed), filled);
    }

    /// A refused fill is asked again at the next span break.
    #[tokio::test]
    async fn a_refused_fill_is_asked_again_at_the_next_break() {
        let vendor = FakeStream::new();
        let tape = Tape::of(hour());
        let (hub, _tmp) = rig(taji_tradestation::provider(), vendor.clone(), &tape);
        let mut series = opened(&hub, T0).await;
        live_at_t0(&hub, &vendor, &mut series).await;
        refused_fill(&hub, &vendor, &tape, &mut series).await;

        vendor.announce(StreamStatus::Reconnecting);
        vendor.announce(StreamStatus::Connected);
        at(&hub, T0 + 330);
        vendor.publish(FakeStream::closed_bar(T0 + 300, 1.0));
        let landed = until(&mut series, closed_at(T0 + 300)).await;
        at(&hub, T0 + 421);
        vendor.publish(FakeStream::closed_bar(T0 + 360, 1.0));
        let healed = [landed, until(&mut series, closed_at(T0 + 360)).await].concat();
        assert_eq!(gaps_of(&healed).last(), Some(&vec![]), "{healed:?}");
        assert!(closes(&healed).contains(&(T0 + 60)), "{healed:?}");
    }

    /// A lapsed hold whose re-open is refused leaves the caller's own future
    /// to win while it waits, with no feed; the re-open lands once allowed.
    #[tokio::test]
    async fn a_refused_reopen_waits_without_holding_the_caller() {
        let vendor = FakeStream::new();
        let tape = Tape::of(hour());
        let (hub, _tmp) = rig(taji_tradestation::provider(), vendor.clone(), &tape);
        let mut series = opened(&hub, T0).await;
        live_at_t0(&hub, &vendor, &mut series).await;

        hub.data_off(vec![taji_tradestation::provider()]);
        loop {
            let asked = series.recv_or(std::future::ready(()));
            match tokio::time::timeout(crate::hub::fake::HANG, asked).await {
                Ok(Err(())) if series.feed().is_none() => break,
                Ok(_) => tokio::task::yield_now().await,
                Err(_) => panic!("the refused re-open held the caller"),
            }
        }
        hub.data_off(Vec::new());
        while series.feed().is_none() {
            let asked = series.recv_or(std::future::ready(()));
            assert!(
                tokio::time::timeout(crate::hub::fake::HANG, asked)
                    .await
                    .is_ok(),
                "the re-open held the caller"
            );
            tokio::task::yield_now().await;
        }
        // The relay subscribes on its own task, after the feed is held.
        crate::hub::fake::settle("the vendor re-asked", || vendor.asked().len() == 2).await;
    }

    /// A hold that lapses right after each open, as a subscription the vendor
    /// refuses does, re-opens after a growing wait: a handful of opens in 2 s,
    /// never a spin. The spin is caught at 20 opens, the paused clock never
    /// moving while it runs.
    #[tokio::test(start_paused = true)]
    async fn a_lapse_right_after_its_open_waits_before_the_next() {
        let vendor = FakeStream::refusing("405 symbol limit");
        let tape = Tape::of(hour());
        let (hub, _tmp) = rig(taji_alpaca::provider(), vendor.clone(), &tape);
        let mut series = opened(&hub, T0).await;
        let mut end = std::pin::pin!(tokio::time::sleep(Duration::from_secs(2)));
        loop {
            let done = std::future::poll_fn(|cx| {
                if vendor.asked().len() > 20 {
                    return std::task::Poll::Ready(());
                }
                end.as_mut().poll(cx)
            });
            if series.recv_or(done).await.is_err() {
                break;
            }
        }
        let opens = vendor.asked().len();
        assert!(opens <= 5, "{opens} opens in 2 s");
    }

    /// The minutes from an hour before `at` to ten after it.
    fn hour_at(at: i64) -> impl Iterator<Item = i64> {
        (at - 3_600..at + 600).step_by(60)
    }

    /// 10:31 ET Tuesday 2026-09-08, after Labor Day, its series opened over
    /// a tape of that hour and Friday 2026-09-04's.
    async fn after_labor_day() -> (Arc<Hub>, tempfile::TempDir, Series, i64) {
        let now = T0 - 7 * DAY;
        let friday = now - 4 * DAY;
        let tape = Tape::of(hour_at(friday).chain(hour_at(now)));
        let (hub, tmp) = rig(taji_alpaca::provider(), FakeStream::new(), &tape);
        let series = opened(&hub, now).await;
        (hub, tmp, series, friday)
    }

    /// An intraday scroll-back over a holiday weekend widens a day at a time
    /// to the session before it.
    #[tokio::test]
    async fn an_extend_across_a_holiday_weekend_reaches_the_session_before() {
        let (_hub, _tmp, mut series, friday) = after_labor_day().await;
        let now = friday + 4 * DAY;
        let (bars, provider) = series
            .extend(&[now - 3_600 - DAY], true, |_, _, _| {})
            .await
            .expect("a chunk");
        let times: Vec<i64> = bars.iter().map(|bar| bar.time).collect();
        assert_eq!(times, hour_at(friday).collect::<Vec<_>>());
        assert_eq!(provider, Some(taji_alpaca::provider()));
    }

    fn times(bars: &[OHLCV]) -> Vec<i64> {
        bars.iter().map(|bar| bar.time).collect()
    }

    /// Three chunks are read at once and land newest first, though the
    /// oldest, stored, and the middle answer while the newest is still at the
    /// vendor.
    #[tokio::test]
    async fn a_series_chunks_land_newest_first_though_the_stored_oldest_answers_first() {
        let now = T0 + 3 * 3_600;
        let tape = Tape::of((now - 4 * 3_600..now).step_by(60));
        let (hub, _tmp) = rig(taji_tradestation::provider(), FakeStream::new(), &tape);
        let starts = [now - 2 * 3_600, now - 3 * 3_600, now - 4 * 3_600];
        opened(&hub, starts[1]).await;
        let mut series = opened(&hub, now).await;
        tape.slow_from.store(starts[0], Ordering::Relaxed);
        tape.slow_after.store(2, Ordering::Relaxed);
        super::super::lock(&tape.answered).clear();
        let mut landed = Vec::new();
        let (oldest, _) = series
            .extend(&starts, true, |bars, _, _| landed.push(times(&bars)))
            .await
            .expect("the oldest chunk");
        let answered = super::super::lock(&tape.answered).clone();
        assert_eq!(answered.last(), Some(&starts[0]), "{answered:?}");
        assert!(!answered.contains(&starts[2]), "the oldest off the store");
        let hour = |from: i64| (from..from + 3_600).step_by(60).collect::<Vec<_>>();
        assert_eq!(landed, [hour(starts[0]), hour(starts[1])]);
        assert_eq!(times(&oldest), hour(starts[2]));
    }

    /// An empty chunk over a weekend ends no walk: the older chunk past it
    /// still lands.
    #[tokio::test]
    async fn an_empty_middle_chunk_of_a_series_does_not_end_its_walk() {
        let now = T0 - DAY;
        let friday = now - 3 * DAY;
        let tape = Tape::of(hour_at(friday).chain([now - 3_660]).chain(hour_at(now)));
        let (hub, _tmp) = rig(taji_alpaca::provider(), FakeStream::new(), &tape);
        let mut series = opened(&hub, now).await;
        let start = now - 3_600;
        let starts = [start - DAY, start - 2 * DAY, start - 3 * DAY];
        let mut landed = Vec::new();
        let (oldest, _) = series
            .extend(&starts, true, |bars, _, _| landed.push(times(&bars)))
            .await
            .expect("Friday's");
        assert_eq!(landed, [vec![now - 3_660], vec![]]);
        assert_eq!(times(&oldest), hour_at(friday).collect::<Vec<_>>());
    }

    /// A reach reads exactly the span asked: over a holiday weekend nothing,
    /// never widened to the session before.
    #[tokio::test]
    async fn a_reach_reads_only_the_span_asked() {
        let (_hub, _tmp, mut series, friday) = after_labor_day().await;
        let now = friday + 4 * DAY;
        assert_eq!(
            series.reach(now - 3_600 - DAY, |_, _, _| {}).await,
            Ok((Vec::new(), Some(taji_alpaca::provider())))
        );
        let (bars, provider) =
            (series.reach(friday - 1_800, |_, _, _| {}).await).expect("Friday's");
        let times: Vec<i64> = bars.iter().map(|bar| bar.time).collect();
        assert_eq!(
            times,
            (friday - 1_800..friday + 600)
                .step_by(60)
                .collect::<Vec<_>>()
        );
        assert_eq!(provider, Some(taji_alpaca::provider()));
    }

    /// A daily series whose stream lapses reads its history again: what was
    /// reached before it stays reached, so the next scroll-back reads only
    /// older days and none is held twice.
    #[tokio::test]
    async fn a_reread_history_keeps_what_was_reached() {
        let today = T0 - T0.rem_euclid(DAY);
        let days = (1..400).map(|k| today - k * DAY);
        let tape = Tape::with_days([], days);
        let (hub, _tmp) = rig(taji_alpaca::provider(), FakeStream::new(), &tape);
        at(&hub, T0);
        let ask = SeriesAsk {
            symbol: "equity:AAPL".parse().expect("an item"),
            timeframe: Timeframe::Daily,
            adjustment: None,
            session: EquitySession::Regular,
            from: today - 30 * DAY,
        };
        let mut series = hub.series(&ask, &Policy::default());
        let history = |event: &SeriesEvent| matches!(event, SeriesEvent::History { .. });
        until(&mut series, history).await;
        let reached = today - 90 * DAY;
        let (bars, _) = series.reach(reached, |_, _, _| {}).await.expect("older");
        assert!(
            bars.iter()
                .all(|bar| (reached..ask.from).contains(&bar.time))
        );
        assert_eq!(series.start(), reached);

        series.reopen().await;
        until(&mut series, history).await;
        assert_eq!(series.start(), reached);
        let (bars, _) = (series.scroll(today - 150 * DAY, |_, _, _| {}).await).expect("older yet");
        assert!(!bars.is_empty());
        assert!(
            bars.iter().all(|bar| bar.time < reached),
            "{:?}",
            times(&bars)
        );
        assert_eq!(series.gaps(), Vec::new());
    }

    /// `[from, start)` in chunks `span` long phased on `from`, newest first:
    /// what [`Series::extend`] takes.
    fn spans(from: i64, start: i64, span: i64) -> Vec<i64> {
        let mut starts: Vec<i64> = (1..)
            .map(|k| from + k * span)
            .take_while(|at| *at < start)
            .collect();
        starts.reverse();
        starts.push(from);
        starts
    }

    /// A reach's chunks hold 1,000 session minutes, the oldest the rest: 45 days
    /// of AAPL's regular minutes before 2026-09-15 10:31 ET, Labor Day closed,
    /// are 11,701 bars. A longer read widens to 20 chunks.
    #[tokio::test]
    async fn a_reach_is_cut_by_session_minutes() {
        let tape = Tape::of(hour_at(T0));
        let (hub, _tmp) = rig(taji_alpaca::provider(), FakeStream::new(), &tape);
        let series = opened(&hub, T0).await;
        let (from, start) = (T0 - 45 * DAY, series.minutes.from);
        let alpaca = Some(taji_alpaca::provider());
        let session = |t: i64| {
            super::super::chart_session("AAPL", InstrumentClass::Equity, series.ask.session, t)
                .is_some()
        };
        let counts = |starts: &[i64]| -> Vec<usize> {
            let ends = std::iter::once(start).chain(starts.iter().copied());
            (starts.iter().zip(ends))
                .map(|(&a, b)| (a..b).step_by(60).filter(|t| session(*t)).count())
                .collect()
        };
        assert_eq!(counts(&[from]), [11_701]);
        let starts = series.chunk_starts(from, start, alpaca);
        let mut sizes = counts(&starts);
        assert_eq!(sizes.pop(), Some(701), "{sizes:?}");
        assert_eq!(sizes, [1_000; 11]);
        assert!(starts[..11].iter().all(|t| session(*t)), "{starts:?}");
        assert_eq!(series.chunk_starts(start, start, alpaca), [start]);
        let far = series.chunk_starts(T0 - 200 * DAY, start, alpaca);
        assert!(far.len() <= CHART_READS, "{far:?}");
        assert!(counts(&far)[0] > 1_000, "{far:?}");
        assert_eq!(series.chunk_starts(from, start, None), [from]);
    }

    /// A 1h reach off Alpaca, whose 30m tier cuts at 33 bars, is chunks of 16
    /// regular hours.
    #[tokio::test]
    async fn a_coarse_reach_is_cut_by_session_minutes_at_its_tier() {
        let open = T0 - 3_660;
        let tape = Tape::of((open..T0 + 600).step_by(60));
        let (hub, _tmp) = rig(taji_alpaca::provider(), FakeStream::new(), &tape);
        // Alpaca holds the 09:30 hour once its 960 s clip is past 10:30.
        at(&hub, T0 + 960);
        let ask = SeriesAsk {
            symbol: "equity:AAPL".parse().expect("an item"),
            timeframe: Timeframe::from_word("1h").expect("1h"),
            adjustment: None,
            session: EquitySession::Regular,
            from: open,
        };
        let mut series = hub.series(&ask, &Policy::default());
        let first = next(&mut series).await;
        let SeriesEvent::History { .. } = first else {
            panic!("no history first: {first:?}");
        };
        let session = |t: i64| {
            super::super::chart_session("AAPL", InstrumentClass::Equity, ask.session, t).is_some()
        };
        let start = open;
        let starts = series.chunk_starts(T0 - 20 * DAY, start, Some(taji_alpaca::provider()));
        let ends = std::iter::once(start).chain(starts.iter().copied());
        let mut sizes: Vec<usize> = (starts.iter().zip(ends))
            .map(|(&a, b)| (a..b).step_by(3_600).filter(|t| session(*t)).count())
            .collect();
        sizes.pop();
        assert!(sizes.len() >= 3, "{sizes:?}");
        assert!(sizes.iter().all(|n| *n == 16), "{sizes:?}");
    }

    /// A first paint at `tf` off `provider` reaching past one first-paint
    /// chunk is read in those chunks all in flight at once, its history
    /// holding every one.
    async fn first_paint_in_chunks_at_once(provider: ProviderId, tf: &str, session: EquitySession) {
        let from = T0 - 90 * DAY;
        let tape = Tape::of((from..T0).step_by(1_800).map(|t| t - t.rem_euclid(1_800)));
        tape.slow_from.store(i64::MIN, Ordering::Relaxed);
        let (hub, _tmp) = rig(provider, FakeStream::new(), &tape);
        at(&hub, T0);
        let ask = SeriesAsk {
            symbol: "equity:AAPL".parse().expect("an item"),
            timeframe: Timeframe::from_word(tf).expect("a timeframe"),
            adjustment: None,
            session,
            from,
        };
        let mut series = hub.series(&ask, &Policy::default());
        let chunks = series.chunk_starts(from, T0, Some(provider));
        tape.slow_after.store(chunks.len(), Ordering::Relaxed);
        let SeriesEvent::History { bars, .. } = next(&mut series).await else {
            panic!("no history first");
        };
        assert_eq!(series.chunk_starts(from, T0, Some(provider)), chunks);
        assert!((2..=CHART_READS).contains(&chunks.len()), "{chunks:?}");
        let answered = super::super::lock(&tape.answered).clone();
        assert_eq!(answered.len(), chunks.len(), "{answered:?}");
        assert_eq!(tape.most.load(Ordering::Relaxed), chunks.len());
        let first = bars.first().expect("bars").time;
        let bar = ask.timeframe.seconds();
        assert!(
            first < chunks[chunks.len() - 2] && first > from - bar,
            "{first}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn an_alpaca_first_paint_is_read_in_chunks_at_once() {
        first_paint_in_chunks_at_once(taji_alpaca::provider(), "1h", EquitySession::Regular).await;
        first_paint_in_chunks_at_once(taji_alpaca::provider(), "4h", EquitySession::Extended).await;
    }

    /// TradeStation's regular 1h and 4h, native, are cut at 30m's span.
    #[tokio::test(start_paused = true)]
    async fn a_tradestation_hour_first_paint_is_read_in_chunks_at_once() {
        let ts = taji_tradestation::provider();
        first_paint_in_chunks_at_once(ts, "1h", EquitySession::Regular).await;
        first_paint_in_chunks_at_once(ts, "4h", EquitySession::Regular).await;
    }

    /// A 4h first paint off IBKR's crypto, which folds the tier from minutes
    /// (unmeasured, so not asked native), reads 1,000 minutes at most however
    /// far back it was asked.
    #[tokio::test]
    async fn a_folded_tiers_first_read_is_a_thousand_minutes() {
        let tape = Tape::of((T0 - 2 * DAY..T0).step_by(60));
        let (hub, _tmp) = rig(taji_ibkr::provider(), FakeStream::new(), &tape);
        at(&hub, T0);
        let ask = SeriesAsk {
            symbol: "crypto:BTC/USD".parse().expect("an item"),
            timeframe: Timeframe::from_word("4h").expect("4h"),
            adjustment: None,
            session: EquitySession::Regular,
            from: T0 - 90 * DAY,
        };
        let mut series = hub.series(&ask, &Policy::default());
        let first = next(&mut series).await;
        let SeriesEvent::History { .. } = first else {
            panic!("no history first: {first:?}");
        };
        let one = Timeframe::OneMinute;
        let floor = super::super::tail_start(
            "BTC/USD",
            InstrumentClass::Crypto,
            one,
            ask.session,
            1_000,
            T0,
        );
        let answered = super::super::lock(&tape.answered).clone();
        assert!(!answered.is_empty());
        assert!(
            answered.iter().all(|start| *start >= floor),
            "{answered:?} {floor}"
        );
    }

    /// A long reach is read in its chunks at once and applied newest
    /// first, though the newest answers last, the series starting where asked.
    #[tokio::test]
    async fn a_reach_reads_its_chunks_at_once_and_applies_them_newest_first() {
        let now = T0;
        let from = now - 45 * DAY;
        let marks = (1..45).map(|day| now - day * DAY - 1_800);
        let tape = Tape::of(hour_at(now).chain(marks));
        let (hub, _tmp) = rig(taji_alpaca::provider(), FakeStream::new(), &tape);
        let mut series = opened(&hub, now).await;
        let starts = series.chunk_starts(from, series.minutes.from, series.minutes.provider);
        let newest = starts[0];
        tape.slow_from.store(newest, Ordering::Relaxed);
        tape.slow_after
            .store(taji_brokerage::REACH_SHARE, Ordering::Relaxed);
        tape.most.store(0, Ordering::Relaxed);
        super::super::lock(&tape.answered).clear();
        let mut landed = Vec::new();
        let (oldest, _) = series
            .reach(from, |bars, _, _| landed.push(times(&bars)))
            .await
            .expect("the oldest chunk");
        landed.push(times(&oldest));
        assert!(tape.most.load(Ordering::Relaxed) >= 2, "one read at a time");
        let answered = super::super::lock(&tape.answered).clone();
        assert_eq!(answered.len(), starts.len(), "{answered:?}");
        // The newest, slowest, holds the rest of its share's window behind it.
        let window = taji_brokerage::REACH_SHARE;
        assert_eq!(answered[window - 1], newest, "{answered:?}");
        let newer_first = |w: &[Vec<i64>]| w[1].iter().all(|t| w[0].iter().all(|n| t < n));
        assert!(landed.windows(2).all(newer_first), "{landed:?}");
        assert!(
            landed
                .concat()
                .iter()
                .all(|t| (from..now - 3_600).contains(t))
        );
        assert_eq!(series.minutes.from, from);
    }

    /// A refused chunk ends a reach: the older chunk past it is dropped, the
    /// series starting at the newest chunk's start.
    #[tokio::test]
    async fn a_refused_chunk_ends_a_reach() {
        let midnight = T0 - T0.rem_euclid(DAY);
        let tape = Tape::with_days([], (1..=60).map(|day| midnight - day * DAY));
        let (hub, _tmp) = rig(taji_alpaca::provider(), FakeStream::new(), &tape);
        at(&hub, T0);
        let ask = SeriesAsk {
            symbol: "equity:AAPL".parse().expect("an item"),
            timeframe: Timeframe::Daily,
            adjustment: None,
            session: EquitySession::Regular,
            from: midnight - 20 * DAY,
        };
        let mut series = hub.series(&ask, &Policy::default());
        assert!(matches!(
            next(&mut series).await,
            SeriesEvent::History { .. }
        ));
        let from = midnight - 50 * DAY;
        tape.refused_at.store(from + 15 * DAY, Ordering::Relaxed);
        let mut landed = Vec::new();
        let starts = spans(from, ask.from, 10 * DAY);
        let refused = series
            .extend(&starts, false, |bars, _, _| landed.push(times(&bars)))
            .await;
        assert!(refused.is_err(), "{refused:?}");
        assert_eq!(landed.len(), 1, "{landed:?}");
        assert!(
            landed[0]
                .iter()
                .all(|t| (from + 20 * DAY..ask.from).contains(t))
        );
        assert_eq!(
            series.upper.as_ref().map(|upper| upper.from),
            Some(from + 20 * DAY)
        );
    }

    /// A refused intraday chunk is what the store holds of it, off no
    /// provider.
    #[tokio::test]
    async fn a_refused_chunk_is_answered_from_the_store() {
        let now = T0 + 3 * 3_600;
        let tape = Tape::of((now - 3 * 3_600..now).step_by(60));
        let (hub, _tmp) = rig(taji_alpaca::provider(), FakeStream::new(), &tape);
        let (held, _) = (opened(&hub, now).await)
            .reach(now - 7_200, |_, _, _| {})
            .await
            .expect("an hour");
        assert_eq!(held.len(), 60);
        let mut series = opened(&hub, now).await;
        tape.refuse.store(true, Ordering::Relaxed);
        let (bars, provider) = series
            .extend(&[now - 10_800], true, |_, _, _| {})
            .await
            .expect("the store's");
        let times: Vec<i64> = bars.iter().map(|bar| bar.time).collect();
        assert_eq!(
            times,
            (now - 7_200..now - 3_600).step_by(60).collect::<Vec<_>>()
        );
        assert_eq!(provider, None);
    }

    /// Regular-session minutes to `now`, 2026-01-06 15:30 EST, from 46 days
    /// before: weekends, Thanksgiving, Christmas and New Year's Day closed,
    /// the day after Thanksgiving and Christmas Eve closing at 13:00.
    fn holiday_tape(now: i64) -> Arc<Tape> {
        let (holidays, early) = ([20_419, 20_447, 20_454], [20_420, 20_446]);
        let days =
            (now / DAY - 46..=now / DAY).filter(|e| (e + 3) % 7 < 5 && !holidays.contains(e));
        Tape::of(days.flat_map(|e| {
            let close = if early.contains(&e) { 64_800 } else { 75_600 };
            (e * DAY + 52_200..e * DAY + close).step_by(60)
        }))
    }

    /// A long reach in its chunks, the newest answered last, holds what one
    /// read of its window does: the same bars in order, none twice at a
    /// boundary, the same start, segments and gaps.
    #[tokio::test]
    async fn a_chunked_reach_holds_what_one_read_holds() {
        let now = 1_767_731_400;
        let from = now - 45 * DAY;
        let (one_tape, tape) = (holiday_tape(now), holiday_tape(now));
        let (one_hub, _one_tmp) = rig(taji_alpaca::provider(), FakeStream::new(), &one_tape);
        let mut one = opened(&one_hub, now).await;
        let (read, _) = (one.extend(&[from], false, |_, _, _| {}).await).expect("one read");
        let taped: Vec<OHLCV> = one_tape
            .bars
            .range(from..now - 3_600)
            .map(|(_, bar)| *bar)
            .collect();
        assert_eq!(read, taped);

        let (hub, _tmp) = rig(taji_alpaca::provider(), FakeStream::new(), &tape);
        let mut series = opened(&hub, now).await;
        let starts = series.chunk_starts(from, series.minutes.from, series.minutes.provider);
        let newest = starts[0];
        tape.slow_from.store(newest, Ordering::Relaxed);
        tape.slow_after
            .store(taji_brokerage::REACH_SHARE, Ordering::Relaxed);
        super::super::lock(&tape.answered).clear();
        let mut landed = Vec::new();
        let (oldest, _) = series
            .reach(from, |bars, _, _| landed.push(bars))
            .await
            .expect("the oldest chunk");
        let answered = super::super::lock(&tape.answered).clone();
        assert_eq!(answered.len(), starts.len(), "{answered:?}");
        let window = taji_brokerage::REACH_SHARE;
        assert_eq!(answered[window - 1], newest, "{answered:?}");
        let held: Vec<OHLCV> = (std::iter::once(oldest).chain(landed.into_iter().rev()))
            .flatten()
            .collect();
        assert!(
            held.windows(2).all(|w| w[0].time < w[1].time),
            "out of order or twice"
        );
        assert_eq!(held, read);
        assert_eq!(series.minutes.from, one.minutes.from);
        assert_eq!(series.segments(), one.segments());
        assert_eq!(series.sent, one.sent);
        assert_eq!(series.sent, []);
    }

    /// A refused intraday chunk the store holds no bar of ends a reach, the
    /// series starting at the last chunk applied, so a later reach, once the
    /// vendor answers, reads the span.
    #[tokio::test]
    async fn a_refused_chunk_the_store_holds_nothing_of_ends_a_reach() {
        let now = T0 + 5 * 3_600;
        let tape = Tape::of((now - 4 * 3_600..now + 600).step_by(60));
        let (hub, _tmp) = rig(taji_alpaca::provider(), FakeStream::new(), &tape);
        let mut series = opened(&hub, now).await;
        let from = now - 4 * 3_600;
        tape.refused_at.store(now - 9_000, Ordering::Relaxed);
        let starts = spans(from, series.minutes.from, 3_600);
        let refused = series.extend(&starts, false, |_, _, _| {}).await;
        assert!(refused.is_err(), "{refused:?}");
        assert_eq!(series.minutes.from, now - 7_200);
        tape.refused_at.store(i64::MIN, Ordering::Relaxed);
        let mut landed = Vec::new();
        let starts = spans(from, series.minutes.from, 3_600);
        let (oldest, _) = series
            .extend(&starts, false, |bars, _, _| landed.extend(times(&bars)))
            .await
            .expect("the span");
        landed.splice(0..0, times(&oldest));
        landed.sort_unstable();
        assert_eq!(landed, (from..now - 7_200).step_by(60).collect::<Vec<_>>());
        assert_eq!(series.minutes.from, from);
    }

    /// A minute forwarded forming and never closed by its vendor before a
    /// later close (a vendor closing every window itself, as Schwab does): the
    /// wire closes it once on its partial, unconfirmed, and the series ends
    /// the span before it: one gap, filled at once with the history bar.
    #[tokio::test]
    async fn a_minute_formed_and_never_closed_is_one_gap_until_filled() {
        let vendor = FakeStream::closing_every_bar();
        let tape = Tape::of(hour());
        let (hub, _tmp) = rig(taji_tradestation::provider(), vendor.clone(), &tape);
        let mut series = opened(&hub, T0).await;
        live_at_t0(&hub, &vendor, &mut series).await;
        let mut wire = hub
            .stream(
                &super::super::minutes(&series.ask.symbol, series.ask.session),
                &Policy::default(),
            )
            .expect("the series' wire");
        let mut events = wire.events();

        at(&hub, T0 + 70);
        let px = Decimal::from(7);
        let partial = OHLCV {
            open: px,
            high: px,
            low: px,
            close: px,
            ..bar(T0 + 60)
        };
        vendor.publish(BarEvent::Live(BarSnapshot {
            symbol: "AAPL".into(),
            timeframe: Timeframe::OneMinute,
            bar: partial,
            is_closed: false,
        }));
        at(&hub, T0 + 130);
        vendor.publish(forming(T0 + 120));
        at(&hub, T0 + 181);
        vendor.publish(FakeStream::closed_bar(T0 + 120, 1.0));
        let healed = until(&mut series, closed_at(T0 + 120)).await;
        assert_eq!(
            gaps_of(&healed),
            [vec![(T0 + 60, T0 + 120)], vec![]],
            "{healed:?}"
        );
        assert_eq!(closes(&healed), [T0 + 60, T0 + 120]);
        assert!(
            healed.contains(&SeriesEvent::Closed(bar(T0 + 60))),
            "the history bar, not the partial: {healed:?}"
        );
        let mut closed = Vec::new();
        while let Ok(event) = events.try_recv() {
            if let FeedEvent::Closed { bar, confirmed } = event {
                closed.push((bar.time, confirmed));
            }
        }
        assert_eq!(closed, [(T0 + 60, false), (T0 + 120, true)]);
    }

    /// A minute the wire closed unconfirmed whose vendor close lands after
    /// (an Alpaca stock's seal at the next print, Schwab's late row): the
    /// series ends with the vendor's bar for it, once, and no gap.
    #[tokio::test]
    async fn a_minute_closed_unconfirmed_then_by_its_vendor_is_the_vendors_bar() {
        let vendor = FakeStream::closing_every_bar();
        let tape = Tape::of(hour());
        let (hub, _tmp) = rig(taji_tradestation::provider(), vendor.clone(), &tape);
        let mut series = opened(&hub, T0).await;
        live_at_t0(&hub, &vendor, &mut series).await;
        let mut wire = hub
            .stream(
                &super::super::minutes(&series.ask.symbol, series.ask.session),
                &Policy::default(),
            )
            .expect("the series' wire");
        let mut events = wire.events();
        /// Every close on `events` onto `seen`, through `time`'s, `confirmed`.
        async fn through(
            events: &mut broadcast::Receiver<FeedEvent>,
            seen: &mut Vec<(i64, bool)>,
            time: i64,
            confirmed: bool,
        ) {
            while seen.last() != Some(&(time, confirmed)) {
                let event = tokio::time::timeout(crate::hub::fake::HANG, events.recv()).await;
                if let FeedEvent::Closed { bar, confirmed } =
                    event.expect("the close").expect("the wire")
                {
                    seen.push((bar.time, confirmed));
                }
            }
        }
        let mut closed = Vec::new();
        at(&hub, T0 + 70);
        vendor.publish(forming(T0 + 60));
        at(&hub, T0 + 130);
        vendor.publish(forming(T0 + 120));
        through(&mut events, &mut closed, T0 + 60, false).await;
        let sealed = FakeStream::closed_bar(T0 + 60, 7.0);
        let BarEvent::Live(BarSnapshot { bar: vendors, .. }) = sealed.clone() else {
            unreachable!("a live bar");
        };
        at(&hub, T0 + 140);
        vendor.publish(sealed);
        through(&mut events, &mut closed, T0 + 60, true).await;
        at(&hub, T0 + 181);
        vendor.publish(FakeStream::closed_bar(T0 + 120, 1.0));
        through(&mut events, &mut closed, T0 + 120, true).await;
        let healed = until(&mut series, closed_at(T0 + 120)).await;
        assert_eq!(closes(&healed), [T0 + 60, T0 + 120], "{healed:?}");
        assert!(
            healed.contains(&SeriesEvent::Closed(vendors)),
            "the vendor's bar: {healed:?}"
        );
        assert!(gaps_of(&healed).iter().all(Vec::is_empty), "{healed:?}");
        assert_eq!(
            closed,
            [(T0 + 60, false), (T0 + 60, true), (T0 + 120, true)]
        );
    }

    /// A 5 s bar of IB's realtime stream at `at`.
    fn five_s(at: i64) -> taji_ibkr::Frame<RealtimeBar> {
        Ok(SubscriptionItem::Data(RealtimeBar {
            date: time::OffsetDateTime::from_unix_timestamp(at).expect("an instant"),
            open: 100.0,
            high: 100.0,
            low: 100.0,
            close: 100.0,
            volume: Some(10.0),
            wap: Some(100.0),
            count: Some(1),
        }))
    }

    /// The upstream's status as `data/hub` reads it.
    async fn row_says(hub: &Hub, status: UpstreamStatus) {
        while hub.rows().first().is_none_or(|row| row.status != status) {
            tokio::task::yield_now().await;
        }
    }

    /// IB's 1100 then 1102 is a re-dial: the minutes between are one gap.
    #[tokio::test]
    async fn an_ibkr_outage_is_one_gap_until_filled() {
        let fake = Arc::new(taji_ibkr::fake::FakeTws::default());
        fake.details(vec![ContractDetails {
            contract: Contract::stock("AAPL").build(),
            ..ContractDetails::default()
        }]);
        let tws: Arc<dyn taji_ibkr::Tws> = fake.clone();
        let live = taji_ibkr::IbkrLive::new(Arc::new(move |_| {
            let tws = tws.clone();
            Box::pin(async move { Ok(tws) })
        }));
        let tape = Tape::of(hour());
        let (hub, _tmp) = rig(taji_ibkr::provider(), Arc::new(live), &tape);
        hub.seat_grants(
            taji_ibkr::provider(),
            taji_ibkr::source::grants_of(&BTreeMap::from([(
                InstrumentClass::Equity,
                Some(Access::Realtime),
            )])),
        );
        let mut series = opened(&hub, T0).await;
        while fake.streams.lock().expect("streams").is_empty() {
            tokio::task::yield_now().await;
        }
        at(&hub, T0 + 61);
        assert!(fake.push_bar(five_s(T0 + 55)));
        let first = until(&mut series, closed_at(T0)).await;
        assert_eq!(gaps_of(&first), Vec::<Vec<_>>::new(), "{first:?}");

        fake.push_notice(1100);
        row_says(&hub, UpstreamStatus::Dialing).await;
        fake.push_notice(1102);
        row_says(&hub, UpstreamStatus::Live).await;
        at(&hub, T0 + 200);
        assert!(fake.push_bar(five_s(T0 + 180 + 55)));
        let landed = until(&mut series, closed_at(T0 + 180)).await;
        at(&hub, T0 + 301);
        assert!(fake.push_bar(five_s(T0 + 240 + 55)));
        let healed = [landed, until(&mut series, closed_at(T0 + 240)).await].concat();
        assert_eq!(
            gaps_of(&healed),
            [vec![(T0 + 60, T0 + 240)], vec![]],
            "{healed:?}"
        );
        assert_eq!(
            closes(&healed),
            [T0 + 180, T0 + 60, T0 + 120, T0 + 180, T0 + 240]
        );
    }

    /// The minute that just closed was not out when the history was read: the
    /// history-to-stream fill at the first live bar asks it again.
    #[tokio::test]
    async fn a_first_loads_unpublished_last_minute_is_filled_at_the_first_bar() {
        let vendor = FakeStream::new();
        let tape = Tape::of(hour());
        tape.out_before.store(T0 - 60, Ordering::Relaxed);
        let (hub, _tmp) = rig(taji_tradestation::provider(), vendor.clone(), &tape);
        let mut series = opened(&hub, T0).await;
        tape.out_before.store(i64::MAX, Ordering::Relaxed);
        subscribed(&vendor).await;
        at(&hub, T0 + 61);
        vendor.publish(FakeStream::closed_bar(T0, 1.0));
        let filled = until(&mut series, closed_at(T0)).await;
        assert_eq!(gaps_of(&filled), Vec::<Vec<_>>::new(), "{filled:?}");
        assert_eq!(closes(&filled), [T0 - 60, T0]);
    }

    /// A Basic key's history stops 960 s short of now and its stream runs 900 s
    /// behind: the minute between them is filled at the stream's first close,
    /// not 15 minutes later (else the bucket before the forming one is in
    /// neither).
    #[tokio::test]
    async fn a_delayed_streams_first_close_fills_from_the_history() {
        let vendor = FakeStream::new();
        let tape = Tape::of(hour());
        tape.out_before.store(T0 - 60, Ordering::Relaxed);
        let (hub, _tmp) = rig(taji_alpaca::provider(), vendor.clone(), &tape);
        hub.seat_grants(taji_alpaca::provider(), taji_alpaca::source::plan(false));
        at(&hub, T0 + 900);
        let ask = SeriesAsk {
            symbol: "equity:AAPL".parse().expect("an item"),
            timeframe: Timeframe::OneMinute,
            adjustment: None,
            session: EquitySession::Regular,
            from: T0 - 3_600,
        };
        let mut series = hub.series(&ask, &Policy::default());
        let SeriesEvent::History { bars, .. } = next(&mut series).await else {
            panic!("no history first");
        };
        assert_eq!(bars.last().map(|bar| bar.time), Some(T0 - 120));
        assert_eq!(series.feed().and_then(Feed::delay_s), Some(900));
        tape.out_before.store(i64::MAX, Ordering::Relaxed);
        subscribed(&vendor).await;
        at(&hub, T0 + 961);
        vendor.publish(FakeStream::closed_bar(T0, 1.0));
        let first = until(&mut series, closed_at(T0)).await;
        assert_eq!(closes(&first), [T0 - 60, T0], "{first:?}");
    }

    /// The wall at `now` on a Basic key: a minute is out 900 s after it closes.
    fn delayed_at(hub: &Hub, tape: &Tape, now: i64) {
        at(hub, now);
        tape.out_before.store(now - 959, Ordering::Relaxed);
    }

    /// A Basic key's series opened at `T0 + 900`, its stream 900 s behind the
    /// wall, streamed through `T0 + 900`: past what its history holds.
    async fn delayed_past_its_history(vendor: &FakeStream, tape: &Tape, hub: &Arc<Hub>) -> Series {
        tape.out_before.store(T0 - 60, Ordering::Relaxed);
        hub.seat_grants(taji_alpaca::provider(), taji_alpaca::source::plan(false));
        at(hub, T0 + 900);
        let ask = SeriesAsk {
            symbol: "equity:AAPL".parse().expect("an item"),
            timeframe: Timeframe::OneMinute,
            adjustment: None,
            session: EquitySession::Regular,
            from: T0 - 3_600,
        };
        let mut series = hub.series(&ask, &Policy::default());
        next(&mut series).await;
        subscribed(vendor).await;
        for minute in 0..=15 {
            delayed_at(hub, tape, T0 + 961 + minute * 60);
            vendor.publish(FakeStream::closed_bar(T0 + minute * 60, 1.0));
            until(&mut series, closed_at(T0 + minute * 60)).await;
        }
        series
    }

    /// A delayed feed's re-dial breaks its span its delay before the wall it
    /// landed at: what it lost while down is filled within the minutes after,
    /// not once the stream reaches the wall's minute 15 minutes later.
    #[tokio::test]
    async fn a_delayed_redial_leaves_no_bar_missing_at_the_join() {
        let vendor = FakeStream::new();
        let tape = Tape::of((T0 - 3_600..T0 + 1_800).step_by(60));
        let (hub, _tmp) = rig(taji_alpaca::provider(), vendor.clone(), &tape);
        let mut series = delayed_past_its_history(&vendor, &tape, &hub).await;
        vendor.announce(StreamStatus::Reconnecting);
        vendor.announce(StreamStatus::Connected);
        let mut seen = Vec::new();
        for minute in 18..=20 {
            delayed_at(&hub, &tape, T0 + 961 + minute * 60);
            vendor.publish(FakeStream::closed_bar(T0 + minute * 60, 1.0));
            seen.extend(until(&mut series, closed_at(T0 + minute * 60)).await);
        }
        let closed = closes(&seen);
        assert!(
            closed.contains(&(T0 + 960)) && closed.contains(&(T0 + 1_020)),
            "{seen:?}"
        );
    }

    /// A delayed hold that lags breaks its span its delay before the wall it
    /// was seen at, so the next close it streams fills what it skipped.
    #[tokio::test]
    async fn a_delayed_lag_leaves_no_bar_missing_at_the_join() {
        let vendor = FakeStream::new();
        let tape = Tape::of((T0 - 3_600..T0 + 1_800).step_by(60));
        let (hub, _tmp) = rig(taji_alpaca::provider(), vendor.clone(), &tape);
        let mut series = delayed_past_its_history(&vendor, &tape, &hub).await;
        delayed_at(&hub, &tape, T0 + 1_950);
        for _ in 0..600 {
            vendor.publish(forming(T0 + 960));
            while vendor.queued() > 0 {
                tokio::task::yield_now().await;
            }
        }
        delayed_at(&hub, &tape, T0 + 2_010);
        until(&mut series, |event| {
            matches!(event, SeriesEvent::Forming(_))
        })
        .await;
        delayed_at(&hub, &tape, T0 + 2_101);
        vendor.publish(FakeStream::closed_bar(T0 + 1_140, 1.0));
        let healed = until(&mut series, closed_at(T0 + 1_140)).await;
        let closed = closes(&healed);
        assert!(
            closed.contains(&(T0 + 1_020)) && closed.contains(&(T0 + 1_080)),
            "{healed:?}"
        );
    }

    const MES: &str = "MESZ26";

    /// Yahoo's clip of a future's bars: how long after a minute's start the
    /// hub holds it, from the second after.
    const LATE: i64 = 660;

    /// The second the hub first holds the minute from `minute`.
    fn held_at(minute: i64) -> i64 {
        minute + LATE + 1
    }

    /// The second `hub` first holds Yahoo's minutes of the future through
    /// `end`, a minute's start ([`super::super::held_from`]).
    fn yahoo_holds(hub: &Hub, end: i64) -> i64 {
        let (yahoo, future) = (taji_yahoo::provider(), InstrumentClass::Future);
        super::super::held_from(yahoo, future, Interval::OneMinute, &hub.grants(), end)
    }

    /// What `hub`'s Yahoo holds of the future's minutes at the seam's read,
    /// `T0 + 61` ([`late_series`]), as [`super::super::held_through`] says.
    fn yahoo_held_at_seam(hub: &Hub) -> i64 {
        let on = (MES, InstrumentClass::Future, EquitySession::Regular);
        let (yahoo, grants) = (taji_yahoo::provider(), &hub.grants());
        super::super::held_through(yahoo, on, Interval::OneMinute, grants, T0 + 61)
    }

    fn mes_closed(time: i64) -> BarEvent {
        BarEvent::Live(BarSnapshot {
            symbol: MES.into(),
            timeframe: Timeframe::OneMinute,
            bar: bar(time),
            is_closed: true,
        })
    }

    /// The owner's chart of 2026-12-18: a future's `timeframe` series from an
    /// hour before `T0`, its history off Yahoo, whose CME bars are out `late`
    /// seconds after they close (600 then), its stream the [`window`]'s off
    /// `live`. With `window_history` that is Robinhood's, which ranks first for
    /// the history but serves none here, so every read is composed and passes
    /// to Yahoo; without, it is [`ToyWindow`], which reads no history, so
    /// Yahoo's reads are its own. The hub's clock runs with tokio's from `T0`.
    /// With the tape, the history's last bar, and the events of the window's
    /// first close, `T0`'s, a minute later.
    async fn late_history_live_stream(
        live: &Arc<FakeStream>,
        timeframe: Timeframe,
        late: i64,
        window_history: bool,
    ) -> (
        Arc<Hub>,
        tempfile::TempDir,
        Series,
        Arc<Tape>,
        i64,
        Vec<SeriesEvent>,
    ) {
        late_series(live, &mes(timeframe, T0 - 3_660), late, window_history).await
    }

    /// [`late_history_live_stream`] of `ask`.
    async fn late_series(
        live: &Arc<FakeStream>,
        ask: &SeriesAsk,
        late: i64,
        window_history: bool,
    ) -> (
        Arc<Hub>,
        tempfile::TempDir,
        Series,
        Arc<Tape>,
        i64,
        Vec<SeriesEvent>,
    ) {
        let from = ask.from.min(T0 - 3_660);
        let (hub, tmp, tape) = late_history(live, late, from, window_history);
        let mut series = hub.series(ask, &Policy::default());
        let SeriesEvent::History { bars, gaps, .. } = next(&mut series).await else {
            panic!("no history first");
        };
        assert_eq!(gaps, [], "{gaps:?}");
        assert_eq!(series.provider(), Some(taji_yahoo::provider()));
        let window = window(window_history);
        assert_eq!(series.feed().map(Feed::provider), Some(window));
        subscribed(live).await;
        tokio::time::advance(Duration::from_secs(61)).await;
        live.publish(mes_closed(T0));
        let seam = until(&mut series, closed_at(T0)).await;
        let last = bars.last().expect("a history").time;
        (hub, tmp, series, tape, last, seam)
    }

    /// The future's series at `timeframe` from `from`.
    fn mes(timeframe: Timeframe, from: i64) -> SeriesAsk {
        SeriesAsk {
            symbol: format!("future:{MES}").parse().expect("an item"),
            timeframe,
            adjustment: None,
            session: EquitySession::Regular,
            from,
        }
    }

    /// [`late_history_live_stream`]'s hub, opening no series; its tape holds
    /// minutes from `from` and the daily bars of the three sessions before
    /// `T0`'s.
    fn late_history(
        live: &Arc<FakeStream>,
        late: i64,
        from: i64,
        window_history: bool,
    ) -> (Arc<Hub>, tempfile::TempDir, Arc<Tape>) {
        let (window, yahoo) = (window(window_history), taji_yahoo::provider());
        let mut sources = super::super::Vendors::builtin().seat().0;
        if !window_history {
            sources.push(Arc::new(ToyWindow));
        }
        let (tmp, store) = store();
        let hub = Hub::sourced(
            vec![(window, live.clone() as Arc<dyn LiveStream>)],
            sources,
            tokio::runtime::Handle::current(),
            store,
        );
        let bars = crate::hub::grants::ClassGrant {
            products: [(DataProduct::Bars, Access::Realtime)].into(),
            ..Default::default()
        };
        hub.seat_grants(window, [(InstrumentClass::Future, Some(bars))].into());
        let monday = 1_789_344_000;
        let tape = Tape::with_days(
            (from..T0 + 1_800).step_by(60),
            [monday - 4 * DAY, monday - 3 * DAY, monday],
        );
        let _ = tape.late.set((Arc::downgrade(&hub), late));
        hub.seat(yahoo, tape.clone());
        super::super::lock(&hub.wanted).push(yahoo);
        hub.clock_at(T0);
        (hub, tmp, tape)
    }

    /// The provider [`late_history`] streams the future's minutes off:
    /// Robinhood's window `with_history` of the future, else [`ToyWindow`].
    fn window(with_history: bool) -> ProviderId {
        if with_history {
            taji_robinhood::provider()
        } else {
            ProviderId::register(TOY_WINDOW.id).expect("a provider id")
        }
    }

    /// A window streaming a future's minutes that reads none of its history:
    /// what Robinhood's was before it served one.
    struct ToyWindow;

    static TOY_WINDOW: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
        id: "toy-window",
        reads: &[(
            InstrumentClass::Future,
            DataProduct::Bars,
            products::Span::Live,
        )],
        permits: 2,
        ..taji_plugin::vendor::Facts::NONE
    };

    #[async_trait::async_trait]
    impl super::super::plugin::Source for ToyWindow {
        fn facts(&self) -> &'static taji_plugin::vendor::Facts {
            &TOY_WINDOW
        }

        fn seat(&self, _: &taji_plugin::Cx) -> Option<super::super::plugin::Seated> {
            Some(super::super::plugin::Seated {
                history: None,
                live: None,
                kept: true,
            })
        }

        async fn probe(&self, _: &taji_plugin::Cx) -> Option<super::super::plugin::Plan> {
            None
        }

        async fn read(
            &self,
            _: &taji_plugin::Cx,
            ask: &products::Unit,
        ) -> Result<serde_json::Value, taji_plugin::vendor::VendorError> {
            Err(taji_plugin::vendor::VendorError::NoSource(
                ask.product.wire().into(),
            ))
        }
    }

    /// A hub no provider of which streams bars, its clock running from `now`
    /// and Yahoo's history the `bars`, each out `late` seconds after it closed,
    /// at -60 the one forming too.
    fn unstreamed_hub(
        now: i64,
        late: i64,
        bars: Vec<i64>,
    ) -> (Arc<Hub>, tempfile::TempDir, Arc<Tape>) {
        let (tmp, store) = store();
        let hub = Hub::sourced(
            Vec::new(),
            super::super::Vendors::builtin().seat().0,
            tokio::runtime::Handle::current(),
            store,
        );
        let tape = Tape::with_days(bars, [bar_start(T0, Timeframe::Daily) - DAY]);
        let _ = tape.late.set((Arc::downgrade(&hub), late));
        hub.seat(taji_yahoo::provider(), tape.clone());
        super::super::lock(&hub.wanted).push(taji_yahoo::provider());
        hub.clock_at(now);
        (hub, tmp, tape)
    }

    fn btc(timeframe: Timeframe) -> SeriesAsk {
        SeriesAsk {
            symbol: "crypto:BTC/USD".parse().expect("an item"),
            timeframe,
            adjustment: None,
            session: EquitySession::Regular,
            from: T0
                - if timeframe.is_intraday() {
                    3_600
                } else {
                    3 * DAY
                },
        }
    }

    /// With no key nothing streams a pair's bars: its chart gets each minute
    /// from the history as it closes, one read a minute, on every timeframe.
    #[tokio::test(start_paused = true)]
    async fn a_series_nothing_streams_gets_each_minute_as_it_closes() {
        for timeframe in [
            Timeframe::OneMinute,
            Timeframe::FiveMinute,
            Timeframe::Daily,
        ] {
            let (hub, _tmp, tape) = unstreamed_hub(T0 + 20, 0, minutes(T0 - 3_600, T0 + 600));
            let mut series = hub.series(&btc(timeframe), &Policy::default());
            let loaded = events_to(&hub, &mut series, T0 + 40).await;
            assert!(
                (loaded.iter()).any(|e| matches!(e, SeriesEvent::Refused(_))),
                "{timeframe:?}: no live side: {loaded:?}"
            );
            let reads = super::super::lock(&tape.spans).len();
            let seen = events_to(&hub, &mut series, T0 + 185).await;
            let new: Vec<i64> = (closes(&seen).into_iter()).filter(|t| *t >= T0).collect();
            assert_eq!(new, minutes(T0, T0 + 180), "{timeframe:?}");
            assert_eq!(super::super::lock(&tape.spans).len() - reads, 3);
        }
    }

    /// The minute a chart opened inside is sent whole once it closes, not left
    /// as it stood at the load, and the one after it as it stands.
    #[tokio::test(start_paused = true)]
    async fn the_minute_an_unstreamed_series_opened_inside_is_closed() {
        let (hub, _tmp, _tape) = unstreamed_hub(T0 + 20, -60, minutes(T0 - 3_600, T0 + 600));
        let mut series = hub.series(&btc(Timeframe::OneMinute), &Policy::default());
        events_to(&hub, &mut series, T0 + 40).await;
        let seen = events_to(&hub, &mut series, T0 + 65).await;
        assert_eq!(closes(&seen).last(), Some(&T0));
        assert!(
            (seen.iter()).any(|e| matches!(e, SeriesEvent::Forming(bar) if bar.time == T0 + 60)),
            "{seen:?}"
        );
    }

    /// A shut market's chart reads its tail until one answer ends past the
    /// close, though the session's last minutes traded nothing, then asks for
    /// nothing.
    #[tokio::test(start_paused = true)]
    async fn an_unstreamed_series_reads_nothing_more_while_its_market_is_shut() {
        let (friday, saturday) = (T0 + 3 * DAY, T0 + 4 * DAY);
        let (hub, _tmp, tape) = unstreamed_hub(saturday, 0, minutes(friday, friday + 600));
        let ask = SeriesAsk {
            from: friday,
            ..aapl_minutes()
        };
        let mut series = hub.series(&ask, &Policy::default());
        events_to(&hub, &mut series, saturday + 65).await;
        let reads = super::super::lock(&tape.spans).len();
        let seen = events_to(&hub, &mut series, saturday + 1_200).await;
        let spans = super::super::lock(&tape.spans);
        assert_eq!(spans.len(), reads, "{:?} {seen:?}", &spans[reads..]);
    }

    /// Every event through the half second after the hub's clock reads `at`.
    async fn events_to(hub: &Hub, series: &mut Series, at: i64) -> Vec<SeriesEvent> {
        let wait = hub.until(at) + Duration::from_millis(500);
        let mut end = std::pin::pin!(tokio::time::sleep(wait));
        let mut seen = Vec::new();
        while let Ok(event) = series.recv_or(end.as_mut()).await {
            seen.push(event);
        }
        seen
    }

    fn minutes(from: i64, to: i64) -> Vec<i64> {
        (from..to).step_by(60).collect()
    }

    /// A seam fill a late history answers short is asked again the second
    /// that provider holds through its end, with no live close: the stream
    /// lapsed and its re-open is refused meanwhile.
    #[tokio::test(start_paused = true)]
    async fn a_late_historys_seam_is_filled_once_it_holds_it_though_the_stream_lapsed() {
        let live = FakeStream::new();
        let (hub, _tmp, mut series, _, last, seam) =
            late_history_live_stream(&live, Timeframe::OneMinute, 600, true).await;
        assert_eq!(last, T0 - LATE - 60);
        // At T0 + 61 Yahoo's ceiling is T0 - 599: the minute from T0 - 600 is whole.
        assert_eq!(closes(&seam), [T0 - LATE, T0 - 600, T0], "{seam:?}");

        hub.data_off(vec![taji_robinhood::provider()]);
        let early = events_to(&hub, &mut series, held_at(T0 - 60) - 1).await;
        assert!(series.feed().is_none(), "{early:?}");
        assert_eq!(closes(&early), Vec::<i64>::new(), "asked early");
        let healed = events_to(&hub, &mut series, held_at(T0 - 60)).await;
        assert_eq!(closes(&healed), minutes(T0 - 540, T0), "{healed:?}");
        assert_eq!(gaps_of(&healed), [vec![]], "{healed:?}");
    }

    /// A hold re-opened after a lapse asks every gap again at its first
    /// close, the seam's too, and keeps each one's deadline: both fill once
    /// the late history holds them, with no later close.
    #[tokio::test(start_paused = true)]
    async fn a_reopened_hold_asks_a_late_historys_gaps_again_and_keeps_their_deadlines() {
        let live = FakeStream::new();
        let (hub, _tmp, mut series, _, _, _) =
            late_history_live_stream(&live, Timeframe::OneMinute, 600, true).await;
        let window = taji_robinhood::provider();
        hub.data_off(vec![window]);
        events_to(&hub, &mut series, T0 + 120).await;
        assert!(series.feed().is_none());
        hub.data_off(Vec::new());
        events_to(&hub, &mut series, T0 + 180).await;
        assert_eq!(series.feed().map(Feed::provider), Some(window));
        while live.asked().len() < 2 {
            tokio::task::yield_now().await;
        }

        tokio::time::advance(Duration::from_secs(121)).await;
        live.publish(mes_closed(T0 + 240));
        let reopened = until(&mut series, closed_at(T0 + 240)).await;
        // At T0 + 301 Yahoo holds through T0 - 300.
        assert_eq!(
            closes(&reopened),
            [minutes(T0 - 540, T0 - 300), vec![T0 + 240]].concat(),
            "{reopened:?}"
        );
        let lapse = (T0 + 60, T0 + 180);
        assert_eq!(
            gaps_of(&reopened).last(),
            Some(&vec![(T0 - 300, T0), lapse]),
            "{reopened:?}"
        );
        let seam = events_to(&hub, &mut series, held_at(T0 - 60)).await;
        assert_eq!(closes(&seam), minutes(T0 - 300, T0), "{seam:?}");
        assert_eq!(gaps_of(&seam), [vec![lapse]], "{seam:?}");
        let healed = events_to(&hub, &mut series, held_at(lapse.1 - 60)).await;
        assert_eq!(closes(&healed), minutes(lapse.0, lapse.1), "{healed:?}");
        assert_eq!(gaps_of(&healed), [vec![]], "{healed:?}");
    }

    /// A late history read alone, no member beside it: the minute starting
    /// before its ceiling is whole, so it is held and sent, and no gap.
    #[tokio::test(start_paused = true)]
    async fn a_late_history_alone_holds_the_minute_before_its_ceiling() {
        let yahoo = taji_yahoo::provider();
        let (_tmp, store) = store();
        let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store);
        let tape = Tape::of((T0 - 3_660..T0 + 1_800).step_by(60));
        let _ = tape.late.set((Arc::downgrade(&hub), 600));
        hub.seat(yahoo, tape);
        super::super::lock(&hub.wanted).push(yahoo);
        hub.clock_at(T0 + 61);
        let ask = SeriesAsk {
            symbol: format!("future:{MES}").parse().expect("an item"),
            timeframe: Timeframe::OneMinute,
            adjustment: None,
            session: EquitySession::Regular,
            from: T0 - 3_660,
        };
        let mut series = hub.series(&ask, &Policy::default());
        let seen = events_to(&hub, &mut series, T0 + 62).await;
        let Some(SeriesEvent::History { bars, gaps, .. }) = seen.first() else {
            panic!("no history first: {seen:?}");
        };
        assert_eq!(series.provider(), Some(yahoo));
        // Its ceiling is T0 - 599: the minute from T0 - 600 closed 601 s ago.
        assert_eq!(bars.last().map(|bar| bar.time), Some(T0 - 600));
        assert_eq!(gaps, &[], "{seen:?}");
        assert_eq!(gaps_of(&seen), Vec::<Vec<_>>::new(), "{seen:?}");
        let id = series.minutes.dataset.clone().expect("its series");
        hub.store.settled().expect("landed");
        let held = hub.store.find_id(&id).expect("held").held().to_vec();
        assert_eq!(held.last().map(|span| span.1), Some(T0 - 540), "{held:?}");
    }

    /// The owner's 5m chart: the minutes a late history does not hold yet at
    /// the seam are a gap the series reports, the chart's status line, until
    /// they fill.
    #[tokio::test(start_paused = true)]
    async fn a_late_historys_unfilled_seam_is_reported_until_it_fills() {
        let live = FakeStream::new();
        let (hub, _tmp, mut series, _, last, seam) =
            late_history_live_stream(&live, Timeframe::FiveMinute, 600, true).await;
        // 10:15, the last 5m bar closed 600 s before 10:31; its minutes are asked again.
        assert_eq!(last, T0 - 960);
        assert_eq!(
            closes(&seam),
            [minutes(last, T0 - 540), vec![T0]].concat(),
            "{seam:?}"
        );
        let unfilled = [(T0 - 540, T0)];
        assert_eq!(gaps_of(&seam), [unfilled], "{seam:?}");
        assert_eq!(series.gaps(), unfilled);
        let healed = events_to(&hub, &mut series, held_at(T0 - 60)).await;
        assert_eq!(closes(&healed), minutes(T0 - 540, T0), "{healed:?}");
        assert_eq!(gaps_of(&healed), [vec![]], "{healed:?}");
    }

    /// A scroll read outlasting a late history's seam deadline, the stream
    /// lapsed: the seam is asked once the scroll lands, with no close. The
    /// chart opened at 10:01 ET scrolls back to the open, the vendor holding
    /// each minute: one read, none wider.
    #[tokio::test(start_paused = true)]
    async fn a_scroll_outlasting_the_deadline_with_the_stream_lapsed_still_fills() {
        let live = FakeStream::new();
        let ask = mes(Timeframe::OneMinute, T0 - 1_800);
        let (hub, _tmp, mut series, tape, _, _) = late_series(&live, &ask, 600, false).await;
        hub.data_off(vec![window(false)]);
        tape.pause_s.store(LATE.unsigned_abs(), Ordering::Relaxed);
        let scrolled = series.scroll(T0 - 3_660, |_, _, _| {}).await;
        tape.pause_s.store(0, Ordering::Relaxed);
        assert!(scrolled.is_ok(), "{scrolled:?}");
        assert_eq!(super::super::lock(&tape.spans).len(), 3, "one scroll read");
        let deadline = yahoo_holds(&hub, T0);
        assert!(hub.wall() > deadline, "the scroll ended at {}", hub.wall());
        let healed = events_to(&hub, &mut series, hub.wall() + 1).await;
        assert!(series.feed().is_none(), "{healed:?}");
        let seam = yahoo_held_at_seam(&hub);
        assert_eq!(closes(&healed), minutes(seam, T0), "{healed:?}");
        assert_eq!(gaps_of(&healed), [vec![]], "{healed:?}");
    }

    /// A history out 900 s after its bars close against a clip of 660, two
    /// hours of it, enough to judge it dense: what it does not hold at the
    /// deadline is asked again on a backoff, six asks at most, until every
    /// minute is in.
    #[tokio::test(start_paused = true)]
    async fn a_history_later_than_its_clip_is_asked_on_a_backoff_until_it_fills() {
        let live = FakeStream::new();
        let ask = mes(Timeframe::OneMinute, T0 - 7_260);
        let (hub, _tmp, mut series, tape, last, seam) = late_series(&live, &ask, 900, false).await;
        let asks = || {
            (super::super::lock(&tape.spans).iter())
                .filter(|(from, to, _)| *from < T0 && *to > last + 60)
                .count()
        };
        let first = asks();
        let healed = events_to(&hub, &mut series, T0 + 1_800).await;
        let mut got = [closes(&seam), closes(&healed)].concat();
        got.sort_unstable();
        got.dedup();
        assert_eq!(got, minutes(last + 60, T0 + 60), "{seam:?} {healed:?}");
        assert_eq!(gaps_of(&healed).last(), Some(&vec![]), "{healed:?}");
        assert!(asks() - first <= 6, "{} asks", asks() - first);
    }

    /// A seam's ask at its deadline rate limited part way: the rest is asked
    /// once the vendor's `rest_after` has passed, not on the backoff before.
    #[tokio::test(start_paused = true)]
    async fn a_rate_limited_ask_at_the_deadline_is_asked_again_after_its_rest() {
        let live = FakeStream::new();
        let (hub, _tmp, mut series, tape, _, _) =
            late_history_live_stream(&live, Timeframe::OneMinute, 600, false).await;
        *super::super::lock(&tape.limited) = Some((T0 - 300, 300_000));
        let deadline = yahoo_holds(&hub, T0);
        let limited = events_to(&hub, &mut series, deadline).await;
        assert_eq!(closes(&limited), minutes(T0 - 300, T0), "{limited:?}");
        let rest = (yahoo_held_at_seam(&hub), T0 - 300);
        assert_eq!(gaps_of(&limited), [vec![rest]], "{limited:?}");
        let asked = super::super::lock(&tape.spans).len();
        let resting = events_to(&hub, &mut series, deadline + 299).await;
        let spans = super::super::lock(&tape.spans).len();
        assert_eq!(spans, asked, "asked while resting: {resting:?}");
        let healed = events_to(&hub, &mut series, deadline + 300).await;
        assert_eq!(closes(&healed), minutes(rest.0, rest.1), "{healed:?}");
        assert_eq!(gaps_of(&healed), [vec![]], "{healed:?}");
    }

    /// A history whose vendor rate limited a hole in it at load, its stream
    /// lapsing before a first close: the hole is reported and asked on the
    /// hub's clock once the vendor's rest is over.
    #[tokio::test(start_paused = true)]
    async fn a_lapse_before_the_first_close_still_reports_and_fills() {
        let live = FakeStream::new();
        let (hub, _tmp, tape) = late_history(&live, 600, T0 - 3_660, true);
        let ask = mes(Timeframe::OneMinute, T0 - 3_660);
        let stored = hub.series(&ask, &Policy::default());
        let hole = (T0 - 2_400, T0 - 1_800);
        let policy = Policy::default();
        for (from, to) in [(ask.from, hole.0), (hole.1, T0 - LATE)] {
            let read = stored.read(Timeframe::OneMinute, from, to, &policy).await;
            assert!(read.is_ok(), "{from}");
        }
        hub.store.settled().expect("landed");
        *super::super::lock(&tape.limited) = Some((hole.1 - 60, 120_000));
        let mut series = hub.series(&ask, &Policy::default());
        let first = next(&mut series).await;
        let SeriesEvent::History { gaps, .. } = first else {
            panic!("no history first: {first:?}");
        };
        let hole = (hole.0, hole.1 - 60);
        assert_eq!(gaps, [hole]);
        hub.data_off(vec![taji_robinhood::provider()]);
        let asked = super::super::lock(&tape.spans).len();
        let resting = events_to(&hub, &mut series, T0 + 119).await;
        assert_eq!(super::super::lock(&tape.spans).len(), asked, "{resting:?}");
        let healed = events_to(&hub, &mut series, T0 + 120).await;
        assert!(series.feed().is_none(), "{healed:?}");
        assert_eq!(closes(&healed), minutes(hole.0, hole.1), "{healed:?}");
        assert_eq!(gaps_of(&healed), [vec![]], "{healed:?}");
    }

    /// A composed level's gap waits on the latest member answering inside
    /// it: on a future, Yahoo's lateness where it meets TradeStation's
    /// stretch, none past it.
    #[tokio::test]
    async fn a_composed_gap_waits_on_its_latest_member() {
        let hub = Hub::quiet(tokio::runtime::Handle::current());
        at(&hub, T0);
        let (yahoo, ts) = (taji_yahoo::provider(), taji_tradestation::provider());
        let segment = |provider, from_utc, to_utc| Segment {
            provider,
            from_utc,
            to_utc,
        };
        let mut series = hub.series(&mes(Timeframe::OneMinute, T0 - 3_660), &Policy::default());
        series.minutes = Level {
            held: vec![(T0 - 3_660, T0 - 360), (T0 - 240, T0 - 180), (T0 - 120, T0)],
            segments: vec![
                segment(yahoo, T0 - 3_660, T0 - 300),
                segment(ts, T0 - 300, T0),
            ],
            ..Level::new(Some(ts), Timeframe::OneMinute, T0 - 3_660)
        };
        let (met, past) = ((T0 - 360, T0 - 240), (T0 - 180, T0 - 120));
        assert_eq!(series.levels().1, [met, past]);
        let tf = Timeframe::OneMinute;
        assert_eq!(series.next_ask(met, tf), Some(yahoo_holds(&hub, met.1)));
        assert_eq!(series.next_ask(past, tf), Some(past.1 + 60));
        assert_eq!(series.due(), Some(past.1 + 60));
    }

    /// A daily future's series streaming off a window that serves no history
    /// of a future ([`ToyWindow`]): its seed minutes are read off Yahoo, which
    /// does.
    #[tokio::test(start_paused = true)]
    async fn a_daily_futures_series_seeds_off_its_history_provider_not_its_stream() {
        let live = FakeStream::new();
        let (hub, _tmp, _tape) = late_history(&live, 0, T0 - 3_660, false);
        let mut series = hub.series(&mes(Timeframe::Daily, T0 - 10 * DAY), &Policy::default());
        let SeriesEvent::History { minutes: seed, .. } = next(&mut series).await else {
            panic!("no history first");
        };
        assert_eq!(series.feed().map(Feed::provider), Some(window(false)));
        assert_eq!(times(&seed), minutes(T0 - 3_660, T0 - LATE));
        assert_eq!(series.minutes.provider, Some(taji_yahoo::provider()));
    }

    /// A stream whose plan's 1m depth stops short of the seed's session open
    /// is not pinned as the seed: the minutes are read off Yahoo.
    #[tokio::test(start_paused = true)]
    async fn a_stream_too_shallow_for_the_seed_is_not_pinned_as_it() {
        let live = FakeStream::new();
        let (hub, _tmp, _tape) = late_history(&live, 0, T0 - 3_660, true);
        let bars = crate::hub::grants::ClassGrant {
            products: [(DataProduct::Bars, Access::Realtime)].into(),
            depth: Some(taji_brokerage::data_request::Depth::Since(T0 - 600)),
            ..Default::default()
        };
        hub.seat_grants(window(true), [(InstrumentClass::Future, Some(bars))].into());
        let mut series = hub.series(&mes(Timeframe::Daily, T0 - 10 * DAY), &Policy::default());
        let SeriesEvent::History { minutes: seed, .. } = next(&mut series).await else {
            panic!("no history first");
        };
        assert_eq!(series.feed().map(Feed::provider), Some(window(true)));
        assert_eq!(series.minutes.provider, Some(taji_yahoo::provider()));
        assert_eq!(times(&seed), minutes(T0 - 3_660, T0 - LATE));
    }

    /// AAPL's 1m series off TradeStation, which clips none of its bars,
    /// reading `tape` on a clock running with tokio's from `T0`, its history
    /// in with no gap and its hold subscribed.
    async fn unclipped(tape: &Arc<Tape>) -> (Arc<Hub>, tempfile::TempDir, Arc<FakeStream>, Series) {
        let vendor = FakeStream::new();
        let (hub, tmp) = rig(taji_tradestation::provider(), vendor.clone(), tape);
        hub.clock_at(T0);
        let mut series = hub.series(&aapl_minutes(), &Policy::default());
        let first = next(&mut series).await;
        assert!(
            matches!(&first, SeriesEvent::History { gaps, .. } if gaps.is_empty()),
            "{first:?}"
        );
        subscribed(&vendor).await;
        (hub, tmp, vendor, series)
    }

    /// The stream closes `T0`, `T0 + 60` and `T0 + 300` with no break: its
    /// span vouches the three minutes it skipped. The events through the last.
    async fn skips(hub: &Hub, vendor: &FakeStream, series: &mut Series) -> Vec<SeriesEvent> {
        let mut seen = Vec::new();
        for close in [T0, T0 + 60, T0 + 300] {
            tokio::time::advance(hub.until(close + 61)).await;
            vendor.publish(FakeStream::closed_bar(close, 1.0));
            seen.extend(until(series, closed_at(close)).await);
        }
        seen
    }

    /// The vendor reads of `[from, to)` `tape` answered.
    fn asked(tape: &Tape, (from, to): (i64, i64)) -> usize {
        (super::super::lock(&tape.spans).iter())
            .filter(|(start, end, _)| *start < to && from < *end)
            .count()
    }

    /// A dense stream that skipped minutes with no break: the run is a gap,
    /// asked once, the vendor's bars its fill.
    #[tokio::test(start_paused = true)]
    async fn a_stream_skipping_minutes_with_no_break_is_one_gap_until_filled() {
        let tape = Tape::of(hour());
        let (hub, _tmp, vendor, mut series) = unclipped(&tape).await;
        let seen = skips(&hub, &vendor, &mut series).await;
        let hole = (T0 + 120, T0 + 300);
        assert_eq!(gaps_of(&seen), [vec![hole], vec![]], "{seen:?}");
        assert_eq!(closes(&seen), minutes(T0, T0 + 360), "{seen:?}");
        assert_eq!(asked(&tape, hole), 1);
    }

    /// A halt: the vendor answers the skipped run empty once it holds all
    /// before its end. That is its answer: no gap, never asked again.
    #[tokio::test(start_paused = true)]
    async fn a_run_the_vendor_answers_empty_is_asked_once_and_no_gap() {
        let hole = (T0 + 120, T0 + 300);
        let tape = Tape::of(hour().filter(|t| !(hole.0..hole.1).contains(t)));
        let (hub, _tmp, vendor, mut series) = unclipped(&tape).await;
        let seen = skips(&hub, &vendor, &mut series).await;
        assert_eq!(gaps_of(&seen), [vec![hole], vec![]], "{seen:?}");
        assert_eq!(asked(&tape, hole), 1);
        let later = events_to(&hub, &mut series, hub.wall() + 7_200).await;
        assert_eq!(asked(&tape, hole), 1, "{later:?}");
        assert_eq!(gaps_of(&later), Vec::<Vec<_>>::new(), "{later:?}");
    }

    /// A hole one hub stored as held, its vendor silent then: the next hub on
    /// that store finds it in the bars it shows, reports it and fills it.
    #[tokio::test(start_paused = true)]
    async fn a_hole_stored_as_held_is_found_and_filled_by_the_next_hub() {
        let ts = taji_tradestation::provider();
        let hole = (T0 - 1_800, T0 - 1_620);
        let holed = Tape::of(hour().filter(|t| !(hole.0..hole.1).contains(t)));
        let (first, tmp) = rig(ts, FakeStream::new(), &holed);
        first.clock_at(T0);
        let read = (first.series(&aapl_minutes(), &Policy::default()))
            .read(Timeframe::OneMinute, T0 - 3_600, T0, &Policy::default())
            .await;
        assert!(read.is_ok(), "the first hub's read");
        first.store.settled().expect("landed");
        drop(first);

        let tape = Tape::of(hour());
        let vendor: Arc<dyn LiveStream> = FakeStream::new();
        let store = super::super::store::Store::new(tmp.path().join("store"));
        let hub = Hub::stored(vec![(ts, vendor)], tokio::runtime::Handle::current(), store);
        hub.seat(ts, tape.clone());
        hub.clock_at(T0);
        let mut series = hub.series(&aapl_minutes(), &Policy::default());
        let first = next(&mut series).await;
        let SeriesEvent::History { gaps, .. } = &first else {
            panic!("no history first: {first:?}");
        };
        assert_eq!(gaps, &[hole]);
        assert_eq!(
            asked(&tape, (T0 - 3_600, T0)),
            0,
            "the store answered the load"
        );
        let healed = events_to(&hub, &mut series, T0 + 1).await;
        assert_eq!(closes(&healed), minutes(hole.0, hole.1), "{healed:?}");
        assert_eq!(gaps_of(&healed), [vec![]], "{healed:?}");
        assert_eq!(asked(&tape, hole), 1);
    }

    /// A hole stored as held that a scroll-back brings in is judged: the
    /// scrolled bars count as shown.
    #[tokio::test(start_paused = true)]
    async fn a_hole_a_scroll_back_brings_in_is_found() {
        let ts = taji_tradestation::provider();
        let hole = (T0 - 3_000, T0 - 2_820);
        let holed = Tape::of(hour().filter(|t| !(hole.0..hole.1).contains(t)));
        let (hub, _tmp) = rig(ts, FakeStream::new(), &holed);
        hub.clock_at(T0);
        let read = (hub.series(&aapl_minutes(), &Policy::default()))
            .read(Timeframe::OneMinute, T0 - 3_600, T0, &Policy::default())
            .await;
        assert!(read.is_ok(), "the store's read");
        let ask = SeriesAsk {
            from: T0 - 1_800,
            ..aapl_minutes()
        };
        let mut series = hub.series(&ask, &Policy::default());
        let first = next(&mut series).await;
        assert!(matches!(first, SeriesEvent::History { .. }), "{first:?}");
        let scrolled = series.scroll(T0 - 3_600, |_, _, _| {}).await;
        assert!(scrolled.is_ok(), "{scrolled:?}");
        assert_eq!(series.gaps(), [hole]);
    }

    /// The start a [`Folds`] tape lacks: 11:00 ET of its Friday's hours, the
    /// second of their 2h bar.
    const HOLE: usize = 39;

    /// A dense tape at the size a series' bars come from.
    struct Folds {
        provider: ProviderId,
        ask: SeriesAsk,
        tier: Timeframe,
        starts: Vec<i64>,
    }

    impl Folds {
        /// `symbol` at `tf` in `session` from `from`, its tape every `tier` bar
        /// its calendar expects by `T0`.
        fn of(
            provider: ProviderId,
            symbol: &str,
            (tf, tier): (&str, &str),
            (session, from): (EquitySession, i64),
        ) -> Self {
            let word = |word| Timeframe::from_word(word).expect("a timeframe");
            let ask = SeriesAsk {
                symbol: symbol.parse().expect("an item"),
                timeframe: word(tf),
                adjustment: None,
                session,
                from,
            };
            let key = ask.symbol.key();
            let on = (key.as_str(), ask.symbol.class().expect("a class"), session);
            let starts = coverage::expected(on, word(tier), from, T0);
            Self {
                provider,
                tier: word(tier),
                starts: (starts.into_iter())
                    .filter(|&(_, end)| end <= T0)
                    .map(|(start, _)| start)
                    .collect(),
                ask,
            }
        }

        /// AAPL's extended hours from Wednesday 2026-09-09 04:00 ET off Alpaca,
        /// which serves them at 1h.
        fn hours(tf: &str) -> Self {
            let from = T0 - 6 * 3_600 - 31 * 60 - 6 * DAY;
            let on = (EquitySession::Extended, from);
            Self::of(taji_alpaca::provider(), "equity:AAPL", (tf, "1h"), on)
        }

        /// 1h bars, then bars folded as they are read: 2h's from 1h, a week's
        /// from its days, a future's RTH hour from its tape's 5m.
        fn all() -> [Self; 4] {
            let regular = |from| (EquitySession::Regular, from);
            let midnight = T0 - T0.rem_euclid(DAY);
            [
                Self::hours("1h"),
                Self::hours("2h"),
                Self::of(
                    taji_alpaca::provider(),
                    "equity:AAPL",
                    ("W", "D"),
                    regular(midnight - 140 * DAY),
                ),
                Self::of(
                    taji_tradestation::provider(),
                    "future:ESZ26",
                    ("1h", "5m"),
                    regular(T0 - 3_660 - DAY),
                ),
            ]
        }

        /// A tape of the starts `kept` keeps.
        fn tape(&self, kept: impl Fn(usize) -> bool) -> Arc<Tape> {
            let starts = (self.starts.iter().enumerate()).filter(|(i, _)| kept(*i));
            let starts = starts.map(|(_, &start)| start);
            if self.tier == Timeframe::Daily {
                Tape::with_days([], starts)
            } else {
                Tape::of(starts)
            }
        }

        /// The first history off a tape of the starts `kept` keeps: its bars
        /// and its gaps.
        async fn first(&self, kept: impl Fn(usize) -> bool) -> (Vec<i64>, Vec<(i64, i64)>) {
            let (hub, _tmp) = rig(self.provider, FakeStream::new(), &self.tape(kept));
            hub.clock_at(T0);
            let mut series = hub.series(&self.ask, &Policy::default());
            let first = next(&mut series).await;
            let SeriesEvent::History { bars, gaps, .. } = first else {
                panic!("no history first: {first:?}");
            };
            (times(&bars), gaps)
        }

        /// The start of the ask's bar that `t` falls in.
        fn bar(&self, t: i64) -> i64 {
            let (key, class) = (self.ask.symbol.key(), self.ask.symbol.class());
            let class = class.expect("a class");
            super::super::bar_start(&key, class, self.ask.session, t, self.ask.timeframe)
        }
    }

    /// The bar a dense tape lacks is a gap of the bars folded from it as it is
    /// of its own series, the short bar still served.
    #[tokio::test(start_paused = true)]
    async fn a_bar_missing_under_a_folded_one_is_its_series_gap() {
        for folds in Folds::all() {
            let tf = folds.ask.timeframe;
            assert!(folds.starts.len() >= 60, "{tf}: {}", folds.starts.len());
            let hole = folds.starts[HOLE];
            let (bars, gaps) = folds.first(|i| i != HOLE).await;
            assert_eq!(gaps, [(hole, hole + folds.tier.seconds())], "{tf}");
            let served = bars.contains(&folds.bar(hole));
            assert_eq!(served, tf != folds.tier, "{tf} {bars:?}");
        }
    }

    /// A thin tape's missing bars are quiet trading, folded or not.
    #[tokio::test(start_paused = true)]
    async fn a_thin_tapes_missing_bars_are_no_gap_folded_or_not() {
        for folds in Folds::all() {
            let (bars, gaps) = folds.first(|i| i % 3 == 0).await;
            assert!(!bars.is_empty(), "{}", folds.ask.timeframe);
            assert_eq!(gaps, [], "{}", folds.ask.timeframe);
        }
    }

    /// An hour missing under a 2h bar that a scroll-back brings in is found:
    /// the hours its bars fold from count as shown.
    #[tokio::test(start_paused = true)]
    async fn an_hour_missing_under_a_2h_bar_scrolled_to_is_found() {
        let folds = Folds::hours("2h");
        let hole = folds.starts[HOLE];
        let (hub, _tmp) = rig(
            folds.provider,
            FakeStream::new(),
            &folds.tape(|i| i != HOLE),
        );
        hub.clock_at(T0);
        let ask = SeriesAsk {
            from: folds.ask.from + 5 * DAY,
            ..folds.ask.clone()
        };
        let mut series = hub.series(&ask, &Policy::default());
        let first = next(&mut series).await;
        assert!(
            matches!(&first, SeriesEvent::History { gaps, .. } if gaps.is_empty()),
            "{first:?}"
        );
        let scrolled = series.scroll(folds.ask.from, |_, _, _| {}).await;
        assert!(scrolled.is_ok(), "{scrolled:?}");
        assert_eq!(series.gaps(), [(hole, hole + 3_600)]);
    }

    /// An hour stored as held without its bar: the next hub on that store asks
    /// it again and sends the 2h history with the bar it was short in whole.
    #[tokio::test(start_paused = true)]
    async fn an_hour_missing_under_a_2h_bar_is_asked_and_its_bar_sent_whole() {
        let folds = Folds::hours("2h");
        let hole = folds.starts[HOLE];
        let (first, tmp) = rig(
            folds.provider,
            FakeStream::new(),
            &folds.tape(|i| i != HOLE),
        );
        first.clock_at(T0);
        let read = (first.series(&folds.ask, &Policy::default()))
            .read(folds.ask.timeframe, folds.ask.from, T0, &Policy::default())
            .await;
        assert!(read.is_ok(), "the first hub's read");
        first.store.settled().expect("landed");
        drop(first);

        let vendor: Arc<dyn LiveStream> = FakeStream::new();
        let store = super::super::store::Store::new(tmp.path().join("store"));
        let hub = Hub::stored(
            vec![(folds.provider, vendor)],
            tokio::runtime::Handle::current(),
            store,
        );
        let tape = folds.tape(|_| true);
        hub.seat(folds.provider, tape.clone());
        hub.clock_at(T0);
        let mut series = hub.series(&folds.ask, &Policy::default());
        let mut sent = vec![next(&mut series).await];
        sent.extend(events_to(&hub, &mut series, T0 + 1).await);
        let histories: Vec<_> = (sent.iter())
            .filter_map(|event| match event {
                SeriesEvent::History { bars, gaps, .. } => {
                    let short = bars.iter().find(|bar| bar.time == folds.bar(hole));
                    Some((short.expect("the bar").volume, gaps.clone()))
                }
                _ => None,
            })
            .collect();
        let volume = |hours: i64| Decimal::from(1_000 * hours);
        let short = (volume(1), vec![(hole, hole + 3_600)]);
        assert_eq!(histories, [short, (volume(2), vec![])]);
        assert_eq!(asked(&tape, (hole, hole + 3_600)), 1);
    }

    /// Two re-dials within the delay: the spans meet, no minute vouched twice.
    #[test]
    fn redials_within_the_delay_union_with_no_minute_twice() {
        let mut spans = Spans::new(60);
        spans.open_at(T0);
        assert!(spans.closed(T0));
        spans.closed(T0 + 60);
        spans.open_at(T0 + 961 - 900);
        spans.open_at(T0 + 930 - 900);
        spans.closed(T0 + 120);
        assert_eq!(spans.all(), [(T0, T0 + 120), (T0 + 120, T0 + 180)]);
    }

    /// A thin name's quiet minutes between its last print and the stream are
    /// vouched by one fill, and a quiet stretch inside the stream is no gap.
    #[tokio::test]
    async fn a_thin_names_quiet_minutes_are_no_gap_after_one_fill() {
        let vendor = FakeStream::new();
        let tape = Tape::of([T0 - 3_000, T0, T0 + 600]);
        let (hub, _tmp) = rig(taji_tradestation::provider(), vendor.clone(), &tape);
        let mut series = opened(&hub, T0).await;
        subscribed(&vendor).await;
        at(&hub, T0 + 61);
        vendor.publish(FakeStream::closed_bar(T0, 1.0));
        let first = until(&mut series, closed_at(T0)).await;
        at(&hub, T0 + 661);
        vendor.publish(FakeStream::closed_bar(T0 + 600, 1.0));
        let later = until(&mut series, closed_at(T0 + 600)).await;
        let events = [first, later].concat();
        assert_eq!(gaps_of(&events), Vec::<Vec<_>>::new(), "{events:?}");
        assert_eq!(closes(&events), [T0, T0 + 600]);
    }

    /// A series with history off TradeStation, whose stream, off `stream`, has
    /// closed `T0` and `T0 + 60`: its events from the last close, and it.
    async fn streamed(stream: ProviderId) -> (Vec<SeriesEvent>, Series, tempfile::TempDir) {
        let vendor = FakeStream::new();
        let tape = Tape::of(hour());
        let (hub, tmp) = rig(taji_tradestation::provider(), vendor.clone(), &tape);
        let mut series = opened(&hub, T0).await;
        live_at_t0(&hub, &vendor, &mut series).await;
        // The rig's one client streams too: the hold is named as `stream`'s.
        series.stream = Some(stream);
        at(&hub, T0 + 121);
        vendor.publish(FakeStream::closed_bar(T0 + 60, 1.0));
        let mut seen = until(&mut series, closed_at(T0 + 60)).await;
        seen.push(next(&mut series).await);
        (seen, series, tmp)
    }

    /// The stream's span names its provider after the history's; off the
    /// history's own provider it is the one segment.
    #[tokio::test(start_paused = true)]
    async fn a_stream_is_named_after_the_history_it_continues() {
        let (ts, schwab) = (taji_tradestation::provider(), taji_schwab::provider());
        let segment = |provider, from_utc, to_utc| Segment {
            provider,
            from_utc,
            to_utc,
        };
        let from = T0 - 3_600;
        let (seen, series, _tmp) = streamed(schwab).await;
        let two = [segment(ts, from, T0), segment(schwab, T0, T0 + 120)];
        assert_eq!(series.segments(), two);
        assert!(matches!(seen.last(), Some(SeriesEvent::Segments(s)) if *s == two));
        let (_, series, _tmp) = streamed(ts).await;
        assert_eq!(series.segments(), [segment(ts, from, T0 + 120)]);
    }

    /// A provider's segments either side of a close are one.
    #[test]
    fn a_providers_segments_across_a_close_are_one() {
        let segment = |provider, from_utc, to_utc| Segment {
            provider,
            from_utc,
            to_utc,
        };
        let (ts, alpaca) = (taji_tradestation::provider(), taji_alpaca::provider());
        assert_eq!(
            super::joined(
                &[segment(ts, 0, 10)],
                &[segment(ts, 20, 30), segment(alpaca, 30, 40)]
            ),
            [segment(ts, 0, 30), segment(alpaca, 30, 40)]
        );
    }

    /// A vendor of AAPL's 1 s, 1m and D bars, seated on a [`Tape`], with no
    /// first-paint size of its own, as Massive, the first 1 s provider.
    struct SecondsVendor;

    static SECONDS_CAP: taji_brokerage::data_request::ProviderCap =
        taji_brokerage::data_request::ProviderCap {
            classes: &[InstrumentClass::Equity],
            intervals: &[Interval::OneSecond, Interval::OneMinute, Interval::Daily],
            first: &[],
            narrowed: &[],
            depth: &[],
            adjustments: &[Adjustment::Raw, Adjustment::Split],
            volumeless: &[],
            cost: taji_brokerage::data_request::CostClass::Free,
            rate_per_min: 0,
            native: &[],
            clip_s: &[],
            basisless: false,
            forms_day: false,
        };

    static SECONDS_FACTS: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
        id: "seconds-vendor",
        seat: taji_plugin::vendor::Seat::Keyless,
        reads: &[(
            InstrumentClass::Equity,
            DataProduct::Bars,
            products::Span::History,
        )],
        bars_cap: Some(&SECONDS_CAP),
        permits: 40,
        ..taji_plugin::vendor::Facts::NONE
    };

    #[async_trait::async_trait]
    impl taji_plugin::vendor::Source for SecondsVendor {
        fn facts(&self) -> &'static taji_plugin::vendor::Facts {
            &SECONDS_FACTS
        }

        fn seat(&self, _: &taji_plugin::Cx) -> Option<taji_plugin::vendor::Seated> {
            None
        }

        async fn probe(&self, _: &taji_plugin::Cx) -> Option<super::super::plugin::Plan> {
            None
        }

        async fn read(
            &self,
            _: &taji_plugin::Cx,
            _: &products::Unit,
        ) -> Result<serde_json::Value, taji_plugin::vendor::VendorError> {
            Ok(serde_json::Value::Null)
        }
    }

    /// What one read cost: each vendor read's bars, and the bars it sent.
    #[derive(Debug)]
    struct Cost {
        reads: Vec<usize>,
        sent: usize,
    }

    fn cost(tape: &Tape, sent: usize) -> Cost {
        let spans = std::mem::take(&mut *super::super::lock(&tape.spans));
        Cost {
            reads: spans.iter().map(|(_, _, bars)| *bars).collect(),
            sent,
        }
    }

    /// `tf`'s first paint of 1,000 bars at `T0` off [`SecondsVendor`] over
    /// `tape`, then a day's scroll-back past it: what each cost.
    async fn paint_and_scroll(tf: &str, tape: &Arc<Tape>) -> (Cost, Cost) {
        let (_tmp, store) = store();
        let vendor = ProviderId::register(SECONDS_FACTS.id).expect("a provider id");
        let hub = Hub::sourced(
            vec![(vendor, FakeStream::new() as Arc<dyn LiveStream>)],
            vec![Arc::new(SecondsVendor)],
            tokio::runtime::Handle::current(),
            store,
        );
        hub.seat(vendor, tape.clone());
        at(&hub, T0);
        let (timeframe, session) = (
            Timeframe::from_word(tf).expect("a timeframe"),
            EquitySession::Regular,
        );
        let ask = SeriesAsk {
            symbol: "equity:AAPL".parse().expect("an item"),
            timeframe,
            adjustment: None,
            session,
            from: super::super::tail_start(
                "AAPL",
                InstrumentClass::Equity,
                timeframe,
                session,
                1_000,
                T0,
            ),
        };
        let mut series = hub.series(&ask, &Policy::default());
        let bars = match next(&mut series).await {
            SeriesEvent::History { bars, .. } => bars,
            other => panic!("{tf}: {other:?}"),
        };
        hub.store.settled().expect("landed");
        let paint = cost(tape, bars.len());
        let mut sent = 0;
        let (last, _) = series
            .scroll(series.start() - DAY, |bars, _, _| sent += bars.len())
            .await
            .expect("a day back");
        hub.store.settled().expect("landed");
        (paint, cost(tape, sent + last.len()))
    }

    /// A 1 s and a 5 s chart cost what a 1m one does in bars of their tier: a
    /// first paint of 1,000 bars is one read of 1,000 base bars each (5,000
    /// seconds folded at 5 s), and a day's scroll-back re-reads at most the
    /// 1,440 bars a minute's day holds per vendor read past what it sends.
    #[tokio::test]
    async fn a_seconds_chart_costs_a_minute_charts_bars() {
        /// The vendor's facts leave the process's table with the test.
        struct Retract;
        impl Drop for Retract {
            fn drop(&mut self) {
                let _ = super::super::plugin::swap(&[SECONDS_FACTS.id], &[]);
            }
        }
        let _table = super::super::plugin::TABLE.write().await;
        let _retract = Retract;
        let regular = |t: &i64| {
            super::super::chart_session("AAPL", InstrumentClass::Equity, EquitySession::Regular, *t)
                .is_some()
        };
        let seconds = Tape::of((T0 - 7 * DAY..T0).filter(regular));
        let minutes = Tape::of((T0 - 21 * DAY..T0).step_by(60).filter(regular));
        for (tf, tape, base) in [
            ("1s", &seconds, 1),
            ("5s", &seconds, 5),
            ("1m", &minutes, 1),
        ] {
            let (paint, scroll) = paint_and_scroll(tf, tape).await;
            assert_eq!(paint.reads, [1_000 * base], "{tf}");
            assert_eq!(paint.sent, 1_000, "{tf}");
            let reads = scroll.reads.len();
            assert!(
                (1..=1 + CLOSED_MARKET_DAYS as usize).contains(&reads),
                "{tf}: {scroll:?}"
            );
            let read: usize = scroll.reads.iter().sum();
            assert!(
                read <= base * scroll.sent + reads * 1_440,
                "{tf}: {scroll:?}"
            );
        }
    }

    static DOWN_FACTS: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
        id: "down-live-vendor",
        reads: &[
            (
                InstrumentClass::Equity,
                DataProduct::Bars,
                products::Span::History,
            ),
            (
                InstrumentClass::Equity,
                DataProduct::Bars,
                products::Span::Live,
            ),
        ],
        ..SECONDS_FACTS
    };

    /// A vendor of AAPL's bars down while `down` holds, as a window not yet up.
    struct DownVendor(Arc<AtomicBool>);

    #[async_trait::async_trait]
    impl taji_plugin::vendor::Source for DownVendor {
        fn facts(&self) -> &'static taji_plugin::vendor::Facts {
            &DOWN_FACTS
        }

        fn seat(&self, _: &taji_plugin::Cx) -> Option<taji_plugin::vendor::Seated> {
            None
        }

        async fn probe(&self, _: &taji_plugin::Cx) -> Option<super::super::plugin::Plan> {
            None
        }

        async fn read(
            &self,
            _: &taji_plugin::Cx,
            _: &products::Unit,
        ) -> Result<serde_json::Value, taji_plugin::vendor::VendorError> {
            Ok(serde_json::Value::Null)
        }

        fn down(&self) -> Option<taji_plugin::vendor::Downed> {
            self.0
                .load(Ordering::Relaxed)
                .then(|| taji_plugin::vendor::Downed {
                    state: taji_plugin::vendor::DownState::Starting,
                    reason: "the window is starting".into(),
                })
        }
    }

    /// A live series first opened while its only live provider is down
    /// streams off it once it is up, within [`RETRY_CAP`].
    #[tokio::test(start_paused = true)]
    async fn a_series_opened_while_its_provider_is_down_streams_once_it_is_up() {
        struct Retract;
        impl Drop for Retract {
            fn drop(&mut self) {
                let _ = super::super::plugin::swap(&[DOWN_FACTS.id], &[]);
            }
        }
        let _table = super::super::plugin::TABLE.write().await;
        let _retract = Retract;
        let (_tmp, store) = store();
        let down = Arc::new(AtomicBool::new(true));
        let vendor = FakeStream::new();
        let provider = ProviderId::register(DOWN_FACTS.id).expect("a provider id");
        let hub = Hub::sourced(
            vec![(provider, vendor.clone() as Arc<dyn LiveStream>)],
            vec![Arc::new(DownVendor(down.clone()))],
            tokio::runtime::Handle::current(),
            store,
        );
        // The history is the store's, as Yahoo's is in the window's case: the down vendor's is refused.
        crate::hub::fake::stored_minutes(&hub.store, "AAPL", &hour().collect::<Vec<_>>());
        at(&hub, T0);
        let ask = SeriesAsk {
            symbol: "equity:AAPL".parse().expect("an item"),
            timeframe: Timeframe::OneMinute,
            adjustment: None,
            session: EquitySession::Regular,
            from: T0 - 3_600,
        };
        let mut series = hub.series(&ask, &Policy::default());
        let loaded = until(&mut series, |e| matches!(e, SeriesEvent::Refused(_))).await;
        assert!(series.feed().is_none(), "{loaded:?}");
        assert!(!hub.down(InstrumentClass::Equity).is_empty());

        down.store(false, Ordering::Relaxed);
        let up = tokio::time::Instant::now();
        while vendor.asked().is_empty() {
            assert!(up.elapsed() <= RETRY_CAP, "never re-opened");
            let _ = tokio::time::timeout(Duration::from_millis(50), series.recv()).await;
        }
        at(&hub, T0 + 61);
        vendor.publish(FakeStream::closed_bar(T0, 1.0));
        until(&mut series, closed_at(T0)).await;
    }

    static EXTENDED_FACTS: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
        id: "extended-history-vendor",
        sessions: &[(
            InstrumentClass::Equity,
            EquitySession::Extended,
            &[DataProduct::Bars],
        )],
        ..SECONDS_FACTS
    };

    static H24_LIVE_FACTS: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
        id: "h24-live-vendor",
        reads: &[(
            InstrumentClass::Equity,
            DataProduct::Bars,
            products::Span::Live,
        )],
        sessions: &[
            (
                InstrumentClass::Equity,
                EquitySession::Extended,
                &[DataProduct::Bars],
            ),
            (
                InstrumentClass::Equity,
                EquitySession::H24,
                &[DataProduct::Bars],
            ),
        ],
        overnight_live: true,
        ..SECONDS_FACTS
    };

    /// A vendor of `facts`' reads, all off its seat.
    struct FactsVendor(&'static taji_plugin::vendor::Facts);

    #[async_trait::async_trait]
    impl taji_plugin::vendor::Source for FactsVendor {
        fn facts(&self) -> &'static taji_plugin::vendor::Facts {
            self.0
        }

        fn seat(&self, _: &taji_plugin::Cx) -> Option<taji_plugin::vendor::Seated> {
            None
        }

        async fn probe(&self, _: &taji_plugin::Cx) -> Option<super::super::plugin::Plan> {
            None
        }

        async fn read(
            &self,
            _: &taji_plugin::Cx,
            _: &products::Unit,
        ) -> Result<serde_json::Value, taji_plugin::vendor::VendorError> {
            Ok(serde_json::Value::Null)
        }
    }

    /// The vendors of [`EXTENDED_FACTS`] and [`H24_LIVE_FACTS`] retracted on drop.
    struct Retract;
    impl Drop for Retract {
        fn drop(&mut self) {
            let ids = [EXTENDED_FACTS.id, H24_LIVE_FACTS.id];
            let _ = super::super::plugin::swap(&ids, &[]);
        }
    }

    /// Tuesday 2026-11-03 16:00 and 20:00 ET; Wednesday 04:00 and 10:00 ET.
    const CLOSE: i64 = 1_793_739_600;
    const NIGHT: i64 = 1_793_754_000;
    const MORNING: i64 = 1_793_782_800;
    const NOW: i64 = 1_793_804_400;

    /// A hub at [`NOW`] on an empty store whose one history provider serves
    /// `extended` alone (as every keyless one does) off `tape`, and whose
    /// one live provider streams `24h` off `live`; with AAPL's `24h` 1m
    /// series from [`CLOSE`], its history sent with the night a gap, its
    /// last bar `last`, its stream off the live provider.
    async fn h24_on_extended(
        tape: Arc<Tape>,
        live: &Arc<FakeStream>,
        last: i64,
    ) -> (Retract, tempfile::TempDir, Arc<Hub>, Series) {
        let retract = Retract;
        let (tmp, store) = store();
        let history = ProviderId::register(EXTENDED_FACTS.id).expect("a provider id");
        let streams = ProviderId::register(H24_LIVE_FACTS.id).expect("a provider id");
        let hub = Hub::sourced(
            vec![(streams, live.clone() as Arc<dyn LiveStream>)],
            vec![
                Arc::new(FactsVendor(&EXTENDED_FACTS)),
                Arc::new(FactsVendor(&H24_LIVE_FACTS)),
            ],
            tokio::runtime::Handle::current(),
            store,
        );
        hub.seat(history, tape);
        super::super::lock(&hub.wanted).push(history);
        at(&hub, NOW);
        let ask = SeriesAsk {
            symbol: "equity:AAPL".parse().expect("an item"),
            timeframe: Timeframe::OneMinute,
            adjustment: None,
            session: EquitySession::H24,
            from: CLOSE,
        };
        let mut series = hub.series(&ask, &Policy::default());
        let (bars, gaps) = match next(&mut series).await {
            SeriesEvent::History { bars, gaps, .. } => (bars, gaps),
            other => panic!("{other:?}"),
        };
        assert_eq!(bars.first().map(|bar| bar.time), Some(CLOSE));
        assert_eq!(bars.last().map(|bar| bar.time), Some(last));
        assert!(
            gaps.iter()
                .any(|&(from, to)| from <= NIGHT && MORNING <= to),
            "{gaps:?}"
        );
        assert_eq!(series.feed().map(Feed::provider), Some(streams));
        subscribed(live).await;
        (retract, tmp, hub, series)
    }

    /// [`h24_on_extended`]'s tape: the evening's minutes and the morning's
    /// to [`NOW`].
    fn evening_and_morning() -> Arc<Tape> {
        Tape::of((CLOSE..NIGHT).step_by(60).chain((MORNING..NOW).step_by(60)))
    }

    /// A `24h` equity series on an empty store, whose one history provider
    /// serves `extended` alone, sends that history with the night a gap, and
    /// streams off its `24h` live provider.
    #[tokio::test]
    async fn a_24h_series_with_no_24h_history_sends_its_extended_hours_and_streams() {
        let _table = super::super::plugin::TABLE.write().await;
        let live = FakeStream::new();
        let tape = evening_and_morning();
        let (_retract, _tmp, hub, mut series) = h24_on_extended(tape, &live, NOW - 60).await;
        at(&hub, NOW + 61);
        live.publish(FakeStream::closed_bar(NOW, 1.0));
        until(&mut series, closed_at(NOW)).await;
    }

    /// The same series whose stream opens a minute after its history ends
    /// (the last minute not out when the history was read): the minute
    /// between them is filled off the `extended` provider at the first close.
    #[tokio::test]
    async fn a_24h_series_with_no_24h_history_fills_its_stream_gap_from_extended_hours() {
        let _table = super::super::plugin::TABLE.write().await;
        let live = FakeStream::new();
        let tape = evening_and_morning();
        tape.out_before.store(NOW - 60, Ordering::Relaxed);
        let (_retract, _tmp, hub, mut series) =
            h24_on_extended(tape.clone(), &live, NOW - 120).await;
        tape.out_before.store(i64::MAX, Ordering::Relaxed);
        at(&hub, NOW + 61);
        live.publish(FakeStream::closed_bar(NOW, 1.0));
        let filled = until(&mut series, closed_at(NOW)).await;
        assert_eq!(gaps_of(&filled), Vec::<Vec<_>>::new(), "{filled:?}");
        assert_eq!(closes(&filled), [NOW - 60, NOW], "{filled:?}");
    }
}
