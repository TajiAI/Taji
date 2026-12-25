use std::sync::Arc;
use std::time::Duration;

use taji_gex::{
    Curve, CurveWords, Day, Desks, Expiries, ExpiriesWords, Levels, LevelsWords, Priced, Strikes,
    StrikesWords, WINDOW_PCT, clock, curve, expiries, holds_priced, levels, live_close, model,
    opts, price_batch, read_day, read_now, read_whole, strikes,
};
use taji_sdk::hub::{Bars, Batch, Chains};
use taji_sdk::{Ask, Cx, Item, Plugin, Refusal, Row, serve};

fn main() {
    serve(include_str!("../taji-plugin.toml"), |p| {
        let desks = Arc::new(Desks::default());
        let d = desks.clone();
        p.verb("desk/{desk}/taji-gex/watch", move |cx, call| {
            d.watch(cx, &call)
        });
        let d = desks.clone();
        p.verb("desk/{desk}/taji-gex/backfill", move |cx, call| {
            d.backfill(cx, &call)
        });
        let d = desks.clone();
        p.pull("desk/{desk}/taji-gex/levels", move |cx, pull| {
            d.levels(cx, &pull)
        });
        let d = desks.clone();
        p.on_desk(move |cx, mv| d.moved(cx, &mv));
        register::<Levels>(
            p,
            &desks,
            |w: &LevelsWords, b| opts(&w.lens, &w.expiries, &w.units, w.rate_pct, WINDOW_PCT, b),
            levels,
        );
        register::<Strikes>(
            p,
            &desks,
            |w: &StrikesWords, b| opts(&w.lens, &w.expiries, &w.units, w.rate_pct, w.window_pct, b),
            strikes,
        );
        register::<Curve>(
            p,
            &desks,
            |w: &CurveWords, b| opts(&w.lens, &w.expiries, &w.units, w.rate_pct, w.window_pct, b),
            curve,
        );
        register::<Expiries>(
            p,
            &desks,
            |w: &ExpiriesWords, b| opts(&w.lens, &w.expiries, &w.units, w.rate_pct, WINDOW_PCT, b),
            expiries,
        );
    })
}

/// `history` and `live` of one product, `options` its words as the model's (`black76` on a future)
/// and `row` one priced snapshot as its row; either may be the run's first call, which tells `desks`.
fn register<R: Row>(
    p: &mut Plugin,
    desks: &Arc<Desks>,
    options: fn(&R::Words, bool) -> model::Opts,
    row: fn(&Priced) -> R,
) {
    let (d, e) = (desks.clone(), desks.clone());
    p.product::<R>()
        .history(move |cx, ask| {
            d.announce(cx);
            history(cx, ask, options, row)
        })
        .live(move |cx, sub| {
            e.announce(cx);
            let opts = options(sub.words(), is_future(sub.item()));
            let item = String::from(sub.item());
            let (mut day, mut drawn) = (Day::default(), None);
            for batch in cx.stream(Chains::of(sub.item()).every(Duration::from_secs(60)))? {
                let at = cx.replay().then_some(batch.knowable_utc);
                let whole = || read_whole(cx, &item, at);
                let mut priced = match price_batch(&mut day, batch, whole, &opts) {
                    Ok(Some(priced)) => priced,
                    unpriced => {
                        if let Err(r) = &unpriced {
                            eprintln!(
                                "taji-gex: the whole chain was refused, so this minute has no row: {} {}: {}",
                                r.status, r.error, r.reason
                            );
                        }
                        // Levels drawn stand; with none, the chart says why.
                        let stands = match drawn {
                            Some(stands) => stands,
                            None => holds_priced(cx, &item)? == Some(true),
                        };
                        drawn = Some(stands);
                        let why = unpriced.map_or_else(|r| r.reason, |_| day.unpriced().to_owned());
                        if !stands && sub.shut(&why).is_err() {
                            break;
                        }
                        continue;
                    }
                };
                let t = priced.ts_utc;
                priced.reference = live_close(
                    t,
                    |at, from| daily(cx, sub.item(), at, from),
                    |r| {
                        eprintln!(
                            "taji-gex: the daily bars at {t} were refused, so this minute's move is null: {} {}: {}",
                            r.status, r.error, r.reason
                        );
                    },
                );
                drawn = Some(true);
                if sub.push(row(&priced)).is_err() {
                    break;
                }
            }
            Ok(())
        });
}

/// One row per held snapshot in `[from, to)`, or the chain now's, as [`taji_gex::history`] reads them.
fn history<R: Row>(
    cx: &Cx,
    ask: &Ask<R>,
    options: fn(&R::Words, bool) -> model::Opts,
    row: fn(&Priced) -> R,
) -> Result<Vec<R>, Refusal> {
    let limit = ask
        .limit
        .map_or(usize::MAX, |n| usize::try_from(n).unwrap_or(usize::MAX));
    let opts = options(&ask.words, is_future(&ask.item));
    let item = String::from(&ask.item);
    let priced = taji_gex::history(
        ask.from,
        ask.to,
        limit,
        |at| read_day(cx, &item, at, &opts),
        |at, from| daily(cx, &ask.item, at, from),
        || holds_priced(cx, &item),
        |held| read_now((ask.to, now()), held, || read_whole(cx, &item, None), &opts),
    )?;
    Ok(priced.iter().map(row).collect())
}

/// `item`'s daily bars from `from`, as a read at `at` answers them.
fn daily(cx: &Cx, item: &Item, at: i64, from: i64) -> Result<Batch<Bars>, Refusal> {
    cx.get(&Bars::of(item).word("timeframe", "D").from(from).at(at))
}

/// The kernel's clock, UTC seconds.
fn now() -> i64 {
    let pin = std::env::var("TAJI_CLOCK").ok();
    // Built on the SDK alone, GEX has no `taji_types::clock`: `clock` reads the pin that one does.
    #[allow(clippy::disallowed_methods)]
    let real = jiff::Timestamp::now().as_second();
    clock(pin.as_deref(), real)
}

fn is_future(item: &Item) -> bool {
    item.class == "future"
}
