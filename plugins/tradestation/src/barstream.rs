//! The bar stream: framing, classification, and the read deadline, in one driver.
//!
//! # What a connect actually looks like
//!
//! Measured over two consecutive connects with `barsback=200`, both identical:
//!
//! ```text
//!   200 history frames  (IsRealtime=false)   <- delivered in ONE wall-clock second
//!     199 BarStatus=Closed
//!       1 BarStatus=Open, IsEndOfHistory=true  <- the currently FORMING bar
//!   then live frames    (IsRealtime=true)
//!     the first of which REPEATS the boundary timestamp
//! ```
//!
//! Three consequences, each of which this module enforces rather than documents:
//!
//! 1. **Classify on `IsRealtime`.** It was false on every one of 400 replayed
//!    frames and true on every live one. `IsEndOfHistory` marks only the last
//!    history frame, so classifying on it would mislabel the other 199.
//! 2. **The boundary frame is not a settled bar.** It carries `BarStatus: Open`.
//!    Treating "end of history" as "last complete bar" stores a truncated minute
//!    as final.
//! 3. **The burst repeats on every reconnect.** Two connects 74 s apart shared 199
//!    of 200 history bars. A consumer that appends re-ingests all of them, so
//!    continuity is the watermark's job
//!    ([`GapTracker`](crate::reconnect::GapTracker)), never the stream's.

use std::time::Duration;

use crate::bars::{Bar, Phase};
use crate::error::{Result, TsError};
use crate::stamp::BarUnit;
use crate::stream::{Frame, FrameReader};

/// Whether the read deadline is currently armed.
///
/// An explicit constructor choice rather than a default, because both answers are
/// wrong in some context and neither is safe to assume. Always-armed fires every
/// session at the 21:00–22:00Z halt, which returns no bars at all; never-armed
/// reproduces the 161-second blindness the half-open measurement found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionGate {
    /// Armed at all times. Correct only for a continuously-traded instrument with
    /// no scheduled break -- which NQ is **not**.
    AlwaysArmed,
    /// The caller owns a calendar and toggles the gate. The only correct choice
    /// for futures.
    CallerManaged { in_session: bool },
}

impl SessionGate {
    fn armed(self) -> bool {
        match self {
            SessionGate::AlwaysArmed => true,
            SessionGate::CallerManaged { in_session } => in_session,
        }
    }
}

/// One event from the stream.
#[derive(Debug, Clone, PartialEq)]
pub enum BarEvent {
    /// A replayed history bar. Already held by anything with a watermark.
    Replay(Bar),
    /// The last replayed frame -- **a forming bar**, carried so the consumer can
    /// see the boundary. Never settled.
    HistoryBoundary(Bar),
    /// A live bar. Settled only if [`Bar::is_final`].
    Live(Bar),
}

impl BarEvent {
    #[must_use]
    pub fn bar(&self) -> &Bar {
        match self {
            BarEvent::Replay(b) | BarEvent::HistoryBoundary(b) | BarEvent::Live(b) => b,
        }
    }
}

/// A live bar-stream session over one HTTP response.
pub struct BarStreamSession {
    resp: reqwest::Response,
    reader: FrameReader,
    unit: BarUnit,
    read_deadline: Duration,
    gate: SessionGate,
    delivered: u64,
    live_delivered: u64,
    seen_boundary: bool,
}

impl std::fmt::Debug for BarStreamSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BarStreamSession")
            .field("delivered", &self.delivered)
            .field("live_delivered", &self.live_delivered)
            .field("seen_boundary", &self.seen_boundary)
            .field("deadline_armed", &self.gate.armed())
            .finish_non_exhaustive()
    }
}

impl BarStreamSession {
    #[must_use]
    pub fn new(
        resp: reqwest::Response,
        unit: BarUnit,
        read_deadline: Duration,
        gate: SessionGate,
    ) -> Self {
        Self {
            resp,
            reader: FrameReader::new(),
            unit,
            read_deadline,
            gate,
            delivered: 0,
            live_delivered: 0,
            seen_boundary: false,
        }
    }

    /// Every frame parsed so far, replay burst included. Observability; NOT the
    /// reconnect discriminator -- see [`Self::live_delivered`] for why.
    #[must_use]
    pub fn delivered(&self) -> u64 {
        self.delivered
    }

    /// Frames delivered from the LIVE phase only -- the reconnect policy's
    /// discriminator between "this connect made progress" and "this connect
    /// achieved nothing".
    ///
    /// # Why the replay burst must not count
    ///
    /// Every connect and reconnect asks for a history burst, and the vendor serves
    /// it before any live frame.
    /// So a connect that opens AT ALL delivers frames, and a reconnect policy
    /// keyed on [`Self::delivered`] finds every connect productive: it resets
    /// `consecutive_failures` every time and the exponential backoff never
    /// engages. A stream that opens, replays and dies then spins at full speed -- each iteration also firing a REST gap fill, against
    /// a vendor that asked this crate to reduce request load.
    ///
    /// Replay bars are not progress: the caller already had them. Only a live
    /// frame is evidence this connect achieved something the last one did not.
    /// The history-boundary marker does not count either -- it marks the END of
    /// the burst, which is still not new data.
    #[must_use]
    pub fn live_delivered(&self) -> u64 {
        self.live_delivered
    }

    /// Update the session gate as the calendar moves.
    pub fn set_in_session(&mut self, in_session: bool) {
        if let SessionGate::CallerManaged { .. } = self.gate {
            self.gate = SessionGate::CallerManaged { in_session };
        }
    }

    /// Next batch of events, or `Ok(None)` when the stream ends.
    ///
    /// One network read yields zero or more events: a chunk may complete several
    /// frames, one frame, or none at all.
    pub async fn next_batch(&mut self) -> Result<Option<Vec<BarEvent>>> {
        loop {
            let chunk = if self.gate.armed() {
                match tokio::time::timeout(self.read_deadline, self.resp.chunk()).await {
                    Ok(r) => r?,
                    Err(_) => {
                        return Err(TsError::StreamStalled {
                            elapsed_secs: self.read_deadline.as_secs(),
                        });
                    }
                }
            } else {
                self.resp.chunk().await?
            };

            let Some(bytes) = chunk else {
                // End of stream. Any buffered tail is half a frame whose other
                // half died with the connection -- dropped, never parsed.
                self.reader.reset();
                return Ok(None);
            };

            let frames = self.reader.push(&bytes)?;
            if frames.is_empty() {
                continue;
            }

            let mut out = Vec::with_capacity(frames.len());
            for f in frames {
                let v = match f {
                    Frame::Data(v) => v,
                    // An expired token arrives here, on an HTTP 200 stream.
                    Frame::Control {
                        status, message, ..
                    } => {
                        return Err(TsError::StreamControl { status, message });
                    }
                };
                // The second split: `stream::Frame::classify` separates only control from
                // data, so a keepalive reaches here. Its `Timestamp` casing is not the bar's
                // `TimeStamp`, verbatim from the server:
                //
                //     {"Heartbeat":1,"Timestamp":"2026-08-06T23:05:54Z"}
                //
                // Decoded as a bar it fails, and an Err ends the stream, so every heartbeat on
                // an idle instrument would spend a reconnect. Skipped, NOT counted: a keepalive
                // must not touch `delivered` or `live_delivered`, or a stream that produced no
                // data would look healthy to the reconnect policy.
                if v.get("Heartbeat").is_some() {
                    continue;
                }
                let bar = Bar::from_json(&v, self.unit)?;
                self.delivered += 1;
                let ev = if bar.is_end_of_history {
                    self.seen_boundary = true;
                    BarEvent::HistoryBoundary(bar)
                } else {
                    match bar.phase {
                        Phase::Replay => BarEvent::Replay(bar),
                        Phase::Live => {
                            self.live_delivered += 1;
                            BarEvent::Live(bar)
                        }
                    }
                };
                out.push(ev);
            }
            return Ok(Some(out));
        }
    }
}

/// Call [`BarStreamSession::next_batch`], keeping the in-session read-deadline
/// gate refreshed on a CLOCK rather than only when a bar arrives.
///
/// # The mechanism this closes
///
/// [`SessionGate::CallerManaged`] is seeded at connect from the caller's calendar.
/// A connect that lands while the venue is shut therefore starts DISARMED, and if
/// the gate is refreshed only where bars are handled, nothing re-arms it: with no
/// bar traffic at all, neither `Ok(None)` nor `Err` ever fires and
/// [`BarStreamSession::next_batch`] blocks forever. The stream is then never
/// declared dead no matter how long the silence runs — precisely the half-open
/// blindness the read deadline exists to catch.
///
/// The refresh must therefore be **time-driven, not bar-driven**.
///
/// # Why this does NOT unconditionally race `next_batch()`
///
/// An earlier version raced every call against `ticker.tick()` via
/// [`tokio::select!`], whichever fired first. That is wrong whenever the gate is
/// ARMED: `next_batch()`'s own read-deadline timeout is already running, correctly,
/// from the moment THAT call started. Racing it means every winning tick CANCELS
/// the in-flight call and re-issues a fresh one — restarting that internal timeout
/// from zero. If `refresh_every` is shorter than (or close to) `read_deadline`, the
/// timeout never accumulates enough uninterrupted time to fire: a livelock, not a
/// fix. A regression test caught it directly — a deliberately-short tick period
/// against a longer deadline hung past a 5 s bound — before this function reached
/// its current shape.
///
/// The correct split:
///
/// | Gate | Treatment | Why |
/// |---|---|---|
/// | ARMED | awaited directly, never raced | its own timeout is the only one that matters, and interference can only make it strictly worse |
/// | DISARMED | raced against the ticker | no internal timeout exists to lose, so cancelling costs nothing |
///
/// The gate is applied (`set_in_session`) only on a genuine transition, not on
/// every tick, so an already-armed call in flight is never touched merely because
/// the clock ticked and computed the SAME answer again.
///
/// `in_session_now` is a closure rather than a hardcoded calendar call so the
/// state machine is testable without depending on the wall-clock trading hour.
///
/// # Errors
///
/// Whatever [`BarStreamSession::next_batch`] returns — including
/// [`TsError::StreamStalled`] once the gate re-arms and the deadline fires.
pub async fn next_batch_with_gate_refresh<F>(
    session: &mut BarStreamSession,
    refresh_every: Duration,
    mut in_session_now: F,
) -> Result<Option<Vec<BarEvent>>>
where
    F: FnMut() -> bool,
{
    let mut ticker = tokio::time::interval(refresh_every);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut last_applied: Option<bool> = None;
    loop {
        let desired = in_session_now();
        if last_applied != Some(desired) {
            session.set_in_session(desired);
            last_applied = Some(desired);
        }
        if desired {
            // ARMED: trust `next_batch()`'s own timeout entirely; see this
            // function's doc for why racing it here would be a livelock, not a fix.
            return session.next_batch().await;
        }
        // DISARMED: no internal timeout exists to protect, so race against the
        // ticker to notice a later transition to armed. A bar arriving anyway (the
        // stream is not REQUIRED to be quiet while disarmed) is forwarded normally.
        tokio::select! {
            _ = ticker.tick() => continue,
            batch = session.next_batch() => return batch,
        }
    }
}

/// Build the bar-stream URL; `session` appends `sessiontemplate`.
pub fn stream_url(
    item: &taji_plugin::vendor::brokerage::Subject,
    unit: BarUnit,
    barsback: u32,
    session: Option<crate::bars::SessionTemplate>,
) -> Result<String> {
    if barsback == 0 || barsback > crate::bars::MAX_INTRADAY_BARS {
        return Err(TsError::InvalidRequest(format!(
            "stream barsback {barsback} outside 1..={}",
            crate::bars::MAX_INTRADAY_BARS
        )));
    }
    let mut url = format!(
        "{}?interval={}&unit={}&barsback={barsback}",
        crate::v3_url(&format!(
            "marketdata/stream/barcharts/{}",
            crate::spell(item)?
        )),
        unit.interval,
        unit.unit_param()?
    );
    if let Some(session) = session {
        url.push_str(&format!("&sessiontemplate={}", session.wire_value()));
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn it(text: &str) -> taji_plugin::vendor::brokerage::Subject {
        text.parse().expect("an item")
    }

    #[test]
    fn the_stream_url_is_v3_and_carries_the_bar_shape() {
        let u = stream_url(&it("future:NQU26"), BarUnit::one_minute(), 200, None).unwrap();
        assert_eq!(
            u,
            "https://api.tradestation.com/v3/marketdata/stream/barcharts/NQU26?interval=1&unit=Minute&barsback=200"
        );
        assert_eq!(
            stream_url(
                &it("equity:AAPL"),
                BarUnit::one_minute(),
                1,
                Some(crate::bars::SessionTemplate::UseqPre)
            )
            .unwrap(),
            "https://api.tradestation.com/v3/marketdata/stream/barcharts/AAPL?interval=1&unit=Minute&barsback=1&sessiontemplate=USEQPre"
        );
        assert!(
            u.starts_with("https://api.tradestation.com/v3/marketdata/stream/barcharts/NQU26?")
        );
        assert!(u.contains("interval=1"));
        assert!(u.contains("unit=Minute"));
        assert!(u.contains("barsback=200"));
    }

    #[test]
    fn a_pair_and_an_index_stream_in_the_vendors_spelling() {
        assert_eq!(
            stream_url(&it("crypto:BTC/USD"), BarUnit::one_minute(), 1, None).unwrap(),
            "https://api.tradestation.com/v3/marketdata/stream/barcharts/BTCUSD?interval=1&unit=Minute&barsback=1"
        );
        let index = stream_url(&it("index:$SPX"), BarUnit::one_minute(), 1, None).unwrap();
        assert!(index.contains("/barcharts/$SPX.X?"), "{index}");
    }

    #[test]
    fn an_out_of_range_barsback_is_refused_locally() {
        assert!(stream_url(&it("future:NQU26"), BarUnit::one_minute(), 0, None).is_err());
        assert!(stream_url(&it("future:NQU26"), BarUnit::one_minute(), 57_601, None).is_err());
    }

    #[test]
    fn the_session_gate_must_be_chosen_explicitly_and_toggles_only_when_caller_managed() {
        assert!(SessionGate::AlwaysArmed.armed());
        assert!(!SessionGate::CallerManaged { in_session: false }.armed());
        assert!(SessionGate::CallerManaged { in_session: true }.armed());
    }

    /// With ZERO bar traffic, ever, a connection that starts DISARMED (the exact seed
    /// a connect during a maintenance hour, a full-closure date, or a weekend
    /// produces) must still re-arm from the clock once the calendar transitions, and
    /// the read deadline must then fire.
    ///
    /// A gate refreshed only from inside the caller's `Ok(Some(events))` arm hangs
    /// forever, because a silent connection never reaches that arm. A local TCP
    /// listener sends valid HTTP response headers (so `send()` resolves and hands back
    /// a real `Response`) and then goes silent forever -- the half-open shape where
    /// both sockets are open, nothing arrives, and no error is raised.
    ///
    /// `in_session_now` is driven directly rather than through any calendar, so the
    /// test does not depend on the wall-clock hour it happens to run at.
    ///
    /// It is ALSO the livelock regression: a 20ms tick period against an 80ms read
    /// deadline would hang the old "race unconditionally" shape past the 5s bound.
    #[tokio::test]
    async fn the_gate_rearms_from_a_clock_with_no_bar_traffic_at_all() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicU64, Ordering};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind an ephemeral local port");
        let addr = listener
            .local_addr()
            .expect("local addr of a bound listener");

        // Accept exactly one connection, read its request, write response headers, then
        // hold the socket open without ever writing another byte -- total silence,
        // forever (bounded at 30s only so the task has a deterministic upper bound). The
        // request comes first: hyper fails a send with UnexpectedMessage if bytes reach a
        // connection it has not yet written to.
        let server = tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let (mut sock, _) = listener
                .accept()
                .await
                .expect("accept the one test connection");
            let mut request = Vec::new();
            let mut buf = [0u8; 1024];
            while !request.ends_with(b"\r\n\r\n") {
                let n = sock.read(&mut buf).await.expect("read the test request");
                assert!(n > 0, "the client closed before its request ended");
                request.extend_from_slice(&buf[..n]);
            }
            sock.write_all(
                b"HTTP/1.1 200 OK\r\n\
                content-type: application/vnd.tradestation.streams.v2+json\r\n\
                transfer-encoding: chunked\r\n\
                \r\n",
            )
            .await
            .expect("write the response headers");
            tokio::time::sleep(Duration::from_secs(30)).await;
        });

        let client = reqwest::Client::new();
        let resp = client
            .get(format!("http://{addr}/"))
            .send()
            .await
            .expect("headers-only response must resolve even though the body never arrives");

        let mut session = BarStreamSession::new(
            resp,
            BarUnit::one_minute(),
            Duration::from_millis(80), // short so the test is fast once armed
            SessionGate::CallerManaged { in_session: false },
        );

        // Stays DISARMED for the first 3 evaluations, then flips ARMED -- with ZERO bar
        // traffic ever arriving to trigger a bar-driven refresh.
        let calls = Arc::new(AtomicU64::new(0));
        let calls_in_closure = calls.clone();
        let result = tokio::time::timeout(
            Duration::from_secs(5),
            next_batch_with_gate_refresh(&mut session, Duration::from_millis(20), move || {
                calls_in_closure.fetch_add(1, Ordering::Relaxed) >= 3
            }),
        )
        .await
        .expect(
            "the gate must re-arm and the read deadline must fire well within 5s; a \
             bar-driven-only refresh would hang here FOREVER with zero bar traffic",
        );

        assert!(
            calls.load(Ordering::Relaxed) >= 3,
            "the disarmed branch must have re-evaluated the gate at least 3 times before arming"
        );
        assert!(
            matches!(result, Err(TsError::StreamStalled { .. })),
            "once re-armed, the read deadline must fire and surface StreamStalled: {result:?}"
        );
        server.abort();
    }
}
