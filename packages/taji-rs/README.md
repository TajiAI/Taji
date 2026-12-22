# taji-sdk

Taji's Rust plugin SDK: a plugin process speaking `taji-plugin/1` on stdio.

```rust
fn main() {
    taji_sdk::serve(include_str!("../taji-plugin.toml"), |p| {
        p.verb("echo/say", |_, call| Ok(call.args["text"].clone()));
    })
}
```

`serve` holds what you register to your `taji-plugin.toml` before it says hello: a verb, node, pull or product the manifest does not declare, or the reverse, exits 1 naming the fix. Each call runs on its own thread; `Cx::get` reads the hub as typed rows (`Batch::cursor` where the answer is only a page: `Query::cursor` reads the next; `provider` and `sampled` name a trades tape) and `Cx::stream` opens a live feed. An answer over 16 MiB as one line, which the kernel would end the process for, is sent as `413 too_large` instead; `Product::narrow` says how to narrow a read.

## Desks

A `[[kernel.nodes]]` path holding `{` is a `pull`, answered on each read Taji does not keep; `Cx::changed` names a path whose value moved. `Cx::desks` is the kernel's desk list, and `on_desk` is told each move, in order; `Cx::records` says whether the kernel keeps desk record folders on this boot (`false` on a snapshot or stateless one).

```rust
p.pull("desk/{desk}/levels/now", |_, read| Ok(levels_of(&read.bindings["desk"])))
    .on_desk(|_, mv| {
        if let DeskMove::Deleted(desk) = mv {
            forget(&desk);
        }
    })
    .verb("desk/{desk}/levels/watch", |cx, call| {
        let desk = call.bindings["desk"].as_str().unwrap_or_default();
        watch(desk, &call.args);
        cx.changed(&format!("desk/{desk}/levels/now"));
        cx.field(&format!("desk/{desk}"), "levels", json!({ "watching": true }));
        cx.search(desk, ["gamma levels"], None);
        Ok(json!({}))
    });
```

`Cx::event` adds a row to the events log, `Cx::notice` also toasts it in Taji's window (`notices = true`, at most once every 30 s), and `Cx::busy` names what Quit would stop.

## History and purchases

`Cx::scan` reads the store as of an instant and buys nothing. It yields each frame of rows, then, once at its end, the symbols the store does not hold; taking frames sends `more`, and dropping it early sends `stop`. `Cx::held` lists what the store holds.

```rust
for scanned in cx.scan(&History::of("chains", ["equity:SPY"], at).from(from))? {
    match scanned {
        Scanned::Rows(frame) => fold(&frame.rows),
        Scanned::Missing(missing) => backfill = missing,
    }
}
```

`Cx::buy` buys, or with `quote` prices, only inside a verb call still open and bound to a desk, which it names, under the budget you set for the plugin in Taji's window. A chain is bought as of now: `/fetch` drops a chain's `from`, `to` and `at`.

```rust
let fetched = cx.buy(&Buy::of(&call, "chains").word("symbols", "equity:SPY"))?;
```

## Stream

`every` is a `Duration` to the millisecond. `chains` sends at most one snapshot each `every` cell; `depth` sends each known symbol's last book at every `every` close (rows the slice saw and pulled at `size` 0, each with its `peak`), or every book update without it; `trades` is lossless, every row sent, and `every` does not compile on it.

```rust
p.product::<Level>().live(|cx, sub| {
    for batch in cx.stream(Chains::of(sub.item()).every(Duration::from_secs(60)))? {
        if sub.push(compute(&batch)).is_err() {
            break;
        }
    }
    Ok(())
});
```

A lossless batch carries any `gap`, the rows Taji could not hold for you:

```rust
for batch in cx.stream(Trades::of(sub.item()))? {
    if let Some(gap) = batch.gap {
        lost += gap.to_seq - gap.from_seq + 1;
    }
    for trade in &batch.rows {
        fold(trade);
    }
}
```

A `depth` frame is one `symbol`'s book at `knowable_ms`; `Depth::of(item).ticks(5).levels(10)` folds it. A frame with `shut: Some(reason)` and no rows says that book is gone (a lapse); the feed goes on and the book returns. A backend with nothing to publish calls `sub.shut(reason)`; its next push resumes.

`Feed<P>` is an `Iterator<Item = Batch<P>>` that stops on a kernel `end` frame, when its enclosing `live` sub leaves the set, or when dropped (sending `unsubscribe`). When `live` returns after the kernel ended its feed, the sub ends with that refusal (`feed.ended()` reads it too).

## Strategies

The SDKs' name for a strategy is `automation`. A plugin declaring `[orders]` proposes a strategy with `Cx::propose` (`Cx::check` names what an arm would meet now); nothing trades until you arm it in Taji's window. An armed child's program speaks `taji-automation/1` through `automation::Program`:

```rust
use taji_sdk::automation::{Decision, Program};

fn main() {
    let (lane, hello) = Program::new()
        .on_park(|_| {})
        .on_seated(|t, _| {
            let _ = t.policy(&policy());
        })
        .start();
    for d in lane.pending() {
        lane.turn(|t| {
            let d = t.decide(&d)?;
            d.unplaced().try_for_each(|i| t.place(i).map(drop))
        })
        .ok();
    }
    for fed in lane.feed().expect("its feed") {
        if wants(&hello.params, &fed.fact) {
            let _ = lane.turn(|t| {
                let d = t.decide(&Decision::new(next_id(), "buy").order(order()))?;
                t.place(&d.intents()[0])
            });
        }
    }
}
```

Asks run inside `Lane::turn`. A `park` is answered once the turn in progress ends and `on_park` returns; until the next `seated` each ask is refused `Error::Parked`. `on_seated` runs in a turn of its own, for the hello's `seated` too. A place names an `Intent` of a `Decided` alone. `decide` records the decision and its intent ids under `taji-sdk/` in `HOME` before it asks, and each place answered is marked there, so a restarted program sends them again from `Lane::pending`: the kernel answers the first stamp and places nothing twice. `Lane::feed` resumes after the last fact it yielded, its cursor kept in the same directory, never from `Seated::through`, which a restarted child is told as of the last seat. A row holds one `Lane::feed` and one `Lane::bars` at a time: its next ends the one before, whose `ended()` reads `Error::Replaced`. Each refusal is an `automation::Error` by its word (`Lane`, `Side`, `Held`, `Parked`, `BadAsk`, `Replaced`, the door's). Orders, positions, facts' rows, bars and the discrepancy policy are the kernel's JSON as it is.

A plugin's `process` row trades through `Cx::automation("<desk>/<name>")`, the same `Lane`, each ask naming it; `Plugin::on_park` and `Plugin::on_seated` hear its calls, and `Cx::hold` and `Cx::release` hold and release it as its source.

The protocol is `docs/plugins/protocol.md` in the Taji repository; the manifest, `docs/plugins/manifest.md`.
