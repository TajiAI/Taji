# taji-sdk

Taji's Rust plugin SDK: a plugin process speaking `taji-plugin/1` on stdio.

```rust
fn main() {
    taji_sdk::serve(include_str!("../taji-plugin.toml"), |p| {
        p.verb("echo/say", |_, call| Ok(call.args["text"].clone()));
    })
}
```

`serve` holds what you register to your `taji-plugin.toml` before it says hello: a verb, node or product the manifest does not declare, or the reverse, exits 1 naming the fix. Each call runs on its own thread; `Cx::get` reads the hub as typed rows and `Cx::stream` opens a live feed.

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

The protocol is `docs/plugins/protocol.md` in the Taji repository; the manifest, `docs/plugins/manifest.md`.
