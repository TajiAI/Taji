use std::collections::BTreeMap;

use jiff::Timestamp;
use jiff::civil::Date;
use taji_sdk::hub::{Trade, Trades};
use taji_sdk::{Decimal, serve};

taji_sdk::products!();

const NS: i64 = 1_000_000_000;

fn main() {
    serve(include_str!("../taji-plugin.toml"), |p| {
        p.product::<Prints>().live(|cx, sub| {
            let min_usd = Decimal::from(sub.words().min_usd);
            for batch in cx.stream(Trades::of(sub.item()))? {
                for print in batch.rows.iter().filter_map(|t| print(t, min_usd)) {
                    if sub.push(print).is_err() {
                        return Ok(());
                    }
                }
            }
            Ok(())
        });
        p.product::<Levels>().live(|cx, sub| {
            let min_usd = Decimal::from(sub.words().min_usd);
            let mut session = Session::default();
            for batch in cx.stream(Trades::of(sub.item()))? {
                if let Some(levels) = session.add(&batch.rows, min_usd)
                    && sub.push(levels).is_err()
                {
                    break;
                }
            }
            Ok(())
        });
        p.product::<Share>().live(|cx, sub| {
            let mut minute = Minute::default();
            for batch in cx.stream(Trades::of(sub.item()))? {
                for share in batch.rows.iter().filter_map(|t| minute.add(t)) {
                    if sub.push(share).is_err() {
                        return Ok(());
                    }
                }
            }
            Ok(())
        });
    });
}

fn ns(t: &Trade) -> i64 {
    t.ts_event.unwrap_or(t.ts_init)
}

/// The print's size and notional, where it states off_exchange and its notional reaches `min_usd`.
fn block(t: &Trade, min_usd: Decimal) -> Option<(Decimal, Decimal)> {
    if t.off_exchange != Some(true) {
        return None;
    }
    let size = t.size?;
    let notional = t.price * size;
    (notional >= min_usd).then_some((size, notional))
}

fn print(t: &Trade, min_usd: Decimal) -> Option<Prints> {
    let (size, notional) = block(t, min_usd)?;
    Some(Prints {
        ts_utc: ns(t) / NS,
        ts_ms: ns(t) / 1_000_000,
        price: t.price,
        size: f64::try_from(size).ok()?,
        notional: f64::try_from(notional).ok()?,
        side: match t.aggressor.as_deref() {
            Some("buy") => 1,
            Some("sell") => -1,
            _ => 0,
        },
    })
}

/// The blocks of the current New York day, by price.
#[derive(Default)]
struct Session {
    day: Date,
    by_price: BTreeMap<Decimal, Decimal>,
}

impl Session {
    /// Folds the batch's blocks in; the profile row, stamped at the last of them, where there was one.
    fn add(&mut self, rows: &[Trade], min_usd: Decimal) -> Option<Levels> {
        let mut last = None;
        for t in rows {
            let Some((_, notional)) = block(t, min_usd) else {
                continue;
            };
            let Some(day) = ny_day(ns(t) / NS) else {
                continue;
            };
            if day != self.day {
                self.day = day;
                self.by_price.clear();
            }
            *self.by_price.entry(t.price).or_default() += notional;
            last = Some(ns(t) / NS);
        }
        Some(Levels {
            ts_utc: last?,
            price: self.by_price.keys().copied().collect(),
            value: self
                .by_price
                .values()
                .map(|&v| f64::try_from(v).ok())
                .collect::<Option<_>>()?,
        })
    }
}

/// The minute being summed, `start` its first second.
#[derive(Default)]
struct Minute {
    start: i64,
    off: Decimal,
    on: Decimal,
}

impl Minute {
    /// Adds the print; the row of the minute it closed, where that had a stated print.
    fn add(&mut self, t: &Trade) -> Option<Share> {
        let start = ns(t) / NS / 60 * 60;
        let closed = (start > self.start)
            .then(|| {
                std::mem::replace(
                    self,
                    Minute {
                        start,
                        ..Minute::default()
                    },
                )
            })
            .and_then(|m| m.row());
        match (t.off_exchange, t.size) {
            (Some(true), Some(size)) => self.off += size,
            (Some(false), Some(size)) => self.on += size,
            _ => {}
        }
        closed
    }

    fn row(&self) -> Option<Share> {
        let total = self.off + self.on;
        if total.is_zero() {
            return None;
        }
        Some(Share {
            ts_utc: self.start,
            share: f64::try_from(self.off / total).ok()?,
            volume: f64::try_from(total).ok()?,
        })
    }
}

/// The New York calendar day of `ts` (UTC seconds).
fn ny_day(ts: i64) -> Option<Date> {
    Some(
        Timestamp::from_second(ts)
            .ok()?
            .in_tz("America/New_York")
            .ok()?
            .date(),
    )
}

#[cfg(test)]
mod tests;
