//! What the user's IB market data grants, per class, off one snapshot each:
//! equity off AAPL, crypto off BTC, index off SPX, future off ES's front
//! contract, future option off the first strike of that contract's nearest
//! expiry; an option reads unknown (`None`).

use std::collections::BTreeMap;
use std::time::Duration;

use ibapi::contracts::{Contract, ContractDetails, OptionRight, SecurityType};
use taji_plugin::vendor::brokerage::InstrumentClass;
use taji_plugin::vendor::brokerage::data_request::Access;

use crate::contract::contract_of;
use crate::data::future_contracts;
use crate::{Snapshot, Tws};

/// How long one snapshot may take before its class reads `Unknown`.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// IB's delayed tick ids (delayed bid through delayed close).
const DELAYED: std::ops::RangeInclusive<i32> = 66..=76;
/// The delayed model option computation, apart from the range above.
const DELAYED_MODEL: i32 = 83;

/// Codes that say the user holds no data for the ask: 354 not subscribed,
/// 10089 needs an API subscription, 10167 delayed not available, 162 no
/// permission, 10189 no tick-by-tick subscription.
pub const REFUSED: [i32; 5] = [354, 10089, 10167, 162, 10189];

/// How late IB's delayed data arrives, 15 to 20 minutes (`plugins/ibkr/README.md`).
pub const LATE_S: i64 = 900;

/// Advisories that say the ticks after them are delayed.
const DELAYED_FOLLOWS: [i32; 2] = [10167, 10089];

/// One snapshot's verdict: delayed ticks, or any tick after a delayed
/// advisory, read `Delayed`; any other tick `Realtime`; a refusal `Refused`;
/// silence `None`.
#[must_use]
pub fn verdict(snapshot: &Snapshot) -> Option<Access> {
    let advised = snapshot
        .refused
        .is_some_and(|code| DELAYED_FOLLOWS.contains(&code));
    if snapshot
        .ticks
        .iter()
        .any(|t| DELAYED.contains(t) || *t == DELAYED_MODEL)
        || (advised && !snapshot.ticks.is_empty())
    {
        Some(Access::Delayed { late_s: LATE_S })
    } else if !snapshot.ticks.is_empty() {
        Some(Access::Realtime)
    } else if snapshot.refused.is_some_and(|code| REFUSED.contains(&code)) {
        Some(Access::Refused)
    } else {
        None
    }
}

/// Every class's verdict, `None` unknown.
pub async fn probe(tws: &dyn Tws) -> BTreeMap<InstrumentClass, Option<Access>> {
    let mut out: BTreeMap<InstrumentClass, Option<Access>> = InstrumentClass::ALL
        .into_iter()
        .map(|class| (class, None))
        .collect();
    let snap = |item: &'static str| async move {
        let item = item.parse().ok()?;
        let contract = contract_of(
            &item,
            taji_plugin::vendor::brokerage::EquitySession::Regular,
        )
        .ok()?;
        tokio::time::timeout(
            PROBE_TIMEOUT,
            tws.market_data_snapshot(contract, PROBE_TIMEOUT),
        )
        .await
        .ok()?
        .ok()
    };
    let (equity, crypto, index) = tokio::join!(
        snap("equity:AAPL"),
        snap("crypto:BTC/USD"),
        snap("index:SPX")
    );
    for (class, answer) in [
        (InstrumentClass::Equity, equity),
        (InstrumentClass::Crypto, crypto),
        (InstrumentClass::Index, index),
    ] {
        if let Some(snapshot) = answer {
            out.insert(class, verdict(&snapshot));
        }
    }
    if let Ok(Ok(listed)) = tokio::time::timeout(PROBE_TIMEOUT, future_contracts(tws, "ES")).await
        && let Some(front) = listed.into_iter().next()
    {
        let answer = tokio::time::timeout(
            PROBE_TIMEOUT,
            tws.market_data_snapshot(front.contract.clone(), PROBE_TIMEOUT),
        )
        .await;
        if let Ok(Ok(snapshot)) = answer {
            out.insert(InstrumentClass::Future, verdict(&snapshot));
        }
        if let Ok(Some(fop)) = tokio::time::timeout(PROBE_TIMEOUT, first_fop(tws, &front)).await {
            let answer =
                tokio::time::timeout(PROBE_TIMEOUT, tws.market_data_snapshot(fop, PROBE_TIMEOUT))
                    .await;
            if let Ok(Ok(snapshot)) = answer {
                out.insert(InstrumentClass::FutureOption, verdict(&snapshot));
            }
        }
    }
    out
}

/// The call on `front`'s nearest expiry's first strike, off its chain.
async fn first_fop(tws: &dyn Tws, front: &ContractDetails) -> Option<Contract> {
    let c = &front.contract;
    let chains = tws
        .option_chain(
            c.symbol.as_str().to_string(),
            SecurityType::Future,
            c.contract_id,
            c.exchange.as_str().to_string(),
        )
        .await
        .ok()?;
    let (expiry, chain) = chains
        .iter()
        .flat_map(|chain| chain.expirations.iter().map(move |e| (e, chain)))
        .min_by_key(|(e, _)| e.to_string())?;
    let strike = chain.strikes.iter().copied().min_by(f64::total_cmp)?;
    let ask = Contract {
        symbol: c.symbol.clone(),
        security_type: Some(SecurityType::FuturesOption),
        last_trade_date_or_contract_month: Some(expiry.clone()),
        strike: Some(strike),
        right: Some(OptionRight::Call),
        trading_class: chain.trading_class.clone(),
        exchange: chain.exchange.as_str().into(),
        currency: "USD".into(),
        ..Contract::default()
    };
    Some(
        tws.contract_details(ask)
            .await
            .ok()?
            .into_iter()
            .next()?
            .contract,
    )
}

#[cfg(test)]
mod tests {

    fn it(text: &str) -> taji_plugin::vendor::brokerage::Subject {
        text.parse().expect("an item")
    }
    use super::*;
    use crate::fake::FakeTws;

    fn snap(ticks: &[i32], refused: Option<i32>) -> Snapshot {
        Snapshot {
            ticks: ticks.to_vec(),
            refused,
            ..Snapshot::default()
        }
    }

    fn delayed() -> Option<Access> {
        Some(Access::Delayed { late_s: LATE_S })
    }

    #[test]
    fn the_ticks_and_the_codes_read_as_verdicts() {
        assert_eq!(verdict(&snap(&[1, 2, 4], None)), Some(Access::Realtime));
        assert_eq!(verdict(&snap(&[66, 67, 68], Some(10167))), delayed());
        for code in REFUSED {
            assert_eq!(
                verdict(&snap(&[], Some(code))),
                Some(Access::Refused),
                "{code}"
            );
        }
        assert_eq!(verdict(&snap(&[], Some(2104))), None);
        assert_eq!(verdict(&snap(&[], None)), None);
    }

    #[tokio::test(start_paused = true)]
    async fn equity_crypto_index_and_future_are_probed_and_an_option_stays_unknown() {
        let fake = FakeTws::default();
        *fake.symbol_snapshots.lock().unwrap() = vec![
            ("AAPL".into(), snap(&[66], None)),
            ("BTC".into(), snap(&[1, 2], None)),
            ("SPX".into(), snap(&[], Some(354))),
        ];
        let map = probe(&fake).await;
        assert_eq!(map[&InstrumentClass::Equity], delayed());
        assert_eq!(map[&InstrumentClass::Crypto], Some(Access::Realtime));
        assert_eq!(map[&InstrumentClass::Index], Some(Access::Refused));
        for class in [
            InstrumentClass::Future,
            InstrumentClass::FutureOption,
            InstrumentClass::Option,
        ] {
            assert_eq!(map[&class], None, "{class:?}: no ES listed");
        }

        let mut front = ibapi::contracts::ContractDetails {
            contract: contract_of(
                &it("future:ESZ26"),
                taji_plugin::vendor::brokerage::EquitySession::Regular,
            )
            .unwrap(),
            ..ibapi::contracts::ContractDetails::default()
        };
        front.contract.contract_id = 7;
        front.real_expiration_date = crate::contract::expiry_field("20991218");
        fake.details(vec![front]);
        fake.snapshots
            .lock()
            .unwrap()
            .push((7, snap(&[], Some(354))));
        let map = probe(&fake).await;
        assert_eq!(map[&InstrumentClass::Future], Some(Access::Refused));
        assert_eq!(map[&InstrumentClass::Equity], delayed());
        assert_eq!(map[&InstrumentClass::FutureOption], None, "no chain listed");

        *fake.chains.lock().unwrap() = vec![crate::fake::ChainRow {
            trading_class: "ES".into(),
            multiplier: "50".into(),
            exchange: "CME".into(),
            expirations: vec!["20261218".into(), "20261016".into()],
            strikes: vec![6000.0, 5000.0],
        }];
        let mut fop = ibapi::contracts::ContractDetails {
            contract: contract_of(
                &it("future_option:ESZ26 C5000"),
                taji_plugin::vendor::brokerage::EquitySession::Regular,
            )
            .unwrap(),
            ..ibapi::contracts::ContractDetails::default()
        };
        fop.contract.contract_id = 9;
        fake.option_details
            .lock()
            .unwrap()
            .push(("ES 20261016 C".into(), vec![fop]));
        fake.snapshots.lock().unwrap().push((9, snap(&[1], None)));
        let map = probe(&fake).await;
        assert_eq!(map[&InstrumentClass::FutureOption], Some(Access::Realtime));
        let asked = fake.details_asked.lock().unwrap().last().cloned().unwrap();
        assert_eq!(
            (
                asked.strike,
                asked.trading_class.as_str(),
                asked.exchange.as_str()
            ),
            (Some(5000.0), "ES", "CME")
        );
        assert_eq!(fake.chains_asked.lock().unwrap().last().unwrap().2, 7);

        fake.symbol_snapshots.lock().unwrap().clear();
        assert_eq!(probe(&fake).await[&InstrumentClass::Equity], None);
    }
}
