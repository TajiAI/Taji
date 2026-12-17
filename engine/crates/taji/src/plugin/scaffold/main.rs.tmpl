use std::collections::BTreeMap;
use std::time::Duration;

use taji_sdk::hub::{Batch, Chains};
use taji_sdk::{Decimal, serve};

taji_sdk::products!();

fn main() {
    serve(include_str!("../taji-plugin.toml"), |p| {
        p.product::<Levels>().live(|cx, sub| {
            for batch in cx.stream(Chains::of(sub.item()).every(Duration::from_secs(60)))? {
                if let Some(level) = row(sub.words(), &batch)
                    && sub.push(level).is_err()
                {
                    break;
                }
            }
            Ok(())
        });
    });
}

fn row(words: &LevelsWords, batch: &Batch<Chains>) -> Option<Levels> {
    let spot = batch.rows.iter().find_map(|c| c.spot).or(batch.spot)?;
    let min_oi = Decimal::from(words.min_oi);
    let (mut calls, mut puts) = (BTreeMap::new(), BTreeMap::new());
    for c in &batch.rows {
        let Some(oi) = c
            .open_interest
            .filter(|&oi| oi > Decimal::ZERO && oi >= min_oi)
        else {
            continue;
        };
        match c.right.to_ascii_lowercase().as_str() {
            "call" => *calls.entry(c.strike).or_default() += oi,
            "put" => *puts.entry(c.strike).or_default() += oi,
            _ => {}
        }
    }
    let peak = |side: &BTreeMap<Decimal, Decimal>| {
        side.iter()
            .max_by_key(|&(_, oi)| oi)
            .map(|(&strike, _)| strike)
    };
    let call_oi: Decimal = calls.values().copied().sum();
    let put_oi: Decimal = puts.values().copied().sum();
    let put_call = (call_oi > Decimal::ZERO)
        .then(|| f64::try_from(put_oi).ok().zip(f64::try_from(call_oi).ok()))
        .flatten()
        .map(|(p, c)| p / c);
    Some(Levels {
        ts_utc: batch.knowable_utc,
        spot,
        call_peak: peak(&calls),
        put_peak: peak(&puts),
        put_call,
    })
}
