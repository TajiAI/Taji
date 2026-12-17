//! Agentic's [`ChainCalls`]: its tools, each frame kept, for the chain read
//! `taji_robinhood_reads::chain` composes.

use crate::mcp::market;
use serde_json::Value;
use taji_plugin::vendor::brokerage::traits::Raw;
use taji_robinhood_reads::chain::ChainCalls;
use taji_robinhood_reads::market::ChainFrames;

use taji_plugin::vendor::{VendorError, vendor_error};

/// A tool's refusal: the throttle and the session's spent budget stay rate
/// limits with their own wait, so the gate learns the hold.
fn refused(e: crate::mcp::McpError) -> VendorError {
    e.rate_limited()
        .map_or_else(|| VendorError::Vendor(e.to_string()), vendor_error)
}

/// Agentic's chain calls: its tools, each frame kept.
pub(super) struct AgenticChain<'a>(pub &'a crate::mcp::McpSession);

impl ChainCalls for AgenticChain<'_> {
    async fn spot(&self, underlying: &str, index: bool) -> Result<Option<Raw>, VendorError> {
        Ok(market::chain_spot_raw(self.0, underlying, index).await.ok())
    }

    async fn listing(&self, underlying: &str) -> Result<(Vec<Value>, Raw), VendorError> {
        market::option_chain_raw(self.0, underlying)
            .await
            .map_err(refused)
    }

    async fn instruments(
        &self,
        _underlying: &str,
        listed: &[Value],
        expiry: &str,
    ) -> Result<(Vec<Value>, Raw), VendorError> {
        let chains = market::chains_on(listed, expiry);
        market::option_instruments_raw(self.0, &chains, expiry)
            .await
            .map_err(refused)
    }

    async fn quotes(&self, contracts: &[Value]) -> Result<Raw, VendorError> {
        market::option_quotes_raw(self.0, contracts)
            .await
            .map_err(refused)
    }

    fn held(frames: &[Value], underlying: &str, _answered: i64) -> Result<ChainFrames, String> {
        market::decode_chain_frames(frames, underlying).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use std::time::Duration;

    use serde_json::json;
    use taji_plugin::Cx;
    use taji_plugin::vendor::brokerage::data_request::Access;
    use taji_plugin::vendor::brokerage::egress::Login;
    use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass, Subject};
    use taji_plugin::vendor::{Env, Gate, Host, Plan, Span, Unit, Warm};
    use wiremock::matchers::{body_partial_json, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::mcp::session::tests::session_primed;

    struct OneGate(Arc<Gate>);

    impl Host for OneGate {
        fn gate(&self, _: &str) -> Result<Arc<Gate>, VendorError> {
            Ok(self.0.clone())
        }
        fn access(&self, _: &str, _: InstrumentClass, _: Option<DataProduct>) -> Option<Access> {
            None
        }
        fn seat_grants(&self, _: &str, _: Plan) {}
        fn forget_grants(&self, _: &str) {}
        fn why_not(&self, _: &str, _: InstrumentClass, _: DataProduct, _: Span) -> Option<String> {
            None
        }
        fn lapse(&self, _: &str, _: &str) {}
        fn keep_warm(&self, _: &str, _: Duration, _: Warm) {}
        fn login(&self, _: &str, _: Option<Env>) -> Option<Login> {
            None
        }
    }

    fn rpc(data: Value) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": {"structuredContent": {"data": data}},
        }))
    }

    fn day(days_ahead: i64) -> String {
        let now = taji_plugin::clock::now()
            .in_tz("America/New_York")
            .expect("ET")
            .date();
        now.checked_add(jiff::Span::new().days(days_ahead))
            .expect("date")
            .to_string()
    }

    async fn mount_tool(server: &MockServer, name: &str, data: Value) {
        Mock::given(method("POST"))
            .and(path("/mcp/trading"))
            .and(body_partial_json(
                json!({"method": "tools/call", "params": {"name": name}}),
            ))
            .respond_with(rpc(data))
            .mount(server)
            .await;
    }

    /// One `chains_raw` walk reads `get_option_chains` once even across multiple
    /// expiries, multiple index chains (`NDX` + `NDXP`) and adjusted chains.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_chain_read_calls_get_option_chains_once_and_walks_every_chain() {
        let near = day(7);
        let far = day(14);
        let server = MockServer::start().await;

        mount_tool(
            &server,
            "get_indexes",
            json!({"results": [{"id": "idx-ndx", "symbol": "$NDX"}]}),
        )
        .await;
        mount_tool(
            &server,
            "get_index_quotes",
            json!({"quotes": [{"instrument_id": "idx-ndx", "value": "20000"}]}),
        )
        .await;
        mount_tool(
            &server,
            "get_option_chains",
            json!({"chains": [
                {"id": "c1", "symbol": "NDX", "trade_value_multiplier": "100", "expiration_dates": [&near]},
                {"id": "c2", "symbol": "NDXP", "trade_value_multiplier": "100", "expiration_dates": [&near, &far]},
                {"id": "c3", "symbol": "NDX1", "trade_value_multiplier": "100", "expiration_dates": [&near]},
            ]}),
        )
        .await;
        for (chain_sym, date) in [
            ("NDX", &near),
            ("NDXP", &near),
            ("NDX1", &near),
            ("NDXP", &far),
        ] {
            for kind in ["call", "put"] {
                let id = format!("{chain_sym}-{date}-{kind}");
                Mock::given(method("POST"))
                    .and(path("/mcp/trading"))
                    .and(body_partial_json(json!({
                        "method": "tools/call",
                        "params": {
                            "name": "get_option_instruments",
                            "arguments": {"chain_symbol": chain_sym, "expiration_dates": date, "type": kind},
                        }
                    })))
                    .respond_with(rpc(json!({"instruments": [{
                        "id": id,
                        "chain_id": "c1",
                        "chain_symbol": chain_sym,
                        "expiration_date": date,
                        "strike_price": "20000.0000",
                        "type": kind,
                        "state": "active",
                        "tradability": "tradable",
                        "trade_value_multiplier": "100.0000",
                    }]})))
                    .mount(&server)
                    .await;
            }
        }
        mount_tool(&server, "get_option_quotes", json!({"results": []})).await;

        let host: Arc<dyn Host> = Arc::new(OneGate(Arc::new(Gate::new(8))));
        let cx = Cx::hub(
            Arc::downgrade(&host),
            tokio::runtime::Handle::current(),
            crate::ID,
        );
        let asked = Subject::of_row(InstrumentClass::Index, "$NDX").expect("index");
        let ask = Unit {
            product: DataProduct::Chains,
            class: InstrumentClass::Index,
            asked: Some(asked),
            from: None,
            to: None,
            limit: None,
            words: BTreeMap::new(),
            refresh: false,
        };

        let session = session_primed(server.uri(), Duration::from_secs(5));
        let calls = AgenticChain(&session);
        let _raw = taji_robinhood_reads::chain::chains_raw(&cx, &ask, &calls)
            .await
            .expect("chain read succeeds");

        let received = server.received_requests().await.expect("requests");
        let tool_calls: Vec<(String, Value)> = received
            .iter()
            .filter_map(|r| serde_json::from_slice::<Value>(&r.body).ok())
            .filter(|b| b["method"] == "tools/call")
            .map(|b| {
                (
                    b["params"]["name"].as_str().unwrap_or_default().to_string(),
                    b["params"]["arguments"].clone(),
                )
            })
            .collect();

        let chain_calls = tool_calls
            .iter()
            .filter(|(name, _)| name == "get_option_chains")
            .count();
        assert_eq!(
            chain_calls, 1,
            "expected 1 get_option_chains call, saw {tool_calls:?}"
        );

        let inst_chains: Vec<(&str, &str)> = tool_calls
            .iter()
            .filter(|(name, _)| name == "get_option_instruments")
            .map(|(_, args)| {
                (
                    args["chain_symbol"].as_str().unwrap(),
                    args["expiration_dates"].as_str().unwrap(),
                )
            })
            .collect();
        for expected in [
            ("NDX", near.as_str()),
            ("NDXP", near.as_str()),
            ("NDX1", near.as_str()),
            ("NDXP", far.as_str()),
        ] {
            assert!(
                inst_chains.contains(&expected),
                "missing {expected:?} in {inst_chains:?}"
            );
        }
    }
}
