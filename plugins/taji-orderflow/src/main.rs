use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use taji_orderflow::book_studies::{self, Lots, Strength, Walls};
use taji_orderflow::studies::{self, Bursts, Mark};
use taji_orderflow::{
    Absorption, Bbo, Book, BookImbalance, BookLots, BookOutside, BookStrength, BookWalls, Delta,
    Depth, Footprint, GRACE_MS, Icebergs, Large, Largest, Memo, Prints, Resting, Seam, Second,
    Sweeps, Tally, ticks_of,
};
use taji_sdk::hub::{Depth as Books, Trades};
use taji_sdk::{Ask, Batch, Cx, Decimal, Item, Refusal, Row, Sub, serve};

/// The width of every column but a fine `depth` one.
const SECOND: Duration = Duration::from_secs(1);
/// The frame `book_lots` reads a jump between.
const FRAME: Duration = Duration::from_millis(100);
/// How often the timer looks; a delta row lands within one tick of the grace.
const TICK: Duration = Duration::from_millis(100);
/// The most rows a `get` page holds.
const PAGE: u64 = 10_000;
/// The most frames a book tape page holds: a frame of `band` rows a side folded to the view's rows is ~40 KB.
const FRAMES: u64 = 100;

fn main() {
    let memo = Arc::new(Memo::default());
    serve(include_str!("../taji-plugin.toml"), |p| {
        let (h, l) = (memo.clone(), memo.clone());
        p.product::<Depth>()
            .history(move |cx, ask| heat_history(cx, &h, ask))
            .narrow("ask a coarser row")
            .live(move |cx, sub| {
                let w = sub.words();
                let span = Duration::from_millis(w.span_ms as u64);
                let ticks = if w.row > 0.0 {
                    let probe = || {
                        cx.get(&Books::of(sub.item()).levels(1).ticks(1))
                            .map(|b| grid(&b))
                    };
                    (l.grid(&key(sub.item()), probe).ok().flatten())
                        .map_or(1, |g| ticks_of(w.row, g))
                } else {
                    1
                };
                let q = taji_orderflow::books(sub.item(), Some(w.band), span).ticks(ticks);
                // The kernel refuses `extended` with `composite`: a composite keeps no provider's levels.
                let q = if w.composite {
                    q.composite()
                } else {
                    q.extended()
                };
                follow(cx, sub, q, |b| taji_orderflow::heat(b, w.span_ms))
            });
        p.product::<Largest>().live(|cx, sub| {
            let q = taji_orderflow::books(sub.item(), Some(sub.words().band), SECOND)
                .ticks(1)
                .by_order();
            follow(cx, sub, q, taji_orderflow::largest)
        });
        p.product::<Resting>().live(|cx, sub| {
            let q = taji_orderflow::books(sub.item(), Some(sub.words().band), SECOND)
                .ticks(1)
                .by_order();
            follow(cx, sub, q, taji_orderflow::resting)
        });
        p.product::<Bbo>().live(|cx, sub| {
            follow(
                cx,
                sub,
                taji_orderflow::books(sub.item(), None, SECOND),
                taji_orderflow::bbo,
            )
        });
        p.product::<Book>().live(|cx, sub| {
            follow(
                cx,
                sub,
                taji_orderflow::books(sub.item(), Some(sub.words().band), SECOND),
                taji_orderflow::book,
            )
        });
        p.product::<Icebergs>().live(|cx, sub| {
            // `ticks` makes the second's slice sum every book's `refilled`; without it the slice is the last book alone.
            let q = taji_orderflow::books(sub.item(), None, SECOND)
                .ticks(1)
                .by_order();
            for batch in cx.stream(q)? {
                let sent = match &batch.shut {
                    Some(reason) => sub.shut(reason),
                    None => taji_orderflow::icebergs(&batch)
                        .into_iter()
                        .try_for_each(|r| sub.push(r)),
                };
                if sent.is_err() {
                    break;
                }
            }
            Ok(())
        });
        let m = memo.clone();
        p.product::<Prints>()
            .history(move |cx, ask| {
                let pages = trades(cx, &m, ask)?;
                let rows = pages.iter().flat_map(taji_orderflow::prints);
                Ok(rows.take(limit(ask)).collect())
            })
            .live(|cx, sub| {
                for batch in tape(cx, sub.item())? {
                    for row in taji_orderflow::prints(&batch) {
                        if sub.push(row).is_err() {
                            return Ok(());
                        }
                    }
                }
                Ok(())
            });
        let m = memo.clone();
        p.product::<Delta>()
            .history(move |cx, ask| summed(cx, &m, ask))
            .live(|cx, sub| held(cx, sub, Tally::default()));
        let m = memo.clone();
        p.product::<Footprint>()
            .history(move |cx, ask| summed(cx, &m, ask))
            .live(|cx, sub| held(cx, sub, Tally::default()));
        p.product::<Absorption>().live(|cx, sub| {
            let mut study = studies::Absorption::new(sub.words());
            marks(cx, sub, |p| study.take(p))
        });
        p.product::<Sweeps>().live(|cx, sub| {
            let mut study = studies::Sweeps::new(sub.words());
            marks(cx, sub, |p| study.take(p))
        });
        p.product::<Large>()
            .live(|cx, sub| held(cx, sub, Bursts::new(sub.words())));
        p.product::<BookImbalance>().live(|cx, sub| {
            let q = taji_orderflow::books(sub.item(), Some(sub.words().band), SECOND);
            follow(cx, sub, q, book_studies::imbalance)
        });
        p.product::<BookOutside>().live(|cx, sub| {
            let w = sub.words();
            // The word's declared bounds (1 to 1000) fit a u16.
            let q = taji_orderflow::books(sub.item(), Some(1000), SECOND).ticks(w.row_ticks as u16);
            follow(cx, sub, q, |b| book_studies::outside(b, w.range_pct))
        });
        p.product::<BookWalls>().live(|cx, sub| {
            let mut walls = Walls::new(sub.words());
            let q = taji_orderflow::books(sub.item(), Some(sub.words().band), SECOND).ticks(1);
            follow(cx, sub, q, |b| walls.take(b))
        });
        p.product::<BookLots>().live(|cx, sub| {
            let mut lots = Lots::new(sub.words());
            let q = taji_orderflow::books(sub.item(), Some(sub.words().band), FRAME).ticks(1);
            follow(cx, sub, q, |b| lots.take(b))
        });
        p.product::<BookStrength>().live(|cx, sub| {
            let joint = Arc::new((Mutex::new(Strength::new(sub.words())), Condvar::new()));
            let trades = tape(cx, sub.item())?;
            let tape = joint.clone();
            // Not scoped: a book feed the kernel ends must not wait on the tape, which ends with the sub once this returns.
            thread::spawn(move || {
                let (strength, heard) = &*tape;
                for batch in trades {
                    strength.lock().unwrap().tape(&batch);
                    heard.notify_all();
                }
                strength.lock().unwrap().tape_over();
                heard.notify_all();
            });
            let q = taji_orderflow::books(sub.item(), Some(sub.words().band), SECOND).ticks(1);
            follow(cx, sub, q, |b| {
                let (strength, heard) = &*joint;
                // The two feeds race: a frame waits for the tape to pass its instant, so its second's prints are the same
                // however they interleave; a quiet tape holds it the grace at most.
                let strength = strength.lock().unwrap();
                let (mut strength, _) = heard
                    .wait_timeout_while(strength, Duration::from_millis(GRACE_MS as u64), |s| {
                        !s.ready(b)
                    })
                    .unwrap();
                strength.take(b)
            })
        });
    });
}

/// The item's live trades, the first second's prints dropped ([`Seam`]).
fn tape(
    cx: &Cx,
    item: &Item,
) -> Result<impl Iterator<Item = Batch<Trades>> + Send + use<>, Refusal> {
    let mut seam = Seam::default();
    Ok(cx.stream(Trades::of(item))?.map(move |mut batch| {
        seam.trim(&mut batch);
        batch
    }))
}

/// The asked piece's trades, every page its cursor names, through the memo.
fn trades<R: Row>(cx: &Cx, memo: &Memo, ask: &Ask<R>) -> Result<Vec<Batch<Trades>>, Refusal> {
    let item = &ask.item;
    memo.trades(&key(item), ask.from, ask.to, || {
        taji_orderflow::pages(|cursor| match cursor {
            None => cx.get(&Trades::of(item).from(ask.from).to(ask.to).limit(PAGE)),
            Some(id) => cx.get(&Trades::of(item).cursor(id)),
        })
    })
}

/// The memo's key of `item`.
fn key(item: &Item) -> String {
    format!("{}:{}", item.class, item.asked)
}

/// The tick a book's frame is on: its `step` at `ticks(1)`.
fn grid(batch: &Batch<Books>) -> Option<Decimal> {
    batch.rows.iter().find_map(|r| r.step)
}

/// The asked span's columns off the kernel's book tape, a frame per column, its rows of `row` in price: a column is stamped
/// at its start, so its frame closes up to `span_ms` past `to`. The recorder keeps each provider's book, never a composite,
/// so a composite has none.
fn heat_history(cx: &Cx, memo: &Memo, ask: &Ask<Depth>) -> Result<Vec<Depth>, Refusal> {
    let w = &ask.words;
    if w.composite {
        return Ok(Vec::new());
    }
    let span = w.span_ms;
    let column = (span + 999) / 1000;
    let end = ask.to + column;
    let tape = |to: i64| {
        Books::of(&ask.item)
            .from(ask.from)
            .to(to)
            .word("tape", &format!("{span}ms"))
    };
    let ticks = if w.row > 0.0 {
        let probe = |to| {
            cx.get(&tape(to).ticks(1).levels(1).limit(1))
                .map(|b| grid(&b))
        };
        let first = || probe(ask.from + column)?.map_or_else(|| probe(end), |g| Ok(Some(g)));
        match memo.grid(&key(&ask.item), first)? {
            Some(g) => ticks_of(w.row, g),
            // No frame in the piece: no column needs a grid.
            None => return Ok(Vec::new()),
        }
    } else {
        1
    };
    // The word's declared bounds (1 to 1000) fit a u16.
    let q = tape(end).ticks(ticks).levels(w.band as u16).limit(FRAMES);
    let pages = taji_orderflow::pages(|cursor| match cursor {
        None => cx.get(&q),
        Some(id) => cx.get(&Books::of(&ask.item).cursor(id)),
    })
    .map_err(|r| match r.status {
        413 => Refusal::new(413, "too_large", format!("{}: ask a coarser row", r.reason)),
        _ => r,
    })?;
    let stamped = ask.from * 1000..ask.to * 1000;
    Ok((pages.iter().flat_map(|b| taji_orderflow::heats(b, span)))
        .filter(|r| stamped.contains(&r.ts_ms))
        .take(limit(ask))
        .collect())
}

/// The asked piece's seconds, summed as the live handler sums them.
fn summed<S: Second + Row>(cx: &Cx, memo: &Memo, ask: &Ask<S>) -> Result<Vec<S>, Refusal> {
    let mut rows = taji_orderflow::summed(&trades(cx, memo, ask)?);
    rows.truncate(limit(ask));
    Ok(rows)
}

fn limit<R: Row>(ask: &Ask<R>) -> usize {
    ask.limit
        .map_or(usize::MAX, |n| usize::try_from(n).unwrap_or(usize::MAX))
}

/// Pushes `row` of each book frame, and passes a lapsed book on as the sub's shut.
fn follow<R: Row>(
    cx: &Cx,
    sub: &Sub<R>,
    q: taji_sdk::Query<Books>,
    mut row: impl FnMut(&Batch<Books>) -> Option<R>,
) -> Result<(), Refusal> {
    for batch in cx.stream(q)? {
        let sent = match &batch.shut {
            Some(reason) => sub.shut(reason),
            None => row(&batch).map_or(Ok(()), |r| sub.push(r)),
        };
        if sent.is_err() {
            break;
        }
    }
    Ok(())
}

/// Pushes the marks `take` finds in the item's prints.
fn marks<R: Row + From<Mark>>(
    cx: &Cx,
    sub: &Sub<R>,
    mut take: impl FnMut(&Prints) -> Option<Mark>,
) -> Result<(), Refusal> {
    for batch in tape(cx, sub.item())? {
        for mark in taji_orderflow::prints(&batch).iter().filter_map(&mut take) {
            if sub.push(R::from(mark)).is_err() {
                return Ok(());
            }
        }
    }
    Ok(())
}

/// What the tape builds and holds until a later print or the stream's clock closes it.
trait Held<R>: Send {
    /// The rows a batch closes.
    fn feed(&mut self, batch: &Batch<Trades>) -> Vec<R>;
    /// The row the stream's clock `now_ms` closes, if any.
    fn clock(&mut self, now_ms: i64) -> Option<R>;
    /// What is held, at the end of a feed.
    fn flush(&mut self) -> Option<R>;
}

impl<S: Second + Send> Held<S> for Tally<S> {
    fn feed(&mut self, batch: &Batch<Trades>) -> Vec<S> {
        taji_orderflow::seconds(self, batch)
    }

    fn clock(&mut self, now_ms: i64) -> Option<S> {
        self.close(now_ms)
    }

    fn flush(&mut self) -> Option<S> {
        Tally::flush(self)
    }
}

impl Held<Large> for Bursts {
    fn feed(&mut self, batch: &Batch<Trades>) -> Vec<Large> {
        let mut closed: Vec<_> = taji_orderflow::prints(batch)
            .iter()
            .filter_map(|p| self.take_received(p, batch.knowable_ms))
            .collect();
        closed.extend(Bursts::clock(self, batch.knowable_ms));
        closed.into_iter().map(Large::from).collect()
    }

    fn clock(&mut self, now_ms: i64) -> Option<Large> {
        Bursts::clock(self, now_ms).map(Large::from)
    }

    fn flush(&mut self) -> Option<Large> {
        Bursts::clock(self, i64::MAX).map(Large::from)
    }
}

/// Feeds the trades to `held` and pushes each row it closes: by a later print, or by the stream's clock when the tape goes quiet.
fn held<R: Row>(cx: &Cx, sub: &Sub<R>, held: impl Held<R>) -> Result<(), Refusal> {
    let feed = tape(cx, sub.item())?;
    let held = Mutex::new(held);
    // The stream's clock: the newest batch's `knowable_ms` and when it came.
    let clock = Mutex::new(None::<(i64, Instant)>);
    let (held, clock) = (&held, &clock);
    let (stop, stopped) = channel::<()>();
    thread::scope(|s| {
        let stop = stop;
        s.spawn(move || {
            while stopped.recv_timeout(TICK) == Err(RecvTimeoutError::Timeout) {
                let Some((at, seen)) = *clock.lock().unwrap() else {
                    continue;
                };
                let now = at + seen.elapsed().as_millis() as i64 - GRACE_MS;
                let row = held.lock().unwrap().clock(now);
                if row.is_some_and(|row| sub.push(row).is_err()) {
                    return;
                }
            }
        });
        for batch in feed {
            *clock.lock().unwrap() = Some((batch.knowable_ms, Instant::now()));
            for row in held.lock().unwrap().feed(&batch) {
                if sub.push(row).is_err() {
                    return;
                }
            }
        }
        if let Some(row) = held.lock().unwrap().flush() {
            let _ = sub.push(row);
        }
        drop(stop);
    });
    Ok(())
}
