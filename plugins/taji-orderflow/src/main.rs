use std::sync::Mutex;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, Instant};

use taji_orderflow::{Bbo, Book, Delta, Depth, Footprint, Prints, Second, Tally};
use taji_sdk::hub::{Depth as Books, Trades};
use taji_sdk::{Batch, Cx, Refusal, Row, Sub, serve};

const SECOND: Duration = Duration::from_secs(1);
/// How long past a second's end the quiet-tape timer waits for its last prints, which reach the kernel after the exchange stamps them.
const GRACE: Duration = Duration::from_millis(250);
/// How often the timer looks; a delta row lands within one tick of the grace.
const TICK: Duration = Duration::from_millis(100);

fn main() {
    serve(include_str!("../taji-plugin.toml"), |p| {
        p.product::<Depth>().live(|cx, sub| {
            let q = Books::of(sub.item()).every(SECOND).ticks(1);
            follow(cx, sub, q, taji_orderflow::heat)
        });
        p.product::<Bbo>().live(|cx, sub| {
            follow(
                cx,
                sub,
                Books::of(sub.item()).every(SECOND),
                taji_orderflow::bbo,
            )
        });
        p.product::<Book>().live(|cx, sub| {
            follow(
                cx,
                sub,
                Books::of(sub.item()).every(SECOND),
                taji_orderflow::book,
            )
        });
        p.product::<Prints>().live(|cx, sub| {
            for batch in cx.stream(Trades::of(sub.item()))? {
                for row in taji_orderflow::prints(&batch) {
                    if sub.push(row).is_err() {
                        return Ok(());
                    }
                }
            }
            Ok(())
        });
        p.product::<Delta>().live(tally);
        p.product::<Footprint>().live(tally);
    });
}

/// Pushes `row` of each book frame, and passes a lapsed book on as the sub's shut.
fn follow<R: Row>(
    cx: &Cx,
    sub: &Sub<R>,
    q: taji_sdk::Query<Books>,
    row: fn(&Batch<Books>) -> Option<R>,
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

/// Sums the trades into one row per second, and pushes each as its second closes: by a later print, or by the stream's clock when the tape goes quiet.
fn tally<S: Second + Row>(cx: &Cx, sub: &Sub<S>) -> Result<(), Refusal> {
    let feed = cx.stream(Trades::of(sub.item()))?;
    let tally = Mutex::new(Tally::<S>::default());
    // The stream's clock: the newest batch's `knowable_ms` and when it came.
    let clock = Mutex::new(None::<(i64, Instant)>);
    let (tally, clock) = (&tally, &clock);
    let (stop, stopped) = channel::<()>();
    thread::scope(|s| {
        let stop = stop;
        s.spawn(move || {
            while stopped.recv_timeout(TICK) == Err(RecvTimeoutError::Timeout) {
                let Some((at, seen)) = *clock.lock().unwrap() else {
                    continue;
                };
                let now = at + seen.elapsed().as_millis() as i64;
                let row = tally.lock().unwrap().close(now - GRACE.as_millis() as i64);
                if row.is_some_and(|row| sub.push(row).is_err()) {
                    return;
                }
            }
        });
        for batch in feed {
            *clock.lock().unwrap() = Some((batch.knowable_ms, Instant::now()));
            for row in taji_orderflow::seconds(&mut tally.lock().unwrap(), &batch) {
                if sub.push(row).is_err() {
                    return;
                }
            }
        }
        if let Some(row) = tally.lock().unwrap().flush() {
            let _ = sub.push(row);
        }
        drop(stop);
    });
    Ok(())
}
