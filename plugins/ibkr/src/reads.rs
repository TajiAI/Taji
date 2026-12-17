//! The account's money off `reqAccountSummary`, verbatim, the venue's
//! clock and routes, and a contract's point value.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use rust_decimal::Decimal;
use taji_plugin::vendor::brokerage::BrokerageError;
use taji_plugin::vendor::brokerage::traits::{Money, VenueClock, VenueReads, VenueRoute};

use crate::Tws;

/// The tags [`IbkrReads::money`] reads, and `AccountType`, which the link
/// ceremony writes as a row's `kind`.
pub const SUMMARY_TAGS: &[&str] = &[
    "AccountType",
    "NetLiquidation",
    "TotalCashValue",
    "BuyingPower",
    "MaintMarginReq",
];

pub struct IbkrReads {
    tws: Arc<dyn Tws>,
    account: String,
}

impl IbkrReads {
    #[must_use]
    pub fn new(tws: Arc<dyn Tws>, account: String) -> Self {
        Self { tws, account }
    }
}

impl VenueReads for IbkrReads {
    fn money(
        &self,
        account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Money, BrokerageError>> + Send + '_>> {
        let _ = account;
        Box::pin(async move {
            let summary = self.tws.account_summary(SUMMARY_TAGS).await?;
            let rows = summary.rows;
            let tag = |name: &str| {
                rows.iter()
                    .find(|r| r.account == self.account && r.tag == name)
                    .map(|r| r.value.clone())
            };
            Ok(Money {
                equity: tag("NetLiquidation").ok_or_else(|| {
                    BrokerageError::Provider("ibkr: no NetLiquidation for the account".into())
                })?,
                cash: tag("TotalCashValue"),
                buying_power: tag("BuyingPower"),
                regt_buying_power: None,
                options_buying_power: None,
                non_marginable_buying_power: None,
                maintenance_margin: tag("MaintMarginReq"),
                options_level: None,
                shorting_enabled: None,
                asof_utc: summary.asof_utc,
            })
        })
    }

    /// SPY's listed hours against the Gateway's time (`data::clock`).
    fn clock(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<Option<VenueClock>, BrokerageError>> + Send + '_>> {
        Box::pin(async move { Ok(crate::data::clock(self.tws.as_ref()).await?) })
    }

    fn routes(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Vec<VenueRoute>>, BrokerageError>> + Send + '_>>
    {
        Box::pin(async move { Ok(Some(crate::data::routes(self.tws.as_ref()).await?)) })
    }

    /// The contract details' multiplier: a future's or future option's
    /// dollars per point.
    fn multiplier(
        &self,
        contract: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Decimal>, BrokerageError>> + Send + '_>> {
        let contract = contract.to_string();
        Box::pin(async move {
            let details =
                crate::contract::listing(self.tws.as_ref(), &crate::contract::untyped(&contract)?)
                    .await?;
            // A cent-quoted grain (ZC, magnifier 100) is dollars per cent / 100.
            let magnifier = Decimal::from(details.price_magnifier.max(1));
            Ok(details
                .contract
                .multiplier
                .and_then(|m| m.to_string().parse::<Decimal>().ok())
                .filter(|m| *m > Decimal::ZERO)
                .map(|m| m / magnifier))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeTws;

    #[tokio::test]
    async fn money_is_the_accounts_own_summary_verbatim() {
        let fake = Arc::new(FakeTws::default());
        *fake.summary.lock().unwrap() = [
            ("DU1", "NetLiquidation", "1000000.00"),
            ("DU1", "TotalCashValue", "999000.50"),
            ("DU1", "BuyingPower", "4000000.00"),
            ("DU2", "NetLiquidation", "5.00"),
        ]
        .map(|(a, t, v)| (a.to_string(), t.to_string(), v.to_string()))
        .to_vec();
        let money = IbkrReads::new(fake.clone(), "DU1".into())
            .money("")
            .await
            .unwrap();
        assert_eq!(money.equity, "1000000.00");
        assert_eq!(money.cash.as_deref(), Some("999000.50"));
        assert_eq!(money.maintenance_margin, None);
        assert!(IbkrReads::new(fake, "DU3".into()).money("").await.is_err());
    }

    /// Dollars per point off the contract's details: a future's and a future
    /// option's multiplier, `None` where IB states none.
    #[tokio::test]
    async fn a_multiplier_is_the_contract_details_over_its_magnifier() {
        let row = |symbol: &str, multiplier: &str, magnifier: i32| {
            let mut contract = crate::contract::contract_of(
                &crate::contract::untyped(symbol).unwrap(),
                taji_plugin::vendor::brokerage::EquitySession::Regular,
            )
            .unwrap();
            contract.multiplier = multiplier.parse().ok();
            contract.currency = "USD".into();
            contract.contract_id = 1;
            ibapi::contracts::ContractDetails {
                contract,
                price_magnifier: magnifier,
                ..ibapi::contracts::ContractDetails::default()
            }
        };
        let fake = Arc::new(FakeTws::default());
        let reads = IbkrReads::new(fake.clone(), "DU1".into());
        fake.details(vec![row("MNQZ26", "2", 1)]);
        assert_eq!(
            reads.multiplier("MNQZ26").await.unwrap(),
            Some(rust_decimal::Decimal::from(2))
        );
        fake.details(vec![row("NQZ26 C30500 Q1A", "20", 1)]);
        assert_eq!(
            reads.multiplier("NQZ26 C30500 Q1A").await.unwrap(),
            Some(rust_decimal::Decimal::from(20))
        );
        fake.details(vec![row("ZCZ26", "5000", 100)]);
        assert_eq!(
            reads.multiplier("ZCZ26").await.unwrap(),
            Some(rust_decimal::Decimal::from(50))
        );
        fake.details(vec![row("MNQZ26", "", 1)]);
        assert_eq!(reads.multiplier("MNQZ26").await.unwrap(), None);
    }
}
