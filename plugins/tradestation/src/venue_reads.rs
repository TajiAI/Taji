//! `TsVenueReads` -- the account's money, as `taji_plugin::vendor::brokerage::VenueReads`.
//!
//! [`crate::balances::fetch_money`] reports the BROKER's own `Equity`,
//! `CashBalance` and `BuyingPower` verbatim rather than a P&L re-derived from
//! fills; `routes` the venue's route list; `multiplier` a contract's symbol detail. The
//! venue has no clock endpoint, so `clock` reads `None` -- a declaration, not a
//! failed read. `groups` is the account's custom position groups, the venue's own.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use rust_decimal::Decimal;
use taji_plugin::vendor::brokerage::{
    BrokerageError, Membership, Money, VenueClock, VenueReads, VenueRoute,
};

use crate::auth::TokenStore;
use crate::balances;
use crate::futures_broker::map_err;
use crate::groups;
use crate::http::{Env, TsClient};
use crate::orders;
use crate::ratelimit::RateLimits;
use crate::symbols;

pub struct TsVenueReads {
    client: TsClient,
    venue_account: String,
    account: String,
    options_level: Option<String>,
    shorting_enabled: Option<bool>,
}

impl TsVenueReads {
    /// `env` is the arm's: the practice account's money lives on the SIM host,
    /// and asking the live host for it would answer about a different account.
    /// `venue_account` is the venue's own `AccountID`, which is what the
    /// balances URL carries. `account` is the name callers pass to
    /// [`VenueReads::money`], and the only one it answers for.
    #[must_use]
    pub fn new(
        caller: impl Into<String>,
        env: Env,
        tokens: TokenStore,
        limits: Arc<RateLimits>,
        venue_account: impl Into<String>,
        account: impl Into<String>,
    ) -> Self {
        Self {
            client: TsClient::with_http_and_env(
                caller,
                env,
                crate::http::shared_http(),
                tokens,
                limits,
            ),
            venue_account: venue_account.into(),
            account: account.into(),
            options_level: None,
            shorting_enabled: None,
        }
    }

    /// The account's flags off its `GET /v3/brokerage/accounts` row: its
    /// lowercased `AccountType` and `AccountDetail.OptionApprovalLevel`. A
    /// `cash` account cannot sell short; the listing says nothing more of it.
    #[must_use]
    pub fn with_account(mut self, kind: &str, options_level: Option<String>) -> Self {
        self.shorting_enabled = (kind == "cash").then_some(false);
        self.options_level = options_level;
        self
    }

    fn scoped(&self, account: &str) -> Result<(), BrokerageError> {
        if account != self.account {
            return Err(BrokerageError::Provider(format!(
                "TsVenueReads is scoped to account {:?} at construction; refusing a call for \
                 {account:?} rather than silently reading a different account's money",
                self.account
            )));
        }
        Ok(())
    }

    /// The host this adapter's requests are pinned to.
    #[must_use]
    pub fn env(&self) -> Env {
        self.client.env()
    }

    /// [`TsClient::warm`] on this adapter's client.
    pub async fn warm(&self) {
        self.client.warm().await;
    }
}

impl VenueReads for TsVenueReads {
    fn money(
        &self,
        account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Money, BrokerageError>> + Send + '_>> {
        let account = account.to_string();
        Box::pin(async move {
            self.scoped(&account)?;
            let money = balances::fetch_money(&self.client, &self.venue_account)
                .await
                .map_err(map_err)?;
            Ok(Money {
                currency: None,
                cash: money.cash,
                equity: money.equity.normalize().to_string(),
                buying_power: money.buying_power,
                regt_buying_power: None,
                options_buying_power: None,
                non_marginable_buying_power: None,
                maintenance_margin: None,
                options_level: self.options_level.clone(),
                shorting_enabled: self.shorting_enabled,
                asof_utc: taji_plugin::clock::now().as_second(),
            })
        })
    }

    fn routes(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Vec<VenueRoute>>, BrokerageError>> + Send + '_>>
    {
        Box::pin(async move {
            let body = self
                .client
                .get_json(&orders::routes_url(&self.client))
                .await
                .map_err(map_err)?;
            orders::parse_routes(&body).map(Some).map_err(map_err)
        })
    }

    /// `PriceFormat.PointValue` off the contract's symbol details, the vendor's
    /// text parsed as a decimal; `None` for a contract the venue does not list.
    fn multiplier(
        &self,
        contract: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Decimal>, BrokerageError>> + Send + '_>> {
        let url = self
            .client
            .v3_url(&format!("marketdata/symbols/{contract}"));
        Box::pin(async move {
            let body = self.client.get_json(&url).await.map_err(map_err)?;
            let batch = symbols::decode_symbols_response(&body).map_err(map_err)?;
            Ok(batch.resolved.first().and_then(|detail| {
                detail.raw["PriceFormat"]["PointValue"]
                    .as_str()?
                    .parse()
                    .ok()
            }))
        })
    }

    /// The account's custom position groups: `Some`, because the venue holds them.
    fn groups(
        &self,
        account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Vec<Membership>>, BrokerageError>> + Send + '_>>
    {
        let account = account.to_string();
        Box::pin(async move {
            self.scoped(&account)?;
            groups::read_groups(&self.client, &self.venue_account)
                .await
                .map(Some)
                .map_err(map_err)
        })
    }

    /// `Ok(None)`: the venue publishes no clock endpoint, which is a different
    /// fact from a clock this adapter could not read.
    fn clock(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<Option<VenueClock>, BrokerageError>> + Send + '_>> {
        Box::pin(async { Ok(None) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// The id the venue's sign-in returns: the only word its URLs accept.
    const VENUE_ACCOUNT: &str = "SIM1234567M";
    /// The account row's id, Taji's own name for the same account, which is
    /// what every call carries.
    const LABEL: &str = "019a1f3c-0000-7000-8000-000000000002";

    fn reads_at(server: &MockServer) -> TsVenueReads {
        let mut tokens = TokenStore::new(crate::test_login("tok"), reqwest::Client::new());
        tokens.seed_for_test(std::time::Duration::from_secs(1200));
        let mut reads = TsVenueReads::new(
            "taji-test",
            Env::Sim,
            tokens,
            Arc::new(RateLimits::new()),
            VENUE_ACCOUNT,
            LABEL,
        );
        reads.client = reads.client.with_test_base(server.uri());
        reads
    }

    /// Shaped as the OpenAPI's `routes` example, its ids made up.
    #[tokio::test]
    async fn routes_are_the_venues_list() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v3/orderexecution/routes"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"Routes": [
                {"Id": "ROUTE1", "AssetTypes": ["STOCK"], "Name": "Route 1"},
                {"Id": "ROUTE2", "AssetTypes": ["STOCK"], "Name": "Route 2"}]})),
            )
            .mount(&server)
            .await;
        let routes = reads_at(&server).routes().await.unwrap().unwrap();
        assert_eq!(
            routes[0],
            VenueRoute {
                id: "ROUTE1".into(),
                name: "Route 1".into(),
                asset_types: vec!["STOCK".into()],
            }
        );
        assert_eq!(routes.len(), 2);
    }

    #[tokio::test]
    async fn groups_are_the_custom_snapshot_of_the_venue_account() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!(
                "/v3/brokerage/stream/accounts/{VENUE_ACCOUNT}/positiongroups"
            )))
            .respond_with(ResponseTemplate::new(200).set_body_string(include_str!(
                "../tests/fixtures/positiongroups/custom_vertical.ndjson"
            )))
            .mount(&server)
            .await;
        let reads = reads_at(&server);
        let groups = reads.groups(LABEL).await.unwrap().unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].members.len(), 2);
        assert!(reads.groups("another").await.is_err());
    }
}
