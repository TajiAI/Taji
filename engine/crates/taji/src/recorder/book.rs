//! The book and the prints of a taped symbol into `flow.db`
//! ([`taji_trading::hub::flow`]): each live whole-book frame folded by [`Book`], closed every
//! 100 ms into the open minute, and each minute sealed in one transaction as its 100 ms, 1 s
//! and 15 s segments, with a keyframe where its run starts or the minute opens on a
//! [`KEY_EVERY_MS`] boundary; prints are kept as they come and sealed a minute at a time.
//! Buckets go by each update's `ts_init`. A run ends, its watched minutes sealed and its
//! unclosed bucket dropped, on a frame whose feed is not live, a provider change, a stall
//! over [`tape::STALL_S`], `Lost`, `Shut` or the task's end ([`tape::ends`]); the next starts
//! on the next live update.

use std::sync::Arc;
use std::time::Duration;

use arrow::array::{Array, AsArray, RecordBatch};
use arrow::datatypes::Int64Type;
use taji_brokerage::read::{TradeTick, Update, dec_mantissa};
use taji_brokerage::{DataProduct, ProviderId, Subject};
use taji_trading::hub::Feed;
use taji_trading::hub::flow::codec::{Body, Delta, Print};
use taji_trading::hub::flow::db::{Flow, Origin, Run, Segment};
use taji_trading::hub::flow::fold::{Book, roll};
use taji_trading::hub::flow::{KEY_EVERY_MS, TIERS_MS};

use super::tape;

const BUCKET_MS: i64 = TIERS_MS[0];
const MINUTE_MS: i64 = 60_000;
const STALL_MS: i64 = tape::STALL_S * 1_000;
const NS_PER_MS: i64 = 1_000_000;

/// One minute's segments, under their run.
pub type Sealed = (Run, Vec<Segment>);

/// Where a recording's minutes are sealed: `item`'s dataset of `flow.db`, made with its first
/// minute, as the loop that opens a recording never waits on the store's writer.
#[derive(Clone, Debug)]
pub struct Writer {
    pub flow: Arc<Flow>,
    pub product: DataProduct,
    pub item: Subject,
}

impl Writer {
    /// `sealed` in turn, off the runtime's threads and awaited: no queue.
    pub async fn seal(&self, sealed: Vec<Sealed>) {
        if sealed.is_empty() {
            return;
        }
        let Writer {
            flow,
            product,
            item,
        } = self.clone();
        let done = tokio::task::spawn_blocking(move || {
            let dataset = flow.dataset(product, &item)?;
            (sealed.iter()).try_for_each(|(run, segments)| flow.seal(dataset, run, segments))
        })
        .await
        .map_err(|e| e.to_string())
        .and_then(|sealed| sealed);
        if let Err(why) = done {
            log::warn!("recorder: a minute of flow not sealed: {why}");
        }
    }
}

enum Rows {
    Book {
        book: Book,
        /// The open minute's closed buckets.
        rows: Vec<Delta>,
        /// The standing book where the open minute starts, where it takes a keyframe.
        key: Option<Vec<Delta>>,
    },
    Prints(Vec<Print>),
}

/// A run being watched.
struct Open {
    provider: ProviderId,
    /// The open minute's first watched instant.
    minute_ms: i64,
    /// The first bucket not closed.
    open_ms: i64,
    rows: Rows,
}

impl Open {
    /// The open minute's segments through the last closed bucket, then the next minute opened
    /// there; `None` where no bucket of it closed.
    fn seal(&mut self) -> Option<Sealed> {
        let (from_ms, to_ms) = (self.minute_ms, self.open_ms);
        if to_ms <= from_ms {
            return None;
        }
        self.minute_ms = to_ms;
        let segment = |tier_ms, body| Segment {
            tier_ms,
            from_ms,
            to_ms,
            body,
        };
        let segments = match &mut self.rows {
            Rows::Book { book, rows, key } => {
                let rows = std::mem::take(rows);
                let mut segments = Vec::with_capacity(4);
                if let Some(key) = key.take() {
                    segments.push(Segment {
                        tier_ms: 0,
                        from_ms,
                        to_ms: from_ms,
                        body: Body::Key(key),
                    });
                }
                segments.push(segment(TIERS_MS[1], Body::Book(roll(&rows, TIERS_MS[1]))));
                segments.push(segment(TIERS_MS[2], Body::Book(roll(&rows, TIERS_MS[2]))));
                segments.push(segment(TIERS_MS[0], Body::Book(rows)));
                if to_ms % KEY_EVERY_MS == 0 {
                    *key = Some(book.standing(to_ms));
                }
                segments
            }
            Rows::Prints(prints) => {
                // Those of the unclosed bucket, at a run's end, were not watched through.
                let (kept, rest) = std::mem::take(prints)
                    .into_iter()
                    .partition(|p| p.ts_init.div_euclid(NS_PER_MS) < to_ms);
                *prints = rest;
                vec![segment(0, Body::Prints(kept))]
            }
        };
        let run = Run {
            provider: self.provider,
            origin: Origin::Recorded,
            pull: None,
        };
        Some((run, segments))
    }
}

/// One symbol's book (`depth`) or prints (`trades`) cut into sealed minutes.
pub struct Recording {
    product: DataProduct,
    /// The provider of the newest update.
    provider: ProviderId,
    /// Whether the feed has not said it stopped: a prints run opens on a tick only while so.
    live: bool,
    /// The newest instant seen, frame or clock; `None` before the first.
    through_ms: Option<i64>,
    open: Option<Open>,
}

impl Recording {
    /// `product` of a symbol as `provider` opens serving it.
    #[must_use]
    pub fn new(product: DataProduct, provider: ProviderId) -> Self {
        Self {
            product,
            provider,
            live: true,
            through_ms: None,
            open: None,
        }
    }

    /// The minutes `update` seals, then `update` taken in.
    pub fn apply(&mut self, update: &Update) -> Vec<Sealed> {
        match update {
            Update::Batch {
                product: DataProduct::Depth,
                provider,
                batch,
                ..
            } if self.product == DataProduct::Depth && batch.num_rows() > 0 => {
                let Some(at) = stamp(batch) else {
                    return Vec::new();
                };
                let mut sealed = self.watch(at, *provider, at);
                if !live(batch) {
                    sealed.extend(self.end());
                    return sealed;
                }
                let open = self.open.get_or_insert_with(|| Open {
                    provider: *provider,
                    minute_ms: bucket(at),
                    open_ms: bucket(at),
                    rows: Rows::Book {
                        book: Book::new(),
                        rows: Vec::new(),
                        key: Some(Vec::new()),
                    },
                });
                let Rows::Book { book, .. } = &mut open.rows else {
                    unreachable!("a depth recording holds a book");
                };
                if let Err(why) = book.take(batch) {
                    log::warn!("recorder: a depth frame not read: {why}");
                    sealed.extend(self.end());
                }
                sealed
            }
            Update::Trade(tick) if self.product == DataProduct::Trades => {
                let at = tick.ts_init.div_euclid(NS_PER_MS);
                let sealed = self.watch(at, tick.provider, at);
                self.live = true;
                let open = self.open.get_or_insert_with(|| Open {
                    provider: tick.provider,
                    minute_ms: bucket(at),
                    open_ms: bucket(at),
                    rows: Rows::Prints(Vec::new()),
                });
                if let (Rows::Prints(prints), Some(print)) = (&mut open.rows, print(tick)) {
                    prints.push(print);
                }
                sealed
            }
            Update::Lost { .. } | Update::Shut { .. } => {
                self.live = false;
                self.end()
            }
            _ => Vec::new(),
        }
    }

    /// The minutes closed by the clock at `now_ms`, a bucket's margin left for updates in
    /// flight; a prints run opens here while the feed is live.
    pub fn advance(&mut self, now_ms: i64) -> Vec<Sealed> {
        let until = bucket(now_ms - BUCKET_MS);
        let mut sealed = self.watch(now_ms, self.provider, until);
        if self.open.is_none() && self.live && self.product == DataProduct::Trades {
            self.open = Some(Open {
                provider: self.provider,
                minute_ms: until,
                open_ms: until,
                rows: Rows::Prints(Vec::new()),
            });
        }
        sealed.extend(self.close_to(until));
        sealed
    }

    /// The run ended: its open minute sealed through its last closed bucket.
    pub fn end(&mut self) -> Vec<Sealed> {
        (self.open.take())
            .and_then(|mut open| open.seal())
            .into_iter()
            .collect()
    }

    /// `at` seen from `provider`: the run ends over a stall or a provider change, and each
    /// bucket closing at or before `until` is closed.
    fn watch(&mut self, at: i64, provider: ProviderId, until: i64) -> Vec<Sealed> {
        let stalled = self
            .through_ms
            .is_some_and(|through| at - through > STALL_MS);
        self.through_ms = Some(self.through_ms.map_or(at, |through| through.max(at)));
        self.provider = provider;
        let mut sealed = Vec::new();
        if stalled {
            self.live = false;
            sealed.extend(self.end());
        }
        if self.open.as_ref().is_some_and(|o| o.provider != provider) {
            sealed.extend(self.end());
        }
        sealed.extend(self.close_to(until));
        sealed
    }

    /// Each bucket ending at or before `until` closed, each minute so completed sealed.
    fn close_to(&mut self, until: i64) -> Vec<Sealed> {
        let Some(open) = &mut self.open else {
            return Vec::new();
        };
        let last = bucket(until);
        if last <= open.open_ms {
            return Vec::new();
        }
        // No update fell between: the buckets after the first close unchanged.
        if let Rows::Book { book, rows, .. } = &mut open.rows {
            rows.extend(book.close(open.open_ms));
        }
        let mut sealed = Vec::new();
        loop {
            let minute_end = (open.open_ms.div_euclid(MINUTE_MS) + 1) * MINUTE_MS;
            if minute_end > last {
                open.open_ms = last;
                return sealed;
            }
            open.open_ms = minute_end;
            sealed.extend(open.seal());
        }
    }
}

fn bucket(at_ms: i64) -> i64 {
    at_ms.div_euclid(BUCKET_MS) * BUCKET_MS
}

/// A frame's `ts_init`, ms.
fn stamp(batch: &RecordBatch) -> Option<i64> {
    let ts = batch
        .column_by_name("ts_init")?
        .as_primitive_opt::<Int64Type>()?;
    ts.is_valid(0).then(|| ts.value(0).div_euclid(NS_PER_MS))
}

/// Whether the kernel judged a frame's feed live: its `feed` null throughout.
fn live(batch: &RecordBatch) -> bool {
    batch
        .column_by_name("feed")
        .is_none_or(|feed| feed.null_count() == feed.len())
}

/// `tick` as kept; `None` for a price or size no `DEC` mantissa carries. A print with no
/// `ts_event` is kept at its `ts_init`: the body has no null instant.
fn print(tick: &TradeTick) -> Option<Print> {
    Some(Print {
        ts_event: tick.ts_event.unwrap_or(tick.ts_init),
        ts_init: tick.ts_init,
        price: dec_mantissa(tick.price)?,
        size: tick.size.map_or(Some(0), dec_mantissa)?,
        side: tick
            .side
            .map_or(0, |side| i8::try_from(side.sign.signum()).unwrap_or(0)),
    })
}

/// The clock, ms.
pub fn now_ms() -> i64 {
    taji_types::clock::now().as_millisecond()
}

/// `feed`'s book recorded into `writer` until it lapses, ends or moves to a billing
/// provider; the open minute is sealed at the end.
pub async fn run(mut feed: Feed, writer: Writer, mut recording: Recording) {
    let mut tick = tokio::time::interval(Duration::from_millis(BUCKET_MS.unsigned_abs()));
    loop {
        let sealed = tokio::select! {
            update = feed.recv() => match update {
                Some(update) if !tape::ends(&update) => recording.apply(&update),
                _ => break,
            },
            _ = tick.tick() => recording.advance(now_ms()),
        };
        writer.seal(sealed).await;
    }
    writer.seal(recording.end()).await;
}

#[cfg(test)]
mod tests {
    use taji_brokerage::reference::depth;
    use taji_brokerage::side::{SideBy, TradeSide};
    use taji_brokerage::{EquitySession, InstrumentClass, Subject};
    use taji_plugin::vendor::TickEvent;

    use super::*;

    /// A minute off the keyframe grid.
    const M: i64 = 1_000 * MINUTE_MS;

    fn spy() -> Subject {
        "equity:SPY".parse().unwrap()
    }

    fn alpaca() -> ProviderId {
        taji_alpaca::provider()
    }

    /// A whole-book frame at `at_ms`: a bid at 100 whose size moves with the time, an ask at 101.
    fn rows(at_ms: i64, feed: Option<&str>) -> Vec<depth::Row> {
        [("bid", 100, 1 + (at_ms / 50) % 7), ("ask", 101, 4)]
            .into_iter()
            .enumerate()
            .map(|(level, (side, price, size))| depth::Row {
                symbol: "SPY".into(),
                ts_event: at_ms * NS_PER_MS - 1,
                ts_init: at_ms * NS_PER_MS,
                side: Some(side.into()),
                level: level as i64,
                price: Some(price.into()),
                size: Some(size.into()),
                count: Some(1),
                feed: feed.map(Into::into),
                ..Default::default()
            })
            .collect()
    }

    fn frame_of(at_ms: i64, feed: Option<&str>, provider: ProviderId) -> Update {
        Update::Batch {
            product: DataProduct::Depth,
            symbol: spy(),
            provider,
            batch: depth::to_batch(&rows(at_ms, feed)).unwrap(),
        }
    }

    fn frame(at_ms: i64) -> Update {
        frame_of(at_ms, None, alpaca())
    }

    fn trade(at_ms: i64, price: i64) -> TradeTick {
        TradeTick {
            symbol: "SPY".into(),
            class: InstrumentClass::Equity,
            provider: alpaca(),
            price: price.into(),
            size: Some(2.into()),
            exchange: None,
            conditions: Vec::new(),
            ts_event: Some(at_ms * NS_PER_MS - 1),
            ts_init: at_ms * NS_PER_MS,
            delayed: Some(false),
            last_eligible: None,
            aggressor: None,
            off_exchange: None,
            bid: None,
            ask: None,
            side: Some(TradeSide {
                sign: -1,
                by: SideBy::Quote,
            }),
        }
    }

    /// Each sealed segment as `(tier, from, to)`.
    fn spans(sealed: &[Sealed]) -> Vec<(i64, i64, i64)> {
        (sealed.iter().flat_map(|(_, s)| s))
            .map(|s| (s.tier_ms, s.from_ms, s.to_ms))
            .collect()
    }

    /// The frames from `from` to `to` every 50 ms, applied; what they sealed.
    fn feed(recording: &mut Recording, from: i64, to: i64) -> Vec<Sealed> {
        (from..to)
            .step_by(50)
            .flat_map(|at| recording.apply(&frame(at)))
            .collect()
    }

    #[test]
    fn a_minute_of_frames_seals_three_segments_and_a_keyframe() {
        let mut recording = Recording::new(DataProduct::Depth, alpaca());
        let sealed = feed(&mut recording, M, M + MINUTE_MS + 50);
        assert_eq!(
            spans(&sealed),
            [
                (0, M, M),
                (1_000, M, M + MINUTE_MS),
                (15_000, M, M + MINUTE_MS),
                (100, M, M + MINUTE_MS),
            ]
        );
        let (run, segments) = &sealed[0];
        assert_eq!(
            (run.provider, run.origin, run.pull),
            (alpaca(), Origin::Recorded, None)
        );
        assert_eq!(
            segments[0].body,
            Body::Key(Vec::new()),
            "the run starts empty"
        );
        let mut book = Book::new();
        let mut direct = Vec::new();
        for at in (M..M + MINUTE_MS).step_by(50) {
            if at % 100 == 0 && at > M {
                direct.extend(book.close(at - 100));
            }
            let Update::Batch { batch, .. } = frame(at) else {
                unreachable!()
            };
            book.take(&batch).unwrap();
        }
        direct.extend(book.close(M + MINUTE_MS - 100));
        assert_eq!(segments[3].body, Body::Book(direct.clone()));
        assert_eq!(segments[1].body, Body::Book(roll(&direct, 1_000)));
        assert_eq!(segments[2].body, Body::Book(roll(&direct, 15_000)));
        let next = feed(&mut recording, M + MINUTE_MS + 100, M + 2 * MINUTE_MS + 50);
        assert_eq!(
            spans(&next)[0],
            (1_000, M + MINUTE_MS, M + 2 * MINUTE_MS),
            "a minute mid-run takes no keyframe"
        );
        assert_eq!(next[0].1.len(), 3);
    }

    #[test]
    fn a_minute_on_the_key_grid_takes_the_standing_book() {
        let key = 67 * KEY_EVERY_MS;
        let mut recording = Recording::new(DataProduct::Depth, alpaca());
        let sealed = feed(&mut recording, key - 1_000, key + MINUTE_MS + 50);
        assert_eq!(
            spans(&sealed)[4..],
            [
                (0, key, key),
                (1_000, key, key + MINUTE_MS),
                (15_000, key, key + MINUTE_MS),
                (100, key, key + MINUTE_MS),
            ]
        );
        let Body::Key(standing) = &sealed[1].1[0].body else {
            panic!("a keyframe")
        };
        assert_eq!(standing.len(), 2);
        assert!(standing.iter().all(|d| d.ts_ms == key && d.peak == d.size));
    }

    /// One book through each thing that ends its run: what was watched before
    /// it is sealed, nothing after it is until a live frame, which starts the
    /// next run.
    #[test]
    fn a_stale_frame_a_provider_change_or_a_stall_ends_the_run() {
        let mut recording = Recording::new(DataProduct::Depth, alpaca());
        let mut sealed = feed(&mut recording, M, M + 30_050);
        sealed.extend(recording.apply(&frame_of(M + 30_050, Some("stale"), alpaca())));
        assert_eq!(spans(&sealed)[1], (1_000, M, M + 30_000));
        let stale: Vec<_> = (M + 30_100..M + 40_000)
            .step_by(50)
            .flat_map(|at| recording.apply(&frame_of(at, Some("stale"), alpaca())))
            .collect();
        assert!(stale.is_empty(), "no run until a live frame");
        let sealed = feed(&mut recording, M + 40_000, M + MINUTE_MS + 50);
        assert_eq!(
            spans(&sealed)[..2],
            [
                (0, M + 40_000, M + 40_000),
                (1_000, M + 40_000, M + MINUTE_MS)
            ],
            "the next run starts on a keyframe"
        );

        let other = taji_tradestation::provider();
        let mut sealed = feed(&mut recording, M + MINUTE_MS + 50, M + 70_000);
        sealed.extend(recording.apply(&frame_of(M + 70_000, None, other)));
        sealed.extend(recording.apply(&frame_of(M + 70_100, None, other)));
        assert_eq!(sealed.len(), 1);
        assert_eq!(sealed[0].0.provider, alpaca());
        assert_eq!(
            spans(&sealed)[0],
            (1_000, M + MINUTE_MS, M + 69_900),
            "the run a provider change ended"
        );
        let sealed = recording.end();
        assert_eq!(sealed[0].0.provider, other);
        assert_eq!(spans(&sealed)[1], (1_000, M + 70_000, M + 70_100));

        let start = M + 2 * MINUTE_MS;
        let mut sealed = feed(&mut recording, start, start + 10_000);
        sealed.extend(recording.advance(start + 9_950 + STALL_MS + 1));
        sealed.extend(feed(
            &mut recording,
            start + 70_000,
            start + 2 * MINUTE_MS + 50,
        ));
        let hundreds: Vec<_> = (spans(&sealed).into_iter())
            .filter(|s| s.0 == 100)
            .map(|s| (s.1, s.2))
            .collect();
        assert_eq!(
            hundreds,
            [
                (start, start + 9_900),
                (start + 70_000, start + 2 * MINUTE_MS)
            ],
            "a stall ends the run where it was last watched"
        );
        let minute = start + 2 * MINUTE_MS;
        let mut sealed = feed(&mut recording, minute + 50, minute + 10_000);
        sealed.extend(feed(
            &mut recording,
            minute + 70_000,
            minute + 2 * MINUTE_MS + 50,
        ));
        assert_eq!(
            spans(&sealed)[0],
            (1_000, minute, minute + 9_900),
            "a frame after a jump"
        );
    }

    #[test]
    fn a_quiet_book_is_watched_through_the_clock() {
        let mut recording = Recording::new(DataProduct::Depth, alpaca());
        let mut sealed = feed(&mut recording, M, M + 1_000);
        for now in (M + 1_000..=M + 2 * MINUTE_MS + 100).step_by(100) {
            sealed.extend(recording.advance(now));
        }
        let hundreds: Vec<_> = (sealed.iter().flat_map(|(_, s)| s))
            .filter(|s| s.tier_ms == 100)
            .map(|s| (s.from_ms, s.to_ms, s.body.clone()))
            .collect();
        assert_eq!(hundreds.len(), 2);
        assert_eq!(
            (hundreds[1].0, hundreds[1].1),
            (M + MINUTE_MS, M + 2 * MINUTE_MS)
        );
        assert_eq!(hundreds[1].2, Body::Book(Vec::new()));
    }

    fn prints(sealed: &[Sealed]) -> Vec<(i64, i64, Vec<i64>)> {
        (sealed.iter().flat_map(|(_, s)| s))
            .map(|s| {
                let Body::Prints(p) = &s.body else {
                    panic!("prints")
                };
                let at = p.iter().map(|p| p.ts_init / NS_PER_MS).collect();
                (s.from_ms, s.to_ms, at)
            })
            .collect()
    }

    #[test]
    fn prints_seal_by_the_minute() {
        let mut recording = Recording::new(DataProduct::Trades, alpaca());
        let trades = [
            M + 10,
            M + 30_000,
            M + 59_999,
            M + 60_500,
            M + 61_000,
            M + 120_150,
        ];
        let mut trades = trades.into_iter().peekable();
        let mut sealed = Vec::new();
        for now in (M + 100..=M + 120_200).step_by(100) {
            while let Some(at) = trades.next_if(|&at| at <= now) {
                sealed.extend(recording.apply(&Update::Trade(trade(at, 10))));
            }
            sealed.extend(recording.advance(now));
        }
        sealed.extend(recording.apply(&Update::Shut {
            product: DataProduct::Trades,
            symbol: spy(),
            timeframe: None,
            provider: alpaca(),
            reason: "closed".into(),
        }));
        assert_eq!(
            prints(&sealed),
            [
                (M, M + 60_000, vec![M + 10, M + 30_000, M + 59_999]),
                (M + 60_000, M + 120_000, vec![M + 60_500, M + 61_000]),
                (M + 120_000, M + 120_100, vec![]),
            ],
            "the print in the unclosed bucket at the shut is not kept"
        );
        let (_, segments) = &sealed[0];
        let Body::Prints(p) = &segments[0].body else {
            panic!("prints")
        };
        assert_eq!(
            p[0],
            Print {
                ts_event: (M + 10) * NS_PER_MS - 1,
                ts_init: (M + 10) * NS_PER_MS,
                price: 10 * 10_000_000_000,
                size: 2 * 10_000_000_000,
                side: -1,
            }
        );
        assert!(
            recording.advance(M + 120_300).is_empty(),
            "shut until a print"
        );
    }

    fn writer(product: DataProduct) -> Writer {
        Writer {
            flow: Arc::new(Flow::memory()),
            product,
            item: spy(),
        }
    }

    /// Stamped two minutes past the clock on a minute, so the task's own ticks close nothing.
    fn ahead() -> i64 {
        (now_ms() / MINUTE_MS + 2) * MINUTE_MS
    }

    #[tokio::test(start_paused = true)]
    async fn the_task_seals_each_minute_and_the_run_at_its_end() {
        let writer = writer(DataProduct::Depth);
        let (tx, feed) = Feed::fed(DataProduct::Depth, &spy(), EquitySession::H24, alpaca());
        let task = tokio::spawn(run(
            feed,
            writer.clone(),
            Recording::new(DataProduct::Depth, alpaca()),
        ));
        let base = ahead();
        for at in (base..base + MINUTE_MS + 1_000).step_by(100) {
            let batch = depth::to_batch(&rows(at, None)).unwrap();
            tx.send(TickEvent::Batch(batch)).expect("held");
            // The hold drops frames read too slowly.
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        tx.send(TickEvent::Lapsed("gone".into())).expect("held");
        tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .expect("ended")
            .expect("ran");
        let dataset = (writer.flow.find(writer.product, &writer.item))
            .unwrap()
            .expect("made by the first minute");
        let covered = writer.flow.covered(dataset, 0, i64::MAX).unwrap();
        assert_eq!(covered.len(), 1);
        assert_eq!(
            (covered[0].from_ms, covered[0].to_ms),
            (base, base + MINUTE_MS + 900)
        );
        let keys = (writer.flow)
            .segments(dataset, 0, base, base + 1, None)
            .unwrap();
        assert_eq!(keys.len(), 1);
    }
}
