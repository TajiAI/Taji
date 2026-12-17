//! `docs/reference/coverage/ranks.md`: the order the hub tries providers in, per class,
//! product and span, off [`source::order`] and [`details::ranks`], never a
//! table of its own.

use taji_brokerage::{DataProduct, Get, InstrumentClass, Interval, ProviderId};
use taji_trading::hub::products::{self, Span};
use taji_trading::hub::{capped, details};

use super::panels::{ask, covered, names, order};

const SPANS: [(Span, &str); 3] = [
    (Span::History, "history"),
    (Span::Now, "now"),
    (Span::Live, "live"),
];

fn bars_ask(class: InstrumentClass, interval: Interval, now: i64) -> Get {
    let (mut g, _) = ask(DataProduct::Bars, class, now);
    g.timeframe = Some(interval.timeframe());
    g
}

/// One table row: `g` ordered with `every` linked.
fn row(
    out: &mut String,
    labels: (&str, &str, &str),
    g: &Get,
    span: Span,
    class: InstrumentClass,
    every: &[ProviderId],
    now: i64,
) {
    let all = order(g, span, class, every.to_vec(), covered(), now).unwrap_or_default();
    let (product, span, interval) = labels;
    out.push_str(&format!(
        "| {} | {product} | {span} | {interval} | {} |\n",
        class.wire(),
        names(&all),
    ));
}

/// `docs/reference/coverage/ranks.md`.
#[must_use]
pub fn render_ranks() -> String {
    let now = taji_types::clock::now().as_second();
    let every: Vec<ProviderId> = capped().into_iter().map(|(p, _)| p).collect();
    let mut out = format!("# Ranks\n\n{}\n\n", super::GENERATED);
    out.push_str(
        "Off `hub/source.rs` `order`. \
         Keys in order: plan first in bars and now (`grants::rank`, every provider at its realtime plan), a tie-break after \
         `products::reference_rank` in other history; bars history: `data_request::rank_key` \
         (free before metered, volume, `place`, higher `rate_per_min`); other history and now: `products::reference_rank`, \
         metered last, `place`; live: `stream_rank`, `place`; Yahoo after every other outside bars; \
         `details`: `RANK` per group. \
         Every provider with a bars row is linked; unlinking a provider drops it and leaves the rest in order. \
         Forex is left out; `1h` is the `30m` row; a live chain is asked at one expiry.\n\n\
         | Class | Product | Span | Interval | Order |\n|---|---|---|---|---|\n",
    );
    for class in InstrumentClass::ALL
        .into_iter()
        .filter(|c| *c != InstrumentClass::Forex)
    {
        for product in DataProduct::ALL {
            if product == DataProduct::Details {
                for (group, order) in details::ranks(class) {
                    out.push_str(&format!(
                        "| {} | details.{group} | history | — | {} |\n",
                        class.wire(),
                        order.join(", ")
                    ));
                }
                continue;
            }
            for (span, word) in SPANS {
                let read = (capped().into_iter())
                    .any(|(p, _)| products::reads(p).contains(&(class, product, span)));
                if !read {
                    continue;
                }
                if product == DataProduct::Bars && span == Span::History {
                    for interval in Interval::ALL {
                        let g = bars_ask(class, interval, now);
                        let labels = ("bars", word, interval.wire());
                        row(&mut out, labels, &g, span, class, &every, now);
                    }
                } else {
                    let (mut g, _) = ask(product, class, now);
                    // A live chain is one expiry: a venue refuses the ask without it.
                    if product == DataProduct::Chains && span == Span::Live {
                        g.words.insert("expiry".into(), "2026-12-18".into());
                    }
                    row(
                        &mut out,
                        (product.wire(), word, "—"),
                        &g,
                        span,
                        class,
                        &every,
                        now,
                    );
                }
            }
        }
    }
    out
}
