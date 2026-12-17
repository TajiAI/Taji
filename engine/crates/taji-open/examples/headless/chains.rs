//! `fake`'s option chain on [`crate::fake::SYMBOL`] and, the same chain, on
//! each planted drift symbol: a call and a put at each whole-dollar strike
//! from [`LOW`] to [`HIGH`], on two expiries counted from the ask's New York
//! day, every premium [`mid`] of its strike and right.

use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use serde_json::Value;
use taji_plugin::vendor::brokerage::OptionRight;
use taji_plugin::vendor::brokerage::chain::ChainRow;
use taji_plugin::vendor::chain::chain_body;
use taji_plugin::vendor::{Unit, VendorError, read};

pub const LOW: i64 = 90;
pub const HIGH: i64 = 112;
/// The spot the chain states: [`crate::fake::QUOTE`]'s last.
pub const SPOT_CENTS: i64 = 10_115;
/// A contract's bid and ask sit this many cents either side of its [`mid`].
pub const HALF_SPREAD: i64 = 5;
const VOLUME: u64 = 100;
const OPEN_INTEREST: u64 = 500;
/// The put strike held heavy so gex has a put wall inside the fake day's range (99.9 to 100.8); the call wall stays at 102.
const PUT_WALL: i64 = 100;
const PUT_WALL_INTEREST: u64 = 1_000;

/// A contract's mid in cents: its intrinsic value at [`SPOT_CENTS`] plus
/// 300 cents of time value less 20 for each dollar its strike lies from 101.
pub fn mid(strike: Decimal, right: OptionRight) -> i64 {
    let dollars = strike.to_i64().expect("a whole-dollar strike");
    let intrinsic = match right {
        OptionRight::Call => SPOT_CENTS - dollars * 100,
        OptionRight::Put => dollars * 100 - SPOT_CENTS,
    }
    .max(0);
    intrinsic + 300 - 20 * (dollars - 101).abs()
}

/// `row`'s bid, ask and last off its [`mid`], quoted now.
fn priced(row: &mut ChainRow) {
    let cents = |c| Some(Decimal::new(c, 2));
    let mid = mid(row.strike, row.right);
    row.bid = cents(mid - HALF_SPREAD);
    row.ask = cents(mid + HALF_SPREAD);
    row.last = cents(mid);
    row.ts = Some(taji_types::clock::now());
}

/// The chain ask `ask` names: both expiries, the month out and the 15th of
/// the next month, whole, windowed and centred as the ask words say.
pub fn read(ask: &Unit) -> Result<Value, VendorError> {
    let (underlying, _) = read::underlying(ask)?;
    if underlying != crate::fake::SYMBOL && crate::fake::planted_key(&underlying).is_none() {
        return Err(VendorError::NoSource(format!(
            "fake lists chains of {} and its planted symbols alone, not {underlying}",
            crate::fake::SYMBOL
        )));
    }
    let window = read::chain_window(ask, taji_types::clock::now().as_second())?;
    let days = |date: jiff::civil::Date, n| date.checked_add(jiff::Span::new().days(n)).unwrap();
    let next_month = days(window.today.last_of_month(), 1);
    let mut rows = Vec::new();
    for expiry in [days(window.today, 30), days(next_month, 14)] {
        for strike in LOW..=HIGH {
            for letter in ['C', 'P'] {
                let contract = format!(
                    "{underlying}{:02}{:02}{:02}{letter}{:08}",
                    expiry.year() % 100,
                    expiry.month(),
                    expiry.day(),
                    strike * 1000
                );
                let mut row = ChainRow::listing(&underlying, &contract).expect("an OSI spelling");
                priced(&mut row);
                row.volume = Some(VOLUME);
                row.open_interest = Some(if letter == 'P' && strike == PUT_WALL {
                    PUT_WALL_INTEREST
                } else {
                    OPEN_INTEREST
                });
                rows.push(row);
            }
        }
    }
    Ok(chain_body(
        &underlying,
        crate::fake::provider(),
        Some(Decimal::new(SPOT_CENTS, 2)),
        rows,
        &window,
        Vec::new(),
    ))
}

/// Each leg's quote onto its row.
pub fn quote_legs(rows: &mut [ChainRow]) {
    rows.iter_mut().for_each(priced);
}
