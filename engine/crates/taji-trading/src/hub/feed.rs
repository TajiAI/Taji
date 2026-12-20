//! One vendor upstream per (symbol, timeframe), fanned out to every consumer.
//!
//! The pure decision is [`relay_step`]; [`bar_relay`] is a thin IO driver over
//! it. Neither names a vendor: both take the neutral
//! [`LiveStream`](taji_brokerage::traits::LiveStream) seam, which is what lets
//! the provider change without touching this file.
//!
//! One `broadcast::Sender<FeedEvent>` is the fan-out, every consumer being in
//! process; `Lapsed` is an arm of the item type, so one send reaches every
//! subscriber; a forming frame is forwarded, as the window and the wire's reads
//! use it. [`in_session`] is the US-equity RTH window.
//!
//! A window closes on whichever comes first: the vendor's close, a later
//! window's frame or close, or the kernel clock at its end plus
//! [`CLOSE_GRACE_S`] and the plan's delay ([`relay_due`]). Only the vendor
//! confirms a window, in one of two ways:
//! - its close or seam bar;
//! - on an upstream that does not close every window itself
//!   ([`LiveStream::closes_every_bar`]), the window's last frame, once a later
//!   window's frame or close proves the window finished and the wire watched
//!   it whole.
//!
//! The clock's close is never confirmed. The window stays held after it, so
//! its confirmation can still pass, once. A window nothing confirms stays
//! unconfirmed: the chart draws its clock close, and confirmed-close readers
//! (a [`super::Feed`]'s `Update`s, seats, `Exits`) never see it. A coarser
//! intraday wire is [`Fold`]ed off its [`base`] wire's closes ([`fold_relay`]):
//! seconds off the 1 s wire, minutes and hours off the 1m. A bucket closed
//! unconfirmed is closed again, confirmed, once every base bar in it is
//! confirmed.
//!
//! What happens to a window that never gets a vendor close:
//! - On a promoting upstream, the next window's first frame (or a later
//!   window's close) confirms it on its last frame's values, however late that
//!   frame comes. This matches a keyed source's late seal today.
//! - On a `closes_every_bar` upstream, or when the stream goes silent until the
//!   session ends or the relay lapses, it stays unconfirmed forever. Seats and
//!   exits never judge it, and the store keeps it forming until history fills
//!   it ([`super::series`]).
//!
//! There is no silence watchdog: it is sound for a liquid symbol that prints
//! every minute and unsound for anything thinner, where silence inside the
//! session is normal, so one here would end a healthy upstream for the process's
//! life. The provider's own `StreamStatus::Disconnected` is the signal.

use std::collections::BTreeMap;
use std::ops::Bound;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::time::Duration;

use taji_brokerage::traits::LiveStream;
use taji_brokerage::{
    BarEvent, BrokerageError, EquitySession, InstrumentClass, ReadError, StreamStatus, Subject,
    Update,
};
use taji_types::{OHLCV, Timeframe, bar_start};
use tokio::sync::broadcast;

use crate::error::TradingError;

/// The wire a `tf` wire folds off, the one the hub subscribes the vendor
/// at: 1 s under a whole minute, else 1m.
#[must_use]
pub fn base(tf: Timeframe) -> Timeframe {
    if tf.seconds() % 60 == 0 {
        Timeframe::OneMinute
    } else {
        Timeframe::OneSecond
    }
}

/// The zone every session bound is named in.
const NEW_YORK: &str = "America/New_York";

/// Seconds past a window's end, the plan's delay added, the kernel clock waits
/// for the vendor's close before closing the window it holds ([`relay_due`]).
/// A gateway source's close at the turn lands inside it. An OAuth source's
/// chart row (about 3 s), a keyed source's minute aggregate (up to its
/// adapter's 5 s grace) and a slow poll can land after it:
/// those windows clock-close unconfirmed, and the vendor's close then closes
/// them confirmed.
pub const CLOSE_GRACE_S: i64 = 2;

/// What one upstream publishes to every consumer attached to it.
///
/// `Closed` and `Forming` are carried apart rather than behind a flag because
/// the relay is the only thing that knows which it has: a consumer handed a
/// forming frame wearing a closed mark would decide on a mid-minute partial.
#[derive(Debug, Clone, PartialEq)]
pub enum FeedEvent {
    /// The window is finished. This is the bar a backtest saw.
    Closed {
        bar: OHLCV,
        /// The vendor's own final values for a window the wire watched whole:
        /// its close or seam bar, or on an upstream whose forming frames are
        /// its bar, the last of them. Not the kernel clock's close
        /// ([`relay_due`]), nor a window begun before the wire opened or while
        /// it re-dialed or lagged; its confirmation may follow. A
        /// [`super::Feed`]'s `Update`s carry confirmed closes only; position
        /// management reads [`super::Feed::events`].
        confirmed: bool,
    },
    /// An in-progress republish of the current window: `close`, `high` and
    /// `low` can all still move.
    Forming(OHLCV),
    /// The upstream affirmatively ended, with why. Nothing restarts the relay: a
    /// fresh one starts on a fresh watermark and would re-deliver bars a
    /// consumer has already folded. The chart and `Exits` subscribe a fresh
    /// relay (bars are idempotent).
    Lapsed(String),
    /// A daily bar was not bought, and why. The wire stays open.
    Refused(ReadError),
    /// The provider refused the wire at its open, in its words, as a tick source's
    /// `PlanRefused` refuses ticks: the relay is over, and each consumer learns the
    /// refusal and moves to the next provider routing allows.
    PlanRefused(String),
}

impl FeedEvent {
    /// `bar` closed by its vendor.
    #[must_use]
    pub fn closed(bar: OHLCV) -> Self {
        Self::Closed {
            bar,
            confirmed: true,
        }
    }
}

/// A bars [`Feed`](super::Feed)'s updates as the events a consumer is served from.
/// A lag (logged by the bars hold, which resumes at the oldest kept bar) never
/// reaches here: the relay's watermark means the next bar is still the next
/// bar, and a consumer that stopped on a gap would lose the session over a
/// slow minute.
#[must_use]
pub fn bar_events(updates: Vec<Update>) -> Vec<FeedEvent> {
    updates
        .into_iter()
        .filter_map(|update| match update {
            Update::Closed { bar, .. } => Some(FeedEvent::closed(bar.into())),
            Update::Forming { bar, .. } => Some(FeedEvent::Forming(bar.into())),
            Update::Lapsed { reason, .. } => Some(FeedEvent::Lapsed(reason)),
            Update::Refused(missing) => Some(FeedEvent::Refused(missing.error)),
            _ => None,
        })
        .collect()
}

/// What one upstream has delivered, and whether its socket is up. The relay is
/// the only writer; whoever holds the upstream reads it for its row.
///
/// The count is here rather than derived from a consumer because the question
/// it answers is "did a bar ever arrive" — and a consumer that never read is
/// exactly the case where nobody could tell (a subscribed socket, a `live`
/// row, and no consumer entry, with nothing on the wire to say which half was
/// silent).
#[derive(Debug, Default)]
pub struct Delivered {
    bars: AtomicU64,
    last_utc: AtomicI64,
    dialing: AtomicBool,
    tick: AtomicI64,
    landed: AtomicI64,
}

impl Delivered {
    /// Closed bars forwarded to consumers.
    #[must_use]
    pub fn bars(&self) -> u64 {
        self.bars.load(Ordering::Relaxed)
    }

    /// The newest forwarded closed bar's own minute, or `None` for an upstream
    /// that has delivered nothing.
    #[must_use]
    pub fn last_utc(&self) -> Option<i64> {
        match self.last_utc.load(Ordering::Relaxed) {
            0 => None,
            secs => Some(secs),
        }
    }

    /// Whether the provider is re-dialing. No bar can arrive until it lands, so
    /// a row that said `live` through this would be claiming a feed that is not
    /// there (the 406 case: the venue holds the key's one socket and every
    /// retry is refused).
    #[must_use]
    pub fn dialing(&self) -> bool {
        self.dialing.load(Ordering::Relaxed)
    }

    /// The re-dial flag set; what it was.
    pub(super) fn dial(&self, dialing: bool) -> bool {
        self.dialing.swap(dialing, Ordering::Relaxed)
    }

    /// The wall-clock second the relay last forwarded anything, a forming
    /// minute as much as a closed one, which [`last_utc`](Self::last_utc) (the
    /// bar's own minute) cannot say. `None` before the first.
    #[must_use]
    pub fn tick(&self) -> Option<i64> {
        match self.tick.load(Ordering::Relaxed) {
            0 => None,
            secs => Some(secs),
        }
    }

    /// The wall second of the first event forwarded after the provider last
    /// re-dialed or the relay lagged its channel, `None` before either:
    /// whatever the socket carried meanwhile never arrived ([`super::series`]).
    #[must_use]
    pub fn landed(&self) -> Option<i64> {
        match self.landed.load(Ordering::Acquire) {
            0 => None,
            secs => Some(secs),
        }
    }

    pub(super) fn forwarded(&self, event: &FeedEvent) {
        if let FeedEvent::Closed { bar, .. } = event {
            self.bars.fetch_add(1, Ordering::Relaxed);
            self.last_utc.fetch_max(bar.time, Ordering::Relaxed);
        }
    }
}

/// The relay's memory: its two watermarks, the windows it holds in progress,
/// and since when it missed no frame.
#[derive(Debug, Clone, PartialEq)]
pub struct RelayState {
    /// A window's width in seconds: the wire's timeframe's.
    width: i64,
    /// The newest window with any `Closed`: an unconfirmed close or a forming
    /// frame at or before it is dropped. A window the clock closed stays held
    /// (`pending` or `owed`) at or before it, waiting for its confirmation.
    closed: i64,
    /// The newest window with a confirmed `Closed`: a confirmed close at or
    /// before it is dropped, so one closed unconfirmed still gets its own.
    confirmed: i64,
    /// The newest bar seen IN PROGRESS, held until a strictly later window
    /// proves it finished, past the clock's close of it. A vendor that never
    /// re-sends a completed candle (it republishes the forming one and then
    /// moves on) offers no other finality signal.
    pending: Option<OHLCV>,
    /// Whether a later window proves `pending` final. Not for an upstream
    /// that closes every window itself ([`LiveStream::closes_every_bar`]):
    /// its forming frames are its own fold, never the close, so a later
    /// window moves the held one to `owed`, where its real close stays
    /// acceptable.
    promotes: bool,
    /// The window a later one displaced before its vendor close came: closed
    /// by that close, a later window's close, or the clock, as `pending`, and
    /// held past the clock's close for the vendor's.
    owed: Option<OHLCV>,
    /// The plan's delay ([`super::delay_s`]): how late its frames land.
    delay_s: i64,
    /// The wall second since which no frame was missed: the relay's open, its
    /// last status but `Reconnecting`, or its last lag; `i64::MAX` re-dialing.
    seen_from: i64,
}

impl RelayState {
    /// The relay of windows `width` seconds wide opened at the wall second
    /// `opened` on a plan `delay_s` late, over an upstream whose later window
    /// `promotes` the held one, as not [`LiveStream::closes_every_bar`].
    #[must_use]
    pub fn new(width: i64, promotes: bool, delay_s: i64, opened: i64) -> Self {
        Self {
            width,
            closed: i64::MIN,
            confirmed: i64::MIN,
            pending: None,
            promotes,
            owed: None,
            delay_s,
            seen_from: opened,
        }
    }

    /// The socket at the wall second `now`: re-dialing, no window is watched
    /// whole until it is back; back, or past a lost frame, from `now`.
    pub fn saw(&mut self, now: i64, dialing: bool) {
        self.seen_from = if dialing { i64::MAX } else { now };
    }

    /// Forward the vendor's `bar` as FINAL, past the confirmed watermark,
    /// advancing both.
    fn emit(&mut self, bar: &OHLCV, out: &mut Vec<FeedEvent>) {
        if bar.time <= self.confirmed {
            return;
        }
        self.confirmed = bar.time;
        self.closed = self.closed.max(bar.time);
        out.push(FeedEvent::closed(*bar));
    }

    /// Forward the held `bar` as FINAL with no close of the vendor's for it:
    /// confirmed, past the confirmed watermark, only off a later window, where
    /// its forming frames are the vendor's bar and the wire watched its window
    /// whole; else, and always on the `clock`, unconfirmed, past the closed
    /// watermark.
    fn emit_held(&mut self, bar: &OHLCV, clock: bool, out: &mut Vec<FeedEvent>) {
        let confirmed = !clock && self.promotes && bar.time + self.delay_s >= self.seen_from;
        let mark = if confirmed {
            self.confirmed
        } else {
            self.closed
        };
        if bar.time <= mark {
            return;
        }
        self.closed = self.closed.max(bar.time);
        if confirmed {
            self.confirmed = bar.time;
        }
        out.push(FeedEvent::Closed {
            bar: *bar,
            confirmed,
        });
    }

    /// The oldest held window not yet closed.
    fn unclosed(&self) -> Option<OHLCV> {
        [self.owed, self.pending]
            .into_iter()
            .flatten()
            .find(|held| held.time > self.closed)
    }

    /// When the kernel clock closes the oldest held window not yet closed: its
    /// end plus the grace and the plan's delay.
    #[must_use]
    pub fn due(&self) -> Option<i64> {
        let held = self.unclosed()?;
        Some(held.time + self.width + CLOSE_GRACE_S + self.delay_s)
    }

    /// Forward `bar` as an in-progress observation, past the closed watermark.
    ///
    /// It must NEVER advance a watermark: burning one on a forming frame would
    /// make the real close for that same window non-monotonic, so
    /// [`Self::emit`] would drop it and the price a consumer seats would be a
    /// mid-window partial. This omission is the mechanism.
    fn emit_forming(&mut self, bar: &OHLCV, out: &mut Vec<FeedEvent>) {
        if bar.time <= self.closed {
            return;
        }
        out.push(FeedEvent::Forming(*bar));
    }
}

/// The [`FeedEvent`]s one [`BarEvent`] contributes, in wire order.
///
/// Four filters, all of them on the CLOSED path:
///
/// 1. **Closed bars only.** A retroactive `BarEvent::Updated` correction, and
///    any future variant (`BarEvent` is `#[non_exhaustive]`), is not forwarded
///    at all: the decision for that window was already issued.
/// 2. **Elapsed window** — `time + width <= now_secs`, applied to the
///    connect burst. `is_closed` is not trustworthy inside a `Seam`: a provider
///    that force-marks every buffered snapshot closed can carry the currently
///    forming window in it, and forwarding that would seat a partial close AND
///    burn the watermark so the real close is dropped by (4).
/// 3. **Strict monotonicity** — a vendor close or seam bar past the confirmed
///    watermark ([`RelayState::emit`]), a held one past the confirmed or,
///    unconfirmed, the closed watermark ([`RelayState::emit_held`]).
/// 4. **No watermark write on a forming frame** — [`RelayState::emit_forming`].
///
/// The order is load-bearing: the watermarks track FORWARDED bars, so a bar
/// dropped by (2) must not advance them, or they would mask the real bar for
/// that same window.
#[must_use]
pub fn relay_step(state: &mut RelayState, event: &BarEvent, now_secs: i64) -> Vec<FeedEvent> {
    let mut out = Vec::new();
    match event {
        // The connect burst, and any late history the provider routes here.
        BarEvent::Seam(bars) => {
            for bar in bars {
                if bar.time + state.width > now_secs {
                    continue; // a forming window wearing a closed flag
                }
                state.emit(bar, &mut out);
            }
            let mark = state.confirmed;
            let done = |held: Option<OHLCV>| held.filter(|h| h.time > mark);
            (state.owed, state.pending) = (done(state.owed), done(state.pending));
        }

        // A genuinely closed bar, authoritative for its own window.
        BarEvent::Live(snap) if snap.is_closed => {
            // PROMOTE a held EARLIER window rather than discarding it. No clock
            // needed: `snap` being closed proves its own window elapsed, hence
            // so did any window before it, whose own close can no longer pass
            // the watermark. Order is load-bearing — `emit_held` drops anything
            // at or before its watermark, so emitting the newer bar first
            // would make the promotion a silent no-op.
            for held in [state.owed, state.pending] {
                if let Some(prev) = held.filter(|p| p.time < snap.bar.time) {
                    state.emit_held(&prev, false, &mut out);
                }
            }
            // An equal-window one is DROPPED, not promoted: promoting it
            // would forward the partial forming values and the watermark would
            // then skip the real close. A strictly newer one is a later window,
            // still held.
            let later = |held: Option<OHLCV>| held.filter(|p| p.time > snap.bar.time);
            (state.owed, state.pending) = (later(state.owed), later(state.pending));
            state.emit(&snap.bar, &mut out);
        }

        // The forming bar. Its ARRIVAL is what proves the previous window
        // finished, and it is itself forwarded.
        BarEvent::Live(snap) => state.forming(snap.bar, &mut out),

        _ => {}
    }
    out
}

impl RelayState {
    /// A forming frame of `bar`'s window.
    fn forming(&mut self, bar: OHLCV, out: &mut Vec<FeedEvent>) {
        match self.pending {
            // A strictly later window started, so what we held is final. Wire
            // order is the tape's own: the close of N precedes the first
            // forming frame of N+1. Where the upstream closes every window
            // itself, it is owed its close instead, an older one owed closed.
            Some(prev) if bar.time > prev.time => {
                if self.promotes {
                    self.emit_held(&prev, false, out);
                } else if let Some(owed) = self.owed.replace(prev) {
                    self.emit_held(&owed, false, out);
                }
                self.pending = Some(bar);
                self.emit_forming(&bar, out);
            }
            // The same window republished. Keep the LATEST — the forming bar
            // accumulates — and forward every republish: the accumulating
            // window IS what a consumer subscribes to a forming plane for.
            Some(prev) if bar.time == prev.time => {
                self.pending = Some(bar);
                self.emit_forming(&bar, out);
            }
            // Older than what we hold: late or out of order. Not a finality
            // signal, and not a forming frame either — a later window is
            // already in progress, so this one has demonstrably passed.
            Some(_) => {}
            None => {
                self.pending = Some(bar);
                self.emit_forming(&bar, out);
            }
        }
    }
}

/// Each held window as an unconfirmed `Closed` once `now` reaches its
/// [`RelayState::due`]: a window followed by a silent one, or one whose vendor
/// close never came, has no other finality signal. A vendor close or a later
/// window arriving first took it already, so it closes once. The window stays
/// held, so its confirmation still passes.
#[must_use]
pub fn relay_due(state: &mut RelayState, now: i64) -> Vec<FeedEvent> {
    let mut out = Vec::new();
    while state.due().is_some_and(|due| now >= due)
        && let Some(held) = state.unclosed()
    {
        state.emit_held(&held, true, &mut out);
    }
    out
}

/// A bucket's base bars (its minutes, or its seconds) by start: each one's
/// newest frame and, once closed, whether its close was confirmed.
type Minutes = BTreeMap<i64, (OHLCV, Option<bool>)>;

/// One coarser intraday wire's bars folded off its [`base`] wire's events
/// (named minutes below; a seconds wire's are seconds): `Forming` on each
/// minute, `Closed` on the 1m close of its last minute or a later one, else on
/// the kernel clock at the 1m wire's deadline for its last minute, once its
/// newest minute closed. A forming minute closes nothing, so a bucket waits for
/// its last minute's late close and two can be held unclosed, besides any
/// closed unconfirmed and waiting on its minutes. It is confirmed where
/// every minute in it closed confirmed and the fold heard it whole: begun, its
/// delay added, since the fold opened and last lost events. A bucket closed
/// unconfirmed stays held and closes again, once, confirmed, when its last
/// unconfirmed minute is; it is dropped on the first confirmed minute past its
/// end, as the 1m wire's confirmed closes rise. Buckets count from the
/// session's open ([`super::bar_start`]), cut at its close; a minute outside
/// the session, or not [`super::counted`], folds into none. No bucket ending by
/// the instant the fold opened is folded: its minutes before then were never
/// seen.
#[derive(Debug)]
pub struct Fold {
    symbol: String,
    class: InstrumentClass,
    session: EquitySession,
    tf: Timeframe,
    /// The base wire's bar width in seconds.
    width: i64,
    /// The plan's delay: how late the base wire's frames land.
    delay_s: i64,
    opened: i64,
    /// The wall second since which no 1m event was lost.
    seen_from: i64,
    /// The buckets folding by start: each one's end, and each minute's newest
    /// frame with whether it closed confirmed. A forming frame never replaces
    /// a closed minute; a confirmed close replaces an unconfirmed one.
    buckets: BTreeMap<i64, (i64, Minutes)>,
    /// The newest bucket closed at all. One at or before it still in
    /// `buckets` closed unconfirmed and is waiting on its minutes.
    closed: i64,
    /// The newest bucket closed confirmed: nothing at or before it folds
    /// again.
    confirmed: i64,
}

impl Fold {
    #[must_use]
    pub fn new(
        symbol: String,
        class: InstrumentClass,
        session: EquitySession,
        tf: Timeframe,
        delay_s: i64,
        opened: i64,
    ) -> Self {
        Self {
            symbol,
            class,
            session,
            tf,
            width: base(tf).seconds(),
            delay_s,
            opened,
            seen_from: opened,
            buckets: BTreeMap::new(),
            closed: i64::MIN,
            confirmed: i64::MIN,
        }
    }

    /// What one 1m event makes of the buckets.
    pub fn step(&mut self, event: &FeedEvent) -> Vec<FeedEvent> {
        let (minute, confirmed) = match event {
            FeedEvent::Closed { bar, confirmed } => (*bar, Some(*confirmed)),
            FeedEvent::Forming(bar) => (*bar, None),
            FeedEvent::Lapsed(_) | FeedEvent::Refused(_) | FeedEvent::PlanRefused(_) => {
                return Vec::new();
            }
        };
        // A minute's close proves every bucket ending by its start finished,
        // a minute outside the session's included.
        let mut out = match confirmed {
            Some(_) => self.close_while(|end| end <= minute.time),
            None => Vec::new(),
        };
        // No minute at or before a confirmed one confirms any more.
        if confirmed == Some(true) {
            let closed = self.closed;
            (self.buckets).retain(|&start, (end, _)| start > closed || *end > minute.time);
        }
        let (symbol, class, session) = (self.symbol.as_str(), self.class, self.session);
        if super::chart_session(symbol, class, session, minute.time).is_none()
            || !super::counted(symbol, class, session, minute.time)
        {
            return out;
        }
        let start = super::bar_start(symbol, class, session, minute.time, self.tf);
        let end = super::store::knowable::bar(self.tf, symbol, class, session, start);
        if end <= self.opened
            || start <= self.confirmed
            || (start <= self.closed && !self.buckets.contains_key(&start))
        {
            return out;
        }
        let (_, minutes) = (self.buckets)
            .entry(start)
            .or_insert_with(|| (end, BTreeMap::new()));
        let replaces = match minutes.get(&minute.time) {
            Some((_, Some(true))) => false,
            Some((_, Some(false))) => confirmed == Some(true),
            _ => true,
        };
        if replaces {
            minutes.insert(minute.time, (minute, confirmed));
        }
        let newest = self.buckets.last_key_value().map(|(newest, _)| *newest);
        if confirmed.is_some() && (minute.time + self.width >= end || start <= self.closed) {
            out.extend(self.close(start));
        } else if newest == Some(start) && start > self.closed {
            // An older bucket's forming bar would move a consumer's back.
            out.extend(self.bar(start).map(FeedEvent::Forming));
        }
        out
    }

    /// 1m events were lost at the wall second `now`: no bucket begun before it
    /// was heard whole.
    pub fn lost(&mut self, now: i64) {
        self.seen_from = now;
    }

    /// The oldest held bucket not yet closed, by start.
    fn unclosed(&self) -> Option<(&i64, &(i64, Minutes))> {
        (self.buckets)
            .range((Bound::Excluded(self.closed), Bound::Unbounded))
            .next()
    }

    /// When the kernel clock closes the oldest held bucket not yet closed: the
    /// 1m wire's deadline for its last minute, once its newest minute closed.
    /// The 1m wire closes that minute by then, so the clock never beats its
    /// close.
    #[must_use]
    pub fn due(&self) -> Option<i64> {
        let (_, (end, minutes)) = self.unclosed()?;
        let (_, (_, closed)) = minutes.last_key_value()?;
        closed.map(|_| end + CLOSE_GRACE_S + self.delay_s)
    }

    /// Each held bucket not yet closed, oldest first, once `now` reaches its
    /// [`Fold::due`].
    pub fn due_close(&mut self, now: i64) -> Vec<FeedEvent> {
        let mut out = Vec::new();
        while self.due().is_some_and(|due| now >= due)
            && let Some((&start, _)) = self.unclosed()
        {
            out.extend(self.close(start));
        }
        out
    }

    /// Each held bucket whose end `done` holds of, oldest first, closed.
    fn close_while(&mut self, done: impl Fn(i64) -> bool) -> Vec<FeedEvent> {
        let starts: Vec<i64> = (self.buckets.iter())
            .filter(|(_, (end, _))| done(*end))
            .map(|(start, _)| *start)
            .collect();
        starts
            .into_iter()
            .filter_map(|start| self.close(start))
            .collect()
    }

    fn bar(&self, start: i64) -> Option<OHLCV> {
        let (_, minutes) = self.buckets.get(&start)?;
        let rows: Vec<OHLCV> = minutes.values().map(|(bar, _)| *bar).collect();
        super::aggregate_session(&rows, self.tf, &self.symbol, self.class, self.session)
            .into_iter()
            .next()
    }

    /// The bucket at `start` closed: confirmed and let go, else unconfirmed
    /// and held, once.
    fn close(&mut self, start: i64) -> Option<FeedEvent> {
        let (_, minutes) = self.buckets.get(&start)?;
        let confirmed = start + self.delay_s >= self.seen_from
            && minutes.values().all(|(_, done)| *done == Some(true));
        if !confirmed && start <= self.closed {
            return None;
        }
        let Some(bar) = self.bar(start) else {
            self.buckets.remove(&start);
            self.closed = self.closed.max(start);
            return None;
        };
        if confirmed {
            self.buckets.remove(&start);
            self.confirmed = self.confirmed.max(start);
        }
        self.closed = self.closed.max(start);
        Some(FeedEvent::Closed { bar, confirmed })
    }
}

/// Sleeps until the kernel clock, read `now`, reaches `due`; forever with none.
async fn until(due: Option<i64>, now: i64) {
    match due {
        Some(due) => {
            tokio::time::sleep(Duration::from_secs(u64::try_from(due - now).unwrap_or(0))).await;
        }
        None => std::future::pending().await,
    }
}

/// `events` onto every consumer at the wall second `now`; false once none is
/// left.
fn forward(
    events: Vec<FeedEvent>,
    tx: &broadcast::Sender<FeedEvent>,
    delivered: &Delivered,
    now: i64,
    redialed: &mut bool,
) -> bool {
    for event in events {
        // Stored before the send, so its receiver reads it.
        if std::mem::take(redialed) {
            delivered.landed.store(now, Ordering::Release);
        }
        delivered.forwarded(&event);
        delivered.tick.store(now, Ordering::Relaxed);
        if tx.send(event).is_err() {
            return false;
        }
    }
    true
}

pub use taji_plugin::vendor::read::{Session, in_session, trade_live, trade_session};
#[cfg(test)]
pub use taji_plugin::vendor::read::{in_extended, in_h24};

/// When the daily bar of the `class` item `symbol` stamped `bar_time` is
/// final, as a D bar is: at its date's session close
/// ([`super::store::knowable::session_close`]), a pair's and one dated with
/// no session at the next 00:00 UTC.
#[must_use]
pub fn session_end(symbol: &str, class: InstrumentClass, bar_time: i64) -> i64 {
    let day = bar_start(bar_time, Timeframe::Daily);
    super::store::knowable::utc_date(day)
        .and_then(|date| super::store::knowable::session_close(symbol, class, date))
        .unwrap_or(day + 86_400)
}

/// Whether the `tf` bar stamped `bar_time` shows forming at `now`: an
/// intraday bar until its bucket ends; a daily one until its
/// [`session_end`]; a coarser one until the close of the last
/// [`trade_session`] of `symbol` dated inside its period.
#[must_use]
pub fn forming(
    symbol: &str,
    class: InstrumentClass,
    tf: Timeframe,
    bar_time: i64,
    now: jiff::Timestamp,
) -> bool {
    if tf.is_intraday() {
        return bar_time + tf.seconds() > now.as_second();
    }
    if tf == Timeframe::Daily {
        return session_end(symbol, class, bar_time) > now.as_second();
    }
    closing_session(symbol, class, now)
        .is_some_and(|session| bar_start(session.date, tf) == bar_start(bar_time, tf))
}

/// The [`trade_session`] of `symbol` still to close at `now`: the one `now` is
/// in, else the next day's that has one, probed at 10:00 ET, an hour every
/// class's session spans.
#[must_use]
pub fn closing_session(
    symbol: &str,
    class: InstrumentClass,
    now: jiff::Timestamp,
) -> Option<Session> {
    let today = now.in_tz(NEW_YORK).ok()?.date();
    let mornings = (0..=10).filter_map(|days| {
        let day = today.checked_add(jiff::Span::new().days(days)).ok()?;
        Some(day.at(10, 0, 0, 0).in_tz(NEW_YORK).ok()?.timestamp())
    });
    std::iter::once(now)
        .chain(mornings)
        .filter_map(|ts| trade_session(symbol, class, ts))
        .find(|session| session.close > now.as_second())
}

/// Drive one upstream: `client`'s bars for the `class` item `(symbol, timeframe)`, on a
/// plan `delay_s` late, through [`relay_step`] and, at a held window's
/// [`RelayState::due`], [`relay_due`], onto `tx`, at the wall second `now`
/// answers, its re-dial flag set through `dial`, which answers what it was.
///
/// `Ok(())` is the ONE clean stop — every consumer detached, so `tx.send`
/// failed. Every other exit is an `Err`, because the caller turns an `Err` into
/// the [`FeedEvent::Lapsed`] its consumers read; an `Err` returned as `Ok`
/// would silently leave them waiting on a dead socket forever.
///
/// # Errors
/// The initial `subscribe_bars`, in `refused`'s words; the provider announcing
/// `StreamStatus::Disconnected`; the upstream broadcast closing.
#[allow(clippy::too_many_arguments)]
pub async fn bar_relay(
    client: Arc<dyn LiveStream>,
    item: Subject,
    timeframe: Timeframe,
    delay_s: i64,
    tx: broadcast::Sender<FeedEvent>,
    delivered: &Delivered,
    now: impl Fn() -> i64,
    dial: impl Fn(bool) -> bool,
    refused: impl FnOnce(BrokerageError) -> TradingError,
) -> Result<(), TradingError> {
    let (symbol, coin) = (item.key(), item.class() == Some(InstrumentClass::Crypto));
    // The status rail BEFORE the bars, so a Disconnected emitted during the
    // subscribe handshake cannot be missed.
    let mut status_rx = client.stream_status_rx(&item);
    let mut rx = client
        .subscribe_bars(&item, timeframe, None)
        .await
        .map_err(refused)?;
    log::info!(
        "hub upstream subscribed: {symbol} {timeframe}, rail {}",
        if status_rx.is_some() {
            "affirmative"
        } else {
            "none"
        },
    );
    let mut state = RelayState::new(
        timeframe.seconds(),
        !client.closes_every_bar(),
        delay_s,
        now(),
    );
    let mut redialed = false;

    loop {
        // `Option`: a provider with no status rail leaves this arm permanently
        // pending rather than ending the relay.
        let status_next = async {
            match status_rx.as_mut() {
                Some(rail) => rail.recv().await,
                None => std::future::pending().await,
            }
        };

        let due = state.due();
        tokio::select! {
            biased;

            status = status_next => match status {
                Ok(StreamStatus::Disconnected) => return Err(TradingError::Vendor(format!(
                    "{symbol} {timeframe} upstream announced Disconnected — the provider \
                     exhausted its reconnect budget and went dormant. Ending the relay rather \
                     than parking on a dead socket: a dormant provider keeps its broadcast \
                     senders alive, so `recv` would never return and no consumer would ever \
                     learn the feed had stopped."
                ))),
                Ok(other) => {
                    let dialing = other == StreamStatus::Reconnecting;
                    dial(dialing);
                    redialed |= dialing;
                    state.saw(now(), dialing);
                    log::info!("hub upstream {symbol} status {other:?}");
                }
                // The rail dying is not proof the feed is dead; a dial it
                // announced ends with it.
                Err(broadcast::error::RecvError::Closed) => {
                    status_rx = None;
                    if dial(false) {
                        state.saw(now(), false);
                    }
                }
                // The newest statuses follow, each through `saw`.
                Err(broadcast::error::RecvError::Lagged(_)) => {}
            },

            event = rx.recv() => match event {
                Ok(mut event) => {
                    if !count_event(&symbol, coin, &mut event) {
                        continue;
                    }
                    let now = now();
                    let events = relay_step(&mut state, &event, now);
                    if !forward(events, &tx, delivered, now, &mut redialed) {
                        log::info!("hub upstream {symbol}: no consumer left");
                        return Ok(());
                    }
                }
                // What it skipped never arrives: a re-dial, landed at the next
                // event forwarded.
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    log::warn!("hub upstream {symbol} lagged by {n} messages");
                    state.saw(now(), false);
                    redialed = true;
                }
                Err(broadcast::error::RecvError::Closed) => return Err(TradingError::Vendor(
                    match client.ended(&item) {
                        Some(why) => format!("{symbol} {timeframe} upstream ended: {why}"),
                        None => format!(
                            "{symbol} {timeframe} upstream broadcast closed — the provider dropped the \
                             subscription. This is never the relay's clean stop, which is every consumer \
                             detaching, so it ends rather than parking."
                        ),
                    },
                )),
            },

            () = until(due, now()) => {
                let now = now();
                let events = relay_due(&mut state, now);
                if !forward(events, &tx, delivered, now, &mut redialed) {
                    log::info!("hub upstream {symbol}: no consumer left");
                    return Ok(());
                }
            }
        }
    }
}

/// Drive one folded wire: `minutes`, a 1m wire's events, through [`Fold`] onto
/// `tx`, at the wall second `now` answers.
///
/// # Errors
/// The 1m wire lapsing or closing, which the caller turns into this wire's
/// [`FeedEvent::Lapsed`] as [`bar_relay`]'s.
pub async fn fold_relay(
    mut minutes: broadcast::Receiver<FeedEvent>,
    mut fold: Fold,
    tx: broadcast::Sender<FeedEvent>,
    delivered: &Delivered,
    now: impl Fn() -> i64,
) -> Result<(), TradingError> {
    let mut redialed = false;
    loop {
        let due = fold.due();
        let events = tokio::select! {
            biased;
            event = minutes.recv() => match event {
                Ok(FeedEvent::Lapsed(why)) => return Err(TradingError::Vendor(why)),
                Ok(FeedEvent::PlanRefused(why)) => return Err(TradingError::PlanRefused(why)),
                Ok(event) => fold.step(&event),
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    log::warn!("hub fold of {} lagged by {n} minutes", fold.symbol);
                    fold.lost(now());
                    redialed = true;
                    continue;
                }
                Err(broadcast::error::RecvError::Closed) => {
                    return Err(TradingError::Vendor("the 1m upstream ended".into()));
                }
            },
            () = until(due, now()) => fold.due_close(now()),
        };
        if !forward(events, &tx, delivered, now(), &mut redialed) {
            return Ok(());
        }
    }
}

/// `event` with each bar's volume [`taji_types::px::count`]ed for `class`; a
/// negative one is dropped, warned, from a `Seam` and fails a `Live` or
/// `Updated` event, so false.
fn count_event(symbol: &str, coin: bool, event: &mut BarEvent) -> bool {
    let count = |bar: &mut OHLCV| match taji_types::px::count(symbol, bar.volume, coin) {
        Ok(volume) => {
            bar.volume = volume;
            true
        }
        Err(_) => {
            log::warn!("hub upstream {symbol}: dropped a bar with a negative volume");
            false
        }
    };
    match event {
        BarEvent::Seam(bars) => {
            bars.retain_mut(count);
            true
        }
        BarEvent::Live(s) | BarEvent::Updated(s) => count(&mut s.bar),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use taji_types::BarSnapshot;

    fn d(v: f64) -> rust_decimal::Decimal {
        taji_types::px::from_f64(v).unwrap()
    }

    /// 09:31 ET Tuesday 2026-09-15, so every bar below is inside RTH.
    const MINUTE: i64 = 1_789_479_060;

    fn bar(time: i64, close: f64) -> OHLCV {
        OHLCV {
            time,
            open: d(100.0),
            high: d(101.0),
            low: d(99.0),
            close: d(close),
            volume: d(1_000.0),
            vwap: None,
            ..OHLCV::default()
        }
    }

    fn live(time: i64, close: f64, is_closed: bool) -> BarEvent {
        BarEvent::Live(BarSnapshot {
            symbol: "AAPL".into(),
            timeframe: Timeframe::OneMinute,
            bar: bar(time, close),
            is_closed,
        })
    }

    /// `bar` closed on its partial, no vendor close seen.
    fn partial(bar: OHLCV) -> FeedEvent {
        FeedEvent::Closed {
            bar,
            confirmed: false,
        }
    }

    fn closes(events: &[FeedEvent]) -> Vec<i64> {
        events
            .iter()
            .filter_map(|e| match e {
                FeedEvent::Closed { bar, .. } => Some(bar.time),
                _ => None,
            })
            .collect()
    }

    /// One negative-volume bar in a connect burst costs only itself.
    #[test]
    fn a_negative_volume_bar_leaves_the_rest_of_its_seam() {
        let mut bad = bar(MINUTE - 60, 2.0);
        bad.volume = d(-1.0);
        let mut event = BarEvent::Seam(vec![bar(MINUTE - 120, 1.0), bad, bar(MINUTE, 3.0)]);
        assert!(count_event("AAPL", false, &mut event));
        let BarEvent::Seam(bars) = event else {
            panic!("the seam changed kind");
        };
        let times: Vec<i64> = bars.iter().map(|b| b.time).collect();
        assert_eq!(times, vec![MINUTE - 120, MINUTE]);
    }

    /// A window that has not elapsed is never forwarded as final, whatever the
    /// provider's own flag says — the seam arm's whole reason to exist.
    #[test]
    fn a_seam_never_closes_a_window_that_has_not_elapsed() {
        let mut state = RelayState::new(60, true, 0, i64::MIN);
        let now = MINUTE + 30;
        let out = relay_step(
            &mut state,
            &BarEvent::Seam(vec![bar(MINUTE - 120, 1.0), bar(MINUTE, 2.0)]),
            now,
        );
        assert_eq!(
            closes(&out),
            vec![MINUTE - 120],
            "the current window came in force-marked closed: {out:?}",
        );
    }

    /// The watermark is the replay guard: a reconnect re-serves its burst and
    /// nothing a consumer already folded is delivered twice.
    #[test]
    fn the_watermark_drops_a_reconnects_re_served_burst() {
        let mut state = RelayState::new(60, true, 0, i64::MIN);
        let now = MINUTE + 300;
        let burst = || BarEvent::Seam(vec![bar(MINUTE, 1.0), bar(MINUTE + 60, 2.0)]);
        assert_eq!(
            closes(&relay_step(&mut state, &burst(), now)),
            vec![MINUTE, MINUTE + 60],
        );
        assert!(
            relay_step(&mut state, &burst(), now).is_empty(),
            "the same burst arrived twice and was forwarded twice",
        );
    }

    /// A forming frame is forwarded AND leaves the watermark alone, so the real
    /// close for that same window still passes.
    #[test]
    fn a_forming_frame_is_forwarded_and_does_not_burn_the_watermark() {
        let mut state = RelayState::new(60, true, 0, i64::MIN);
        let forming = relay_step(&mut state, &live(MINUTE, 1.0, false), MINUTE + 10);
        assert_eq!(forming, vec![FeedEvent::Forming(bar(MINUTE, 1.0))]);

        let closed = relay_step(&mut state, &live(MINUTE, 2.0, true), MINUTE + 61);
        assert_eq!(
            closed,
            vec![FeedEvent::closed(bar(MINUTE, 2.0))],
            "the close of a window a forming frame already described was dropped",
        );
    }

    /// The forming frame of a later window is the only finality signal a
    /// republishing tape offers, and the window it finishes is promoted rather
    /// than lost.
    #[test]
    fn a_later_forming_frame_closes_the_window_it_held() {
        let mut state = RelayState::new(60, true, 0, i64::MIN);
        let _ = relay_step(&mut state, &live(MINUTE, 1.0, false), MINUTE + 10);
        let out = relay_step(&mut state, &live(MINUTE + 60, 2.0, false), MINUTE + 70);
        assert_eq!(
            out,
            vec![
                FeedEvent::closed(bar(MINUTE, 1.0)),
                FeedEvent::Forming(bar(MINUTE + 60, 2.0)),
            ],
            "the close precedes the next window's first forming frame",
        );
    }

    /// An upstream that closes every window itself (Schwab, whose forming
    /// minute is folded off conflated level one): a later window's forming
    /// frame never makes the held partial a close, and the window's real
    /// close, late, is still forwarded; one whose close never came is closed
    /// on its partial when a later window's close passes it.
    #[test]
    fn an_upstream_closing_every_window_has_a_partial_closed_only_for_a_missing_close() {
        let mut state = RelayState::new(60, false, 0, i64::MIN);
        let _ = relay_step(&mut state, &live(MINUTE, 1.0, false), MINUTE + 10);
        let out = relay_step(&mut state, &live(MINUTE + 60, 2.0, false), MINUTE + 70);
        assert_eq!(out, vec![FeedEvent::Forming(bar(MINUTE + 60, 2.0))]);
        let late = relay_step(&mut state, &live(MINUTE, 1.5, true), MINUTE + 75);
        assert_eq!(
            late,
            vec![FeedEvent::closed(bar(MINUTE, 1.5))],
            "the late real close is kept"
        );
        let _ = relay_step(&mut state, &live(MINUTE + 120, 3.0, false), MINUTE + 130);
        // The chart rows of MINUTE + 60 and + 120 never come.
        let out = relay_step(&mut state, &live(MINUTE + 180, 4.0, true), MINUTE + 241);
        assert_eq!(
            out,
            vec![
                partial(bar(MINUTE + 60, 2.0)),
                partial(bar(MINUTE + 120, 3.0)),
                FeedEvent::closed(bar(MINUTE + 180, 4.0)),
            ],
        );
    }

    /// Schwab's tape when a chart row never comes: N forms, N+1's first
    /// trade forms before N's row is due, and N's row is missing. N closes on
    /// the clock at its end plus the grace, once; N+1 at its own.
    #[test]
    fn a_missing_vendor_close_after_the_next_minute_formed_closes_on_the_clock() {
        let mut state = RelayState::new(60, false, 0, i64::MIN);
        let _ = relay_step(&mut state, &live(MINUTE, 1.0, false), MINUTE + 30);
        let _ = relay_step(&mut state, &live(MINUTE + 60, 2.0, false), MINUTE + 61);
        let due = MINUTE + 60 + CLOSE_GRACE_S;
        assert_eq!(state.due(), Some(due));
        assert!(relay_due(&mut state, due - 1).is_empty());
        assert_eq!(relay_due(&mut state, due), vec![partial(bar(MINUTE, 1.0))]);
        assert!(relay_due(&mut state, due).is_empty(), "closed once");
        assert_eq!(
            relay_due(&mut state, due + 60),
            vec![partial(bar(MINUTE + 60, 2.0))]
        );
    }

    /// The tape of a feed whose next minute is never held for the last one's
    /// close: forming N, forming N+1, N's close late, forming
    /// N+1 again, N+1's close. Every frame passes in that order, each close
    /// once and in the order of closes, and no forming frame for N after its
    /// close.
    #[test]
    fn a_late_close_after_the_next_minute_formed_passes_in_order() {
        let mut state = RelayState::new(60, false, 0, i64::MIN);
        let tape = [
            (live(MINUTE, 1.0, false), MINUTE + 30),
            (live(MINUTE + 60, 2.0, false), MINUTE + 61),
            (live(MINUTE, 1.5, true), MINUTE + 63),
            (live(MINUTE + 60, 2.5, false), MINUTE + 70),
            (live(MINUTE, 1.25, false), MINUTE + 71),
            (live(MINUTE + 60, 2.25, true), MINUTE + 123),
        ];
        let out: Vec<FeedEvent> = tape
            .iter()
            .flat_map(|(event, now)| relay_step(&mut state, event, *now))
            .collect();
        assert_eq!(
            out,
            vec![
                FeedEvent::Forming(bar(MINUTE, 1.0)),
                FeedEvent::Forming(bar(MINUTE + 60, 2.0)),
                FeedEvent::closed(bar(MINUTE, 1.5)),
                FeedEvent::Forming(bar(MINUTE + 60, 2.5)),
                FeedEvent::closed(bar(MINUTE + 60, 2.25)),
            ]
        );
        assert_eq!(closes(&out), vec![MINUTE, MINUTE + 60]);
    }

    /// A retroactive correction is not a decision input, and a consumer must
    /// not re-evaluate on it.
    #[test]
    fn a_retroactive_correction_is_not_forwarded() {
        let mut state = RelayState::new(60, true, 0, i64::MIN);
        let BarEvent::Live(snap) = live(MINUTE, 1.0, true) else {
            unreachable!("`live` builds a Live");
        };
        assert!(
            relay_step(&mut state, &BarEvent::Updated(snap), MINUTE + 61).is_empty(),
            "a correction reached the decision path",
        );
    }

    /// The bounds the runner reads instead of polling a venue calendar, and the
    /// days that have none.
    #[test]
    fn the_session_bounds_are_the_nyse_calendars() {
        let tuesday = jiff::Timestamp::from_second(MINUTE).expect("an instant");
        let (open, close) =
            super::super::session_bounds(MINUTE).expect("2026-09-15 is a session day");
        assert_eq!(open, MINUTE - 60, "09:30 ET");
        assert_eq!(close - open, 6 * 3600 + 30 * 60, "a full session");
        assert!(in_session(tuesday));

        // The Saturday after it: no session, so nothing is served at all.
        let saturday = tuesday + jiff::SignedDuration::from_hours(24 * 4);
        assert_eq!(super::super::session_bounds(saturday.as_second()), None);
        assert!(!in_session(saturday));
    }

    /// An `extended` window: 04:00 ET to four hours past the bell, so a
    /// half day's ends at 17:00.
    #[test]
    fn the_extended_bounds_run_from_four_to_four_hours_past_the_bell() {
        let tuesday = jiff::Timestamp::from_second(MINUTE).expect("an instant");
        let (open, close) =
            super::super::extended_bounds(MINUTE).expect("2026-09-15 is a session day");
        let rth_open = MINUTE - 60;
        assert_eq!(rth_open - open, 5 * 3600 + 30 * 60, "04:00 ET");
        assert_eq!(close - rth_open, 10 * 3600 + 30 * 60, "20:00 ET");

        // The day after Thanksgiving closes at 13:00 ET (EST, 18:00Z).
        let half: jiff::Timestamp = "2026-11-27T17:00:00Z".parse().expect("an instant");
        let (_, close) =
            super::super::extended_bounds(half.as_second()).expect("a half day trades");
        assert_eq!(
            close,
            "2026-11-27T22:00:00Z"
                .parse::<jiff::Timestamp>()
                .expect("an instant")
                .as_second(),
            "17:00 ET"
        );

        let saturday = tuesday + jiff::SignedDuration::from_hours(24 * 4);
        assert_eq!(super::super::extended_bounds(saturday.as_second()), None);
        assert!(!in_extended(saturday));

        let (open, close) = super::super::extended_bounds(MINUTE).expect("a session day");
        let at = |secs| in_extended(jiff::Timestamp::from_second(secs).expect("an instant"));
        assert!(!at(open - 1) && at(open) && at(close - 1) && !at(close));
    }

    /// Robinhood's equity quotes are asked over the 24/5 day: Wed 21:07 ET
    /// (2026-11-05 02:07Z), past the extended close, is in it; a Saturday and
    /// Sunday before 20:00 ET are not, Sunday from 20:00 ET is.
    #[test]
    fn the_24_5_day_holds_a_weekday_night_and_no_weekend() {
        assert!(in_h24(at("2026-11-05T02:07:00Z")) && !in_extended(at("2026-11-05T02:07:00Z")));
        assert!(!in_h24(at("2026-11-07T17:00:00Z")), "Saturday");
        assert!(!in_h24(at("2026-11-09T00:59:00Z")), "Sunday 19:59 ET");
        assert!(in_h24(at("2026-11-09T01:00:00Z")), "Sunday 20:00 ET");
    }

    /// Every overnight minute, where a `24h` pane reads live on Robinhood or
    /// Alpaca, is inside the 24/5 day, so Robinhood's quotes and book are
    /// never shut then: every minute of November 2026, Thanksgiving with it.
    #[test]
    fn every_overnight_minute_is_inside_the_24_5_day() {
        let (from, to) = (at("2026-11-01T00:00:00Z"), at("2026-12-01T00:00:00Z"));
        let nights = (from.as_second()..to.as_second())
            .step_by(60)
            .filter(|&s| super::super::overnight(s))
            .inspect(|&s| {
                let ts = jiff::Timestamp::from_second(s).expect("an instant");
                assert!(in_h24(ts), "{ts}");
            })
            .count();
        assert!(nights >= 18 * 8 * 60, "{nights} overnight minutes");
    }

    fn at(utc: &str) -> jiff::Timestamp {
        utc.parse().expect("an instant")
    }

    /// An intraday bar runs from its instrument's session open: Globex's 18:00 ET, crypto's UTC midnight, an equity's
    /// 09:30 ET regular open or 04:00 ET extended one. Tue 2026-09-15 is EDT
    /// (UTC-4); its Globex session opened Mon 22:00Z.
    #[test]
    fn an_intraday_bar_runs_from_the_instruments_session_open() {
        use taji_brokerage::EquitySession::{Extended, Regular};
        let start = |symbol, session, utc, tf| {
            let class = match symbol {
                "ESZ26" => InstrumentClass::Future,
                "BTC/USD" => InstrumentClass::Crypto,
                _ => InstrumentClass::Equity,
            };
            let bar = super::super::bar_start(symbol, class, session, at(utc).as_second(), tf);
            jiff::Timestamp::from_second(bar)
                .expect("an instant")
                .to_string()
        };
        let (h1, h4) = (Timeframe::OneHour, Timeframe::FourHour);
        // ES 4h: Mon 22:00Z, Tue 02, 06, 10, 14, 18 (cut short by the 21:00Z
        // close); the next session restarts at 22:00Z.
        assert_eq!(
            start("ESZ26", Extended, "2026-09-15T13:59:00Z", h4),
            "2026-09-15T10:00:00Z"
        );
        assert_eq!(
            start("ESZ26", Extended, "2026-09-15T14:45:00Z", h4),
            "2026-09-15T14:00:00Z"
        );
        assert_eq!(
            start("ESZ26", Extended, "2026-09-15T20:30:00Z", h4),
            "2026-09-15T18:00:00Z"
        );
        assert_eq!(
            start("ESZ26", Extended, "2026-09-15T22:30:00Z", h4),
            "2026-09-15T22:00:00Z"
        );
        // ES 1h: on the ET hour from the 18:00 open.
        assert_eq!(
            start("ESZ26", Extended, "2026-09-15T22:59:00Z", h1),
            "2026-09-15T22:00:00Z"
        );
        assert_eq!(
            start("ESZ26", Extended, "2026-09-15T20:59:00Z", h1),
            "2026-09-15T20:00:00Z"
        );
        // BTC 4h: 00, 04, 08, 12, 16, 20 UTC.
        assert_eq!(
            start("BTC/USD", Regular, "2026-09-20T13:30:00Z", h4),
            "2026-09-20T12:00:00Z"
        );
        assert_eq!(
            start("BTC/USD", Regular, "2026-09-20T00:00:00Z", h4),
            "2026-09-20T00:00:00Z"
        );
        // SPY 1h, RTH: 09:30 (13:30Z), 10:30, … 15:30 cut short by 16:00.
        assert_eq!(
            start("SPY", Regular, "2026-09-15T13:30:00Z", h1),
            "2026-09-15T13:30:00Z"
        );
        assert_eq!(
            start("SPY", Regular, "2026-09-15T14:45:00Z", h1),
            "2026-09-15T14:30:00Z"
        );
        assert_eq!(
            start("SPY", Regular, "2026-09-15T19:59:00Z", h1),
            "2026-09-15T19:30:00Z"
        );
        // SPY 1h with extended hours: from 04:00 (08:00Z), on the hour.
        assert_eq!(
            start("SPY", Extended, "2026-09-15T14:45:00Z", h1),
            "2026-09-15T14:00:00Z"
        );
        assert_eq!(
            start("SPY", Extended, "2026-09-15T08:00:00Z", h1),
            "2026-09-15T08:00:00Z"
        );
    }

    /// One calendar read serves a session's run of bars; the next session's
    /// first bar opens a new period.
    #[test]
    fn aggregating_through_session_opens_restarts_at_each_open() {
        let minute = |utc| OHLCV {
            time: at(utc).as_second(),
            open: d(1.0),
            high: d(1.0),
            low: d(1.0),
            close: d(1.0),
            volume: d(1.0),
            vwap: None,
            ..OHLCV::default()
        };
        let bars = [
            "2026-09-15T20:58:00Z",
            "2026-09-15T20:59:00Z",
            "2026-09-15T22:00:00Z",
        ]
        .map(minute);
        let out = taji_types::aggregate_from(
            &bars,
            Timeframe::FourHour,
            super::super::session_opens(
                "ESZ26",
                InstrumentClass::Future,
                taji_brokerage::EquitySession::Extended,
            ),
        );
        let times: Vec<i64> = out.iter().map(|bar| bar.time).collect();
        assert_eq!(
            times,
            [
                at("2026-09-15T18:00:00Z").as_second(),
                at("2026-09-15T22:00:00Z").as_second()
            ]
        );
        assert_eq!(out[0].volume, d(2.0));
    }

    /// Each class's own session: Globex's runs 18:00 ET to the next 17:00 and
    /// dates by its close; crypto's is the UTC day.
    #[test]
    fn the_trade_session_is_the_classs_own() {
        // Tue 2026-09-15 19:00 EDT.
        assert_eq!(
            trade_session("ESZ26", InstrumentClass::Future, at("2026-09-15T23:00:00Z")),
            Some(Session {
                open: at("2026-09-15T22:00:00Z").as_second(),
                close: at("2026-09-16T21:00:00Z").as_second(),
                date: at("2026-09-16T00:00:00Z").as_second(),
            }),
        );
        // Sat 2026-09-19 noon EDT.
        assert_eq!(
            trade_session("ESZ26", InstrumentClass::Future, at("2026-09-19T16:00:00Z")),
            None
        );
        assert_eq!(
            trade_session(
                "BTC/USD",
                InstrumentClass::Crypto,
                at("2026-09-20T02:00:00Z")
            ),
            Some(Session {
                open: at("2026-09-20T00:00:00Z").as_second(),
                close: at("2026-09-21T00:00:00Z").as_second(),
                date: at("2026-09-20T00:00:00Z").as_second(),
            }),
        );
        let tuesday = jiff::Timestamp::from_second(MINUTE).expect("an instant");
        let (open, close) = super::super::session_bounds(MINUTE).expect("a session day");
        assert_eq!(
            trade_session("AAPL", InstrumentClass::Equity, tuesday),
            Some(Session {
                open,
                close,
                date: at("2026-09-15T00:00:00Z").as_second(),
            }),
        );
    }

    #[test]
    fn trade_live_follows_the_classs_session() {
        assert!(trade_live(
            "BTC/USD",
            InstrumentClass::Crypto,
            at("2026-09-20T15:00:00Z")
        ));
        // Fri 2026-09-18 17:30 EDT.
        assert!(!trade_live(
            "ESZ26",
            InstrumentClass::Future,
            at("2026-09-18T21:30:00Z")
        ));
        // Tue 2026-09-15 21:00 EDT.
        assert!(!trade_live(
            "AAPL",
            InstrumentClass::Equity,
            at("2026-09-16T01:00:00Z")
        ));
    }

    /// A forex pair trades Sun 17:00 to Fri 17:00 New York, round the clock:
    /// Wed 03:00 and Sun 17:00 EST live, Fri 17:00 to Sun 16:59 dark.
    #[test]
    fn a_forex_pair_trades_the_forex_week() {
        let live = |ts| trade_live("EUR/USD", InstrumentClass::Forex, at(ts));
        assert!(live("2026-11-04T08:00:00Z"));
        assert!(live("2026-11-06T21:59:00Z"));
        assert!(!live("2026-11-06T22:00:00Z"));
        assert!(!live("2026-11-07T15:00:00Z"));
        assert!(!live("2026-11-08T21:59:00Z"));
        assert!(live("2026-11-08T22:00:00Z"));
    }

    /// Globex dark on a full-closure holiday, halted early on a shortened one
    /// and on an NYSE half day, and reopening at 18:00 ET for the next date.
    #[test]
    fn a_futures_session_keeps_the_cme_holidays() {
        let live = |ts| trade_live("ESZ26", InstrumentClass::Future, at(ts));
        // Christmas, Fri 2026-12-25 10:00 EST.
        assert!(!live("2026-12-25T15:00:00Z"));
        assert_eq!(
            trade_session("ESZ26", InstrumentClass::Future, at("2026-12-25T15:00:00Z")),
            None
        );
        // Christmas Eve, an NYSE half day: 13:00 EST trades, 13:15 does not.
        assert!(live("2026-12-24T18:00:00Z"));
        assert!(!live("2026-12-24T18:15:00Z"));
        // Thanksgiving, Thu 2026-11-26: trades to 13:00 EST.
        assert!(live("2026-11-26T17:59:00Z"));
        assert!(!live("2026-11-26T18:00:00Z"));
        // The day after reopens 18:00 EST Thursday.
        assert!(live("2026-11-26T23:00:00Z"));
        // New Year's Day 2027 and Good Friday 2027 (03-26) are dark.
        assert!(!live("2027-01-01T15:00:00Z"));
        assert!(!live("2027-03-26T14:00:00Z"));
        // 2027-01-04 Monday's session opens Sunday 18:00 EST.
        assert!(live("2027-01-03T23:30:00Z"));
    }

    /// Each root's own Globex hours: grains pause 08:45-09:30 ET and close
    /// 14:20; bitcoin trades the weekend into Monday's session but for
    /// Saturday 03:00-05:00; crude keeps the equity-index hours.
    #[test]
    fn a_futures_session_is_its_roots() {
        // Tue 2026-09-15, EDT.
        assert_eq!(
            trade_session("ZCZ26", InstrumentClass::Future, at("2026-09-15T13:00:00Z")),
            None
        );
        assert_eq!(
            trade_session("ZCZ26", InstrumentClass::Future, at("2026-09-15T18:00:00Z")),
            Some(Session {
                open: at("2026-09-15T00:00:00Z").as_second(),
                close: at("2026-09-15T18:20:00Z").as_second(),
                date: at("2026-09-15T00:00:00Z").as_second(),
            }),
        );
        assert_eq!(
            trade_session("ZCZ26", InstrumentClass::Future, at("2026-09-15T19:00:00Z")),
            None
        );
        // Sat 2026-09-19 12:00 and 04:00 EDT.
        assert_eq!(
            trade_session(
                "BTCZ26",
                InstrumentClass::Future,
                at("2026-09-19T16:00:00Z")
            ),
            Some(Session {
                open: at("2026-09-18T21:02:00Z").as_second(),
                close: at("2026-09-21T21:00:00Z").as_second(),
                date: at("2026-09-21T00:00:00Z").as_second(),
            }),
        );
        assert_eq!(
            trade_session(
                "BTCZ26",
                InstrumentClass::Future,
                at("2026-09-19T08:00:00Z")
            ),
            None
        );
        assert_eq!(
            trade_session(
                "BTCZ26",
                InstrumentClass::Future,
                at("2026-09-18T21:01:00Z")
            ),
            None
        );
        for ts in [
            "2026-09-15T23:00:00Z",
            "2026-09-15T21:30:00Z",
            "2026-09-19T16:00:00Z",
            "2026-11-26T17:59:00Z",
            "2026-11-26T18:00:00Z",
        ] {
            assert_eq!(
                trade_session("CLZ26", InstrumentClass::Future, at(ts)),
                trade_session("ESZ26", InstrumentClass::Future, at(ts)),
                "{ts}"
            );
        }
    }

    fn day(date: &str) -> i64 {
        at(&format!("{date}T00:00:00Z")).as_second()
    }

    /// A daily bar stops forming at its instrument's session close, not at the
    /// next midnight.
    #[test]
    fn an_equity_daily_bar_forms_until_the_session_close() {
        let daily = |bar, now| {
            forming(
                "AAPL",
                InstrumentClass::Equity,
                Timeframe::Daily,
                bar,
                at(now),
            )
        };
        // Tue 2026-09-15, a full day: 16:00 EDT is 20:00Z.
        let tuesday = day("2026-09-15");
        assert!(daily(tuesday, "2026-09-15T19:59:00Z"));
        assert!(!daily(tuesday, "2026-09-15T20:00:00Z"));
        // A vendor's own stamp inside the date, read in the pre-market.
        assert!(daily(tuesday + 4 * 3600, "2026-09-15T12:00:00Z"));
        assert!(!daily(day("2026-09-14"), "2026-09-15T12:00:00Z"));
        // The day after Thanksgiving closes at 13:00 EST, 18:00Z.
        let half = day("2026-11-27");
        assert!(daily(half, "2026-11-27T17:59:00Z"));
        assert!(!daily(half, "2026-11-27T18:00:00Z"));
    }

    #[test]
    fn a_week_and_a_month_form_until_their_last_session_closes() {
        let equity = |tf, bar, now| forming("AAPL", InstrumentClass::Equity, tf, bar, at(now));
        let week = day("2026-09-14");
        assert!(equity(Timeframe::Weekly, week, "2026-09-15T23:00:00Z"));
        assert!(equity(Timeframe::Weekly, week, "2026-09-18T19:59:00Z"));
        assert!(!equity(Timeframe::Weekly, week, "2026-09-18T20:00:00Z"));
        let month = day("2026-09-01");
        assert!(equity(Timeframe::Monthly, month, "2026-09-30T19:59:00Z"));
        assert!(!equity(Timeframe::Monthly, month, "2026-09-30T20:00:00Z"));
    }

    /// A future's daily bar forms until its Globex session ends, 17:00 ET,
    /// not the next UTC midnight; crypto's is the UTC day.
    #[test]
    fn a_future_and_a_crypto_daily_bar_form_over_their_own_sessions() {
        let future = |bar, now| {
            forming(
                "ESZ26",
                InstrumentClass::Future,
                Timeframe::Daily,
                bar,
                at(now),
            )
        };
        let (tuesday, wednesday) = (day("2026-09-15"), day("2026-09-16"));
        assert!(future(tuesday, "2026-09-15T20:59:59Z"));
        assert!(!future(tuesday, "2026-09-15T21:00:00Z"));
        assert!(!future(tuesday, "2026-09-15T22:00:00Z"));
        assert!(future(wednesday, "2026-09-15T23:00:00Z"));
        assert!(!future(wednesday, "2026-09-16T21:00:00Z"));
        let crypto = |bar, now| {
            forming(
                "BTC/USD",
                InstrumentClass::Crypto,
                Timeframe::Daily,
                bar,
                at(now),
            )
        };
        assert!(crypto(tuesday, "2026-09-15T23:59:59Z"));
        assert!(!crypto(tuesday, "2026-09-16T00:00:00Z"));
    }

    /// Each class's daily bar ends at its own session's end: an equity's
    /// 16:00 ET, a half day's 13:00, a future's Globex 17:00 ET (early halts
    /// too) and a pair's or a holiday's next 00:00 UTC, whatever the bar's
    /// stamp inside its date.
    #[test]
    fn the_session_end_is_the_classs_daily_close() {
        let end = |symbol, class, bar| session_end(symbol, class, bar);
        let tuesday = day("2026-09-15");
        let equity = InstrumentClass::Equity;
        assert_eq!(
            end("AAPL", equity, tuesday + 4 * 3600),
            at("2026-09-15T20:00:00Z").as_second()
        );
        assert_eq!(
            end("AAPL", equity, day("2026-11-27")),
            at("2026-11-27T18:00:00Z").as_second()
        );
        assert_eq!(end("AAPL", equity, day("2026-12-25")), day("2026-12-26"));
        let future = InstrumentClass::Future;
        assert_eq!(
            end("ESZ26", future, tuesday),
            at("2026-09-15T21:00:00Z").as_second()
        );
        assert_eq!(
            end("ESZ26", future, day("2026-11-26")),
            at("2026-11-26T18:00:00Z").as_second()
        );
        assert_eq!(
            end("BTC/USD", InstrumentClass::Crypto, tuesday),
            day("2026-09-16")
        );
    }

    #[test]
    fn an_intraday_bar_forms_until_its_bucket_ends() {
        let equity = |tf, bar, now| {
            let now = jiff::Timestamp::from_second(now).expect("an instant");
            forming("AAPL", InstrumentClass::Equity, tf, bar, now)
        };
        assert!(equity(Timeframe::OneMinute, MINUTE, MINUTE + 59));
        assert!(!equity(Timeframe::OneMinute, MINUTE, MINUTE + 60));
        let five = bar_start(MINUTE, Timeframe::FiveMinute);
        assert!(equity(Timeframe::FiveMinute, five, five + 299));
        assert!(!equity(Timeframe::FiveMinute, five, five + 300));
    }

    /// 09:30 ET, the session's open and a 5m bucket's start.
    const OPEN: i64 = MINUTE - 60;

    /// AAPL's regular-session 5m fold, opened at `opened`.
    fn five(opened: i64) -> Fold {
        Fold::new(
            "AAPL".into(),
            InstrumentClass::Equity,
            EquitySession::Regular,
            Timeframe::FiveMinute,
            0,
            opened,
        )
    }

    /// Each close in `events`: its window, and whether confirmed.
    fn closed_as(events: &[FeedEvent]) -> Vec<(i64, bool)> {
        events
            .iter()
            .filter_map(|e| match e {
                FeedEvent::Closed { bar, confirmed } => Some((bar.time, *confirmed)),
                _ => None,
            })
            .collect()
    }

    /// Schwab's tape at a bucket's end: its last minute forming, the next
    /// minute's first trade, the clock's close of the last minute, then its
    /// own close 3 s late. The bucket closes unconfirmed on the clock and
    /// again, confirmed, on that close.
    #[test]
    fn a_bucket_waits_for_its_last_minutes_late_vendor_close() {
        let end = OPEN + 300;
        let mut relay = RelayState::new(60, false, 0, i64::MIN);
        let mut fold = five(OPEN - 10);
        let mut tape: Vec<(BarEvent, i64)> = (0..4)
            .map(|m| (live(OPEN + 60 * m, 1.0, true), OPEN + 60 * m + 61))
            .collect();
        tape.push((live(OPEN + 240, 4.0, false), OPEN + 250));
        tape.push((live(end, 5.0, false), end + 1));
        let mut out: Vec<FeedEvent> = tape
            .iter()
            .flat_map(|(event, now)| relay_step(&mut relay, event, *now))
            .flat_map(|minute| fold.step(&minute))
            .collect();
        for minute in relay_due(&mut relay, end + CLOSE_GRACE_S) {
            out.extend(fold.step(&minute));
        }
        for minute in relay_step(&mut relay, &live(OPEN + 240, 4.5, true), end + 3) {
            out.extend(fold.step(&minute));
        }
        assert_eq!(closed_as(&out), [(OPEN, false), (OPEN, true)], "{out:?}");
        assert!(
            out.iter().any(
                |e| matches!(e, FeedEvent::Closed { bar, confirmed: true } if bar.close == d(4.5))
            ),
            "{out:?}"
        );
    }

    /// A promoting upstream's vendor close landing after the clock's: the
    /// clock closes unconfirmed, the vendor's close confirms, once, and the
    /// next window's frame closes nothing again.
    #[test]
    fn a_promoting_upstreams_late_vendor_close_confirms_after_the_clock() {
        let mut state = RelayState::new(60, true, 0, i64::MIN);
        let end = MINUTE + 60;
        let _ = relay_step(&mut state, &live(MINUTE, 1.0, false), MINUTE + 30);
        assert_eq!(
            relay_due(&mut state, end + CLOSE_GRACE_S),
            vec![partial(bar(MINUTE, 1.0))]
        );
        let close = live(MINUTE, 1.5, true);
        assert_eq!(
            relay_step(&mut state, &close, end + 3),
            vec![FeedEvent::closed(bar(MINUTE, 1.5))]
        );
        assert!(
            relay_step(&mut state, &close, end + 4).is_empty(),
            "re-sent"
        );
        assert_eq!(
            relay_step(&mut state, &live(MINUTE + 60, 2.0, false), end + 5),
            vec![FeedEvent::Forming(bar(MINUTE + 60, 2.0))]
        );
    }

    /// A window no vendor close reaches: the clock closes it unconfirmed, a
    /// late frame is held but not forwarded, the clock closes it once, and
    /// the next window's frame, however late, confirms it on that frame.
    #[test]
    fn a_window_no_vendor_close_reaches_is_confirmed_by_the_next_windows_frame() {
        let mut state = RelayState::new(60, true, 0, i64::MIN);
        let end = MINUTE + 60;
        let _ = relay_step(&mut state, &live(MINUTE, 1.0, false), MINUTE + 30);
        assert_eq!(
            relay_due(&mut state, end + CLOSE_GRACE_S),
            vec![partial(bar(MINUTE, 1.0))]
        );
        assert!(relay_step(&mut state, &live(MINUTE, 1.2, false), end + 4).is_empty());
        assert!(relay_due(&mut state, end + 600).is_empty(), "closed once");
        assert_eq!(
            relay_step(&mut state, &live(MINUTE + 600, 2.0, false), end + 600),
            vec![
                FeedEvent::closed(bar(MINUTE, 1.2)),
                FeedEvent::Forming(bar(MINUTE + 600, 2.0)),
            ]
        );
    }

    /// A bucket closed unconfirmed whose last minute is never confirmed is
    /// let go on the first confirmed minute past its end, closing nothing.
    #[test]
    fn a_bucket_closed_unconfirmed_is_let_go_once_a_later_minute_confirms() {
        let mut fold = five(OPEN - 10);
        let mut out: Vec<FeedEvent> = (0..4)
            .flat_map(|m| fold.step(&FeedEvent::closed(bar(OPEN + 60 * m, 1.0))))
            .collect();
        out.extend(fold.step(&partial(bar(OPEN + 240, 1.0))));
        assert_eq!(closed_as(&out), [(OPEN, false)]);
        let out = fold.step(&FeedEvent::closed(bar(OPEN + 300, 1.0)));
        assert!(closed_as(&out).is_empty(), "{out:?}");
        assert!(!fold.buckets.contains_key(&OPEN));
    }

    /// A bucket begun before the fold opened lacks the minutes before then:
    /// it closes unconfirmed; the next, watched whole, confirmed.
    #[test]
    fn a_bucket_begun_before_the_fold_opened_closes_unconfirmed() {
        let mut fold = five(OPEN + 100);
        let out: Vec<FeedEvent> = (2..10)
            .flat_map(|m| fold.step(&FeedEvent::closed(bar(OPEN + 60 * m, 1.0))))
            .collect();
        assert_eq!(closed_as(&out), [(OPEN, false), (OPEN + 300, true)]);
    }

    /// A frame heard late is no lag the wire keeps: the next window's
    /// deadline is its own end plus the grace.
    #[test]
    fn a_late_frame_moves_no_later_deadline() {
        let mut state = RelayState::new(60, true, 0, i64::MIN);
        let _ = relay_step(&mut state, &live(MINUTE, 1.0, false), MINUTE + 70);
        let _ = relay_step(&mut state, &live(MINUTE + 60, 2.0, false), MINUTE + 71);
        assert_eq!(state.due(), Some(MINUTE + 120 + CLOSE_GRACE_S));
    }

    /// An Alpaca stock's minute is sealed only at the next print: a quiet
    /// minute closes unconfirmed at its end plus the grace, and its seal
    /// follows as the confirmed close, on the seal's own values, once. The
    /// wait moves no later deadline.
    #[test]
    fn a_quiet_minute_closes_unconfirmed_and_its_seal_follows() {
        let mut state = RelayState::new(60, false, 0, i64::MIN);
        let end = MINUTE + 60;
        let _ = relay_step(&mut state, &live(MINUTE, 1.0, false), MINUTE + 30);
        assert!(relay_due(&mut state, end + CLOSE_GRACE_S - 1).is_empty());
        assert_eq!(
            relay_due(&mut state, end + CLOSE_GRACE_S),
            vec![partial(bar(MINUTE, 1.0))]
        );
        let seal = OHLCV {
            vwap: Some(d(1.1)),
            ..bar(MINUTE, 1.2)
        };
        let sealed = BarEvent::Live(BarSnapshot {
            symbol: "AAPL".into(),
            timeframe: Timeframe::OneMinute,
            bar: seal,
            is_closed: true,
        });
        assert_eq!(
            relay_step(&mut state, &sealed, end + 200),
            vec![FeedEvent::closed(seal)]
        );
        let next = MINUTE + 240;
        let _ = relay_step(&mut state, &live(next, 2.0, false), end + 200);
        assert!(
            relay_step(&mut state, &sealed, end + 201).is_empty(),
            "a re-sent seal"
        );
        assert_eq!(state.due(), Some(next + 60 + CLOSE_GRACE_S));
    }

    /// A plan whose frames land 900 s late holds each window its end plus
    /// the grace and the delay, so its last frames still land.
    #[test]
    fn a_delayed_plan_holds_each_window_its_delay() {
        let mut state = RelayState::new(60, true, 900, i64::MIN);
        let end = MINUTE + 60;
        let _ = relay_step(&mut state, &live(MINUTE, 1.0, false), MINUTE + 910);
        let _ = relay_step(&mut state, &live(MINUTE, 1.5, false), MINUTE + 959);
        assert_eq!(state.due(), Some(end + 900 + CLOSE_GRACE_S));
        assert!(relay_due(&mut state, end + 900 + CLOSE_GRACE_S - 1).is_empty());
        assert_eq!(
            relay_due(&mut state, end + 900 + CLOSE_GRACE_S),
            vec![partial(bar(MINUTE, 1.5))]
        );
    }

    /// A re-dial inside a window: its clock close is unconfirmed, the
    /// reconnect's seam confirms it and the window after, and a window begun
    /// once the socket was back closes unconfirmed on the clock and confirmed
    /// on the next window's frame.
    #[test]
    fn a_dial_inside_a_window_leaves_its_clock_close_unconfirmed_and_the_vendor_confirms_it() {
        let mut state = RelayState::new(60, true, 0, i64::MIN);
        let _ = relay_step(&mut state, &live(MINUTE, 1.0, false), MINUTE + 10);
        state.saw(MINUTE + 30, true);
        assert_eq!(
            relay_due(&mut state, MINUTE + 60 + CLOSE_GRACE_S),
            vec![partial(bar(MINUTE, 1.0))]
        );
        state.saw(MINUTE + 80, false);
        let seam = BarEvent::Seam(vec![bar(MINUTE, 1.5), bar(MINUTE + 60, 2.0)]);
        assert_eq!(
            relay_step(&mut state, &seam, MINUTE + 121),
            vec![
                FeedEvent::closed(bar(MINUTE, 1.5)),
                FeedEvent::closed(bar(MINUTE + 60, 2.0))
            ]
        );
        let _ = relay_step(&mut state, &live(MINUTE + 120, 3.0, false), MINUTE + 122);
        assert_eq!(
            relay_due(&mut state, MINUTE + 180 + CLOSE_GRACE_S),
            vec![partial(bar(MINUTE + 120, 3.0))]
        );
        assert_eq!(
            relay_step(&mut state, &live(MINUTE + 180, 4.0, false), MINUTE + 190),
            vec![
                FeedEvent::closed(bar(MINUTE + 120, 3.0)),
                FeedEvent::Forming(bar(MINUTE + 180, 4.0)),
            ]
        );
    }

    /// The fold's clock beating the 1m wire's clock close of the bucket's
    /// forming last minute closes nothing: that close, when it lands, closes
    /// the bucket unconfirmed, and the next minute's frame, confirming the
    /// last minute, closes it again, confirmed, on its values.
    #[test]
    fn the_fold_clock_waits_for_its_newest_minutes_close() {
        let end = OPEN + 300;
        let mut relay = RelayState::new(60, true, 0, i64::MIN);
        let mut fold = five(OPEN - 10);
        let mut tape: Vec<(BarEvent, i64)> = (0..4)
            .map(|m| (live(OPEN + 60 * m, 1.0, true), OPEN + 60 * m + 61))
            .collect();
        tape.push((live(OPEN + 240, 4.0, false), OPEN + 250));
        for (event, now) in &tape {
            for minute in relay_step(&mut relay, event, *now) {
                let _ = fold.step(&minute);
            }
        }
        assert_eq!(fold.due(), None);
        assert!(fold.due_close(end + CLOSE_GRACE_S + 1).is_empty());
        let out: Vec<FeedEvent> = relay_due(&mut relay, end + CLOSE_GRACE_S)
            .iter()
            .flat_map(|minute| fold.step(minute))
            .collect();
        assert_eq!(closed_as(&out), [(OPEN, false)], "{out:?}");
        let out: Vec<FeedEvent> = relay_step(&mut relay, &live(end, 5.0, false), end + 3)
            .iter()
            .flat_map(|minute| fold.step(minute))
            .collect();
        assert!(
            matches!(out[..], [FeedEvent::Closed { bar, confirmed: true }, FeedEvent::Forming(next)] if bar.time == OPEN && bar.close == d(4.0) && next.time == end),
            "{out:?}"
        );
        assert_eq!(fold.due(), None);
    }

    /// A 1 s wire's window is its second: the clock closes it at its start
    /// plus one plus the grace, and a seam's current second stays forming.
    #[test]
    fn a_one_second_window_closes_on_its_own_width() {
        let mut state = RelayState::new(1, false, 0, i64::MIN);
        let seam = BarEvent::Seam(vec![bar(OPEN, 1.0), bar(OPEN + 1, 2.0)]);
        assert_eq!(closes(&relay_step(&mut state, &seam, OPEN + 1)), [OPEN]);
        let _ = relay_step(&mut state, &live(OPEN + 1, 2.0, false), OPEN + 1);
        assert_eq!(state.due(), Some(OPEN + 1 + 1 + CLOSE_GRACE_S));
        assert_eq!(
            relay_due(&mut state, OPEN + 2 + CLOSE_GRACE_S),
            [partial(bar(OPEN + 1, 2.0))]
        );
    }

    /// A 15 s wire folds off the 1 s wire's closes: its bucket closes,
    /// confirmed, on the close of its fifteenth second.
    #[test]
    fn a_fifteen_second_wire_folds_off_one_second_closes() {
        let fifteen = Timeframe::from_word("15s").expect("a seconds word");
        assert_eq!(base(fifteen), Timeframe::OneSecond);
        let mut fold = Fold::new(
            "AAPL".into(),
            InstrumentClass::Equity,
            EquitySession::Regular,
            fifteen,
            0,
            OPEN - 10,
        );
        let mut out = Vec::new();
        for s in 0..15 {
            out.extend(fold.step(&FeedEvent::closed(bar(OPEN + s, 1.0 + s as f64))));
        }
        let [
            ..,
            FeedEvent::Closed {
                bar,
                confirmed: true,
            },
        ] = out[..]
        else {
            panic!("the bucket did not close on its last second: {out:?}");
        };
        assert_eq!(
            (bar.time, bar.close, bar.volume),
            (OPEN, d(15.0), d(15_000.0))
        );
    }

    /// A fold that lost 1m events to its lagged channel cannot vouch for the
    /// bucket they fell in: it closes unconfirmed, though every minute it
    /// heard closed confirmed.
    #[tokio::test]
    async fn a_lagged_fold_closes_unconfirmed() {
        let end = OPEN + 300;
        // Four kept: minute 0's two events are the ones lost.
        let (minutes_tx, minutes) = broadcast::channel(4);
        let _ = minutes_tx.send(FeedEvent::Forming(bar(OPEN, 1.0)));
        for m in 0..5 {
            let _ = minutes_tx.send(FeedEvent::closed(bar(OPEN + 60 * m, 1.0)));
        }
        drop(minutes_tx);
        let (tx, mut out) = broadcast::channel(16);
        let ended = fold_relay(minutes, five(OPEN - 10), tx, &Delivered::default(), || {
            end + 3
        })
        .await;
        assert!(ended.is_err(), "the 1m wire ended");
        let mut heard = Vec::new();
        while let Ok(event) = out.try_recv() {
            heard.push(event);
        }
        assert_eq!(closed_as(&heard), [(OPEN, false)]);
    }
}
