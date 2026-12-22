//! Crypto on the Agentic credential: the order, its preview and its rows, routed on
//! the account's numeric `rhs_account_number`.
//!
//! Every answer here but the preview's has its keys measured (2026-09-25); the
//! preview is decoded off the tool's own `outputSchema`.

use serde_json::Value;
use taji_plugin::vendor::brokerage::intent::Instrument;
use taji_plugin::vendor::brokerage::{
    Asked, BrokerageError, Exec, InstrumentPosition, LegState, OrderIntent, OrderKind,
    OrderPreview, OrderSnapshot, Tif,
};

use super::{
    BROKER_ID, WORKING_STATES, book_word, cumulative, decimal, equity_side, field, order_failure,
    read_failure, side_of, stated, terminal_word,
};
use crate::mcp::calls::crypto::{CryptoKind, CryptoOrder, CryptoSize, RhsAccount};
use crate::mcp::calls::{data_of, maybe_text, next_of, rows_of, tool_payload};

/// The venue's pair word: `BTC/USD` and `BTC` both read as `BTC-USD`.
fn pair_word(pair: &str) -> String {
    let pair = pair.trim().to_uppercase().replace('/', "-");
    if pair.contains('-') {
        pair
    } else {
        format!("{pair}-USD")
    }
}

/// A crypto intent -> the venue's order and the snapshot of what it asks,
/// refusing a non-market order on a `market_orders_only` pair before
/// `preview_crypto_order` or `place_crypto_order`.
pub(super) async fn order(
    broker: &super::RhAgenticBroker,
    intent: &OrderIntent,
) -> Result<(CryptoOrder, OrderSnapshot), BrokerageError> {
    let (built, snapshot) = build_order(broker.crypto_account()?, intent)?;
    if built.kind() != CryptoKind::Market {
        let pair = built.symbol();
        if crate::mcp::market::currency_pair(&broker.session, pair)
            .await
            .map_err(read_failure)?
            .is_some_and(|row| {
                row.pointer("/raw/market_orders_only")
                    .and_then(Value::as_bool)
                    == Some(true)
            })
        {
            return Err(BrokerageError::Unsupported(format!(
                "{BROKER_ID}: {pair} is market_orders_only; {} orders are refused",
                built.kind().wire()
            )));
        }
    }
    Ok((built, snapshot))
}

/// A crypto intent -> the venue's order and the snapshot of what it asks.
///
/// `time_in_force` is the tool's per-type rule: a market or limit order is `gtc`
/// alone, a stop takes `gtc`, `gfd`, `gfw` or `gfm`; `ioc` is never a crypto
/// word. Taji maps `gtc` and `gfd` only, and `gtc` on a crypto limit or stop
/// lasts 90 days.
fn build_order(
    account: &RhsAccount,
    intent: &OrderIntent,
) -> Result<(CryptoOrder, OrderSnapshot), BrokerageError> {
    let OrderKind::Order {
        instrument: Instrument::Crypto { pair },
        side,
        qty,
        entry: Some(exec),
        tif,
        notional,
        ..
    } = &intent.kind
    else {
        return Err(BrokerageError::Unsupported(format!(
            "robinhood-agentic: {:?} is not a crypto order",
            intent.kind
        )));
    };
    let kind = match exec {
        Exec::Market => CryptoKind::Market,
        Exec::Limit(px) => CryptoKind::Limit(*px),
        Exec::Stop(px) => CryptoKind::Stop(*px),
        Exec::StopLimit { stop, limit } => CryptoKind::StopLimit {
            stop: *stop,
            limit: *limit,
        },
        Exec::TrailingStop(_) => {
            return Err(BrokerageError::unsent(BROKER_ID, "trailing stop"));
        }
        Exec::Moc
        | Exec::Moo
        | Exec::Loo(_)
        | Exec::Loc(_)
        | Exec::TrailingStopLimit { .. }
        | Exec::Mit(_)
        | Exec::Lit { .. }
        | Exec::Mtl
        | Exec::Auction(_)
        | Exec::Vol { .. } => {
            return Err(BrokerageError::unsent(BROKER_ID, exec.order_word().wire()));
        }
    };
    let stop = matches!(kind, CryptoKind::Stop(_) | CryptoKind::StopLimit { .. });
    let tif_word = match (tif, stop) {
        (Tif::Gtc, _) => "gtc",
        (Tif::Day, true) => "gfd",
        (other, _) => {
            return Err(BrokerageError::unsent(
                BROKER_ID,
                &format!("tif {} on a crypto {}", other.word(), kind.wire()),
            ));
        }
    };
    let size = match notional {
        Some(usd) => CryptoSize::DollarAmount(*usd),
        None => CryptoSize::Quantity(*qty),
    };
    let symbol = pair_word(pair);
    let mut order = CryptoOrder::new(
        account.clone(),
        intent.intent_id,
        &symbol,
        equity_side(*side),
        kind,
        size,
    )
    .map_err(BrokerageError::Unsupported)?;
    order.time_in_force = Some(tif_word.to_string());
    let snapshot = OrderSnapshot {
        order_id: String::new(),
        native_id: None,
        ref_id: None,
        state: String::new(),
        cancelable: false,
        // A dollar order states no coin count to ask.
        asked: notional.is_none().then(|| Asked {
            symbol: symbol.clone(),
            side: *side,
            qty: *qty,
            limit: match kind {
                CryptoKind::Limit(px) | CryptoKind::StopLimit { limit: px, .. } => Some(px),
                _ => None,
            },
            stop: match kind {
                CryptoKind::Stop(px) | CryptoKind::StopLimit { stop: px, .. } => Some(px),
                _ => None,
            },
            tif: Some(*tif),
            group: Vec::new(),
            algo: None,
            volatility: None,
            effect: None,
            legs: Vec::new(),
            net: None,
            fixed: None,
        }),
        legs: vec![LegState {
            instrument_id: symbol,
            side: *side,
            executions: Vec::new(),
            role: None,
            order_id: None,
            state: None,
            tranche: None,
            price: None,
            filled: None,
            limit: None,
        }],
        why: None,
    };
    Ok((order, snapshot))
}

/// One `get_crypto_orders` page -> its rows and the cursor after it.
pub(super) fn snapshots(
    value: &Value,
) -> Result<(Vec<OrderSnapshot>, Option<String>), BrokerageError> {
    const TOOL: &str = "get_crypto_orders";
    let data = data_of(TOOL, value).map_err(read_failure)?;
    let rows = rows_of(TOOL, &data, "results")
        .map_err(read_failure)?
        .iter()
        .map(snapshot)
        .collect::<Result<Vec<_>, _>>()?;
    Ok((rows, next_of(&data)))
}

/// One crypto order row -> the neutral snapshot. The row names no pair symbol, so
/// the leg is `<currency_code>-USD`, else the pair's UUID; the fill is the row's
/// `cumulative_quantity` at `average_price`, as on the equity book.
fn snapshot(row: &Value) -> Result<OrderSnapshot, BrokerageError> {
    const TOOL: &str = "get_crypto_orders";
    let order_id = field(TOOL, row, "id")?;
    let state = field(TOOL, row, "state")?;
    let side = side_of(&order_id, &field(TOOL, row, "side")?)?;
    let instrument_id = match maybe_text(row, "currency_code") {
        Some(code) => pair_word(&code),
        None => field(TOOL, row, "currency_pair_id")?,
    };
    let filled = decimal(
        &field(TOOL, row, "cumulative_quantity")?,
        "cumulative_quantity",
    )?;
    let executions = cumulative(
        &order_id,
        filled,
        maybe_text(row, "average_price").as_deref(),
        &[],
        maybe_text(row, "updated_at").as_deref(),
    )?;
    // Measured 2026-09-25 (a canceled BTC limit buy via `get_crypto_orders`):
    // the row carries the limit under `price`, never `limit_price` -- which a
    // market row also states (its estimate, not a limit), so this reads it
    // only where `type` says the order names one.
    let limit = match maybe_text(row, "type").as_deref() {
        Some("limit" | "stop_limit") => stated(row, "price")?,
        _ => None,
    };
    let asked = match stated(row, "quantity")? {
        Some(qty) => Some(Asked {
            symbol: instrument_id.clone(),
            side,
            qty,
            limit,
            stop: stated(row, "stop_price")?,
            tif: None,
            group: Vec::new(),
            algo: None,
            volatility: None,
            effect: None,
            legs: Vec::new(),
            net: None,
            fixed: None,
        }),
        None => None,
    };
    let word = terminal_word(
        &order_id,
        book_word(&state, !filled.is_zero()),
        filled,
        stated(row, "quantity")?,
        !executions.is_empty(),
    )?;
    Ok(OrderSnapshot {
        cancelable: WORKING_STATES.contains(&state.as_str()),
        native_id: Some(order_id.clone()),
        order_id,
        ref_id: None,
        state: word,
        legs: vec![LegState {
            instrument_id,
            side,
            executions,
            role: None,
            order_id: None,
            state: None,
            tranche: None,
            price: None,
            filled: Some(filled),
            limit: None,
        }],
        asked,
        why: None,
    })
}

/// One `get_crypto_positions` page -> its held coins and the cursor after it,
/// each keyed `<currency.code>-USD` as its fill is; a zero row holds nothing.
/// `side_quantity` is the held `quantity`, not `quantity_transferable` (what the
/// tool says the user "can sell"): a position is what is owned, and the sellable
/// part is a different number the position type has no slot for.
pub(super) fn positions(
    value: &Value,
) -> Result<(Vec<InstrumentPosition>, Option<String>), BrokerageError> {
    const TOOL: &str = "get_crypto_positions";
    let data = data_of(TOOL, value).map_err(read_failure)?;
    let mut out = Vec::new();
    for row in rows_of(TOOL, &data, "results").map_err(read_failure)? {
        let quantity = decimal(&field(TOOL, &row, "quantity")?, "quantity")?;
        if quantity == rust_decimal::Decimal::ZERO {
            continue;
        }
        let currency = row.get("currency").unwrap_or(&Value::Null);
        out.push(InstrumentPosition {
            instrument_id: pair_word(&field(TOOL, currency, "code")?),
            side_quantity: quantity,
            avg_entry_price: average_cost(&row)?,
            current_price: None,
        });
    }
    Ok((out, next_of(&data)))
}

/// The tool's "average buy price per entry is direct_cost_basis / direct_quantity",
/// over a row's `cost_bases` entries together. No average, never `0`, when the
/// entries are absent, hold no direct quantity, or a zero cost over a positive
/// quantity in any one entry ("the basis is unknown or pending": its units would
/// pull the average down). When the entries cover fewer units than `quantity`, it is the average of that subset, as the tool says.
fn average_cost(row: &Value) -> Result<Option<rust_decimal::Decimal>, BrokerageError> {
    let Some(entries) = row.get("cost_bases").and_then(Value::as_array) else {
        return Ok(None);
    };
    let zero = rust_decimal::Decimal::ZERO;
    let (mut cost, mut held) = (zero, zero);
    for entry in entries {
        let units = stated(entry, "direct_quantity")?.unwrap_or_default();
        let basis = stated(entry, "direct_cost_basis")?.unwrap_or_default();
        if units > zero && basis == zero {
            return Ok(None);
        }
        held += units;
        cost += basis;
    }
    Ok((held > zero && cost > zero).then(|| cost / held))
}

/// `preview_crypto_order` -> the preview: the transient order's `price`, its
/// `net_rounded_estimated_notional` (the tool's own "present this as the
/// estimated total") and `data.estimated_fee`. A `data.requested_quantity`
/// means the venue rounded an off-increment quantity down for the preview,
/// which `place_crypto_order` refuses instead, so it is a warning.
pub(super) fn preview(value: &Value) -> Result<OrderPreview, BrokerageError> {
    const TOOL: &str = "preview_crypto_order";
    let data = data_of(TOOL, value).map_err(order_failure)?;
    let (estimated_price, estimated_cost) = match data.get("order").filter(|o| !o.is_null()) {
        Some(order) => (
            stated(order, "price")?,
            stated(order, "net_rounded_estimated_notional")?,
        ),
        None => (None, None),
    };
    Ok(OrderPreview {
        estimated_price,
        estimated_cost,
        commission: stated(&data, "estimated_fee")?,
        warnings: data
            .get("requested_quantity")
            .and_then(Value::as_str)
            .map(|asked| {
                let previewed = data
                    .pointer("/order/quantity")
                    .and_then(Value::as_str)
                    .unwrap_or("a smaller quantity");
                format!(
                    "the venue rounded {asked} down to {previewed} for this preview; \
                     place_crypto_order refuses an off-increment quantity"
                )
            })
            .into_iter()
            .collect(),
        raw: tool_payload(value),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;
    use taji_plugin::vendor::brokerage::{EquitySession, OrderSource, Side};

    /// A crypto row's leg states its `cumulative_quantity`, at 0 too, and a `failed` row reads as finished.
    #[test]
    fn a_crypto_leg_states_its_cumulative() {
        let row = |filled: &str| {
            serde_json::json!({"id": "C", "state": "filled", "side": "buy",
                "currency_code": "BTC", "cumulative_quantity": filled,
                "average_price": "50000", "updated_at": "2026-11-19T15:00:00Z",
                "type": "market", "quantity": "0.002"})
        };
        assert_eq!(
            snapshot(&row("0")).expect("decodes").legs[0].filled,
            Some(Decimal::ZERO)
        );
        let leg = snapshot(&row("0.002")).expect("decodes").legs[0].clone();
        assert_eq!(leg.filled, Some(Decimal::new(2, 3)));
        assert_eq!(leg.executions.len(), 1);
        let failed = |filled: &str| {
            let mut row = row(filled);
            row["state"] = "failed".into();
            snapshot(&row).expect("decodes").state
        };
        assert_eq!(failed("0"), "rejected");
        assert_eq!(failed("0.001"), "cancelled");
    }

    /// A cancelled order whose part fill has no price keeps its mark, as an equity's does.
    #[test]
    fn a_cancelled_crypto_order_with_an_unpriced_part_fill_is_a_terminal_partial() {
        let row = serde_json::json!({"id": "C", "state": "cancelled", "side": "buy",
            "currency_code": "BTC", "cumulative_quantity": "0.001", "average_price": null,
            "type": "market", "quantity": "0.002"});
        assert_eq!(
            snapshot(&row).expect("decodes").state,
            crate::mcp::broker::TERMINAL_PARTIAL_STATE
        );
    }

    /// The 2026-11-19 walk: 50.123456789 DOGE previewed as 50.12 with
    /// `data.requested_quantity` beside `data.order`.
    #[test]
    fn a_rounded_preview_quantity_is_a_warning() {
        let answer = |extra: Value| {
            let mut data = serde_json::json!({
                "order": {"price": "0.02", "quantity": "50.12", "net_rounded_estimated_notional": "1"},
                "estimated_fee": "0",
            });
            data.as_object_mut()
                .expect("an object")
                .extend(extra.as_object().expect("an object").clone());
            data
        };
        let clean = preview(&answer(serde_json::json!({}))).expect("a preview");
        assert!(clean.warnings.is_empty());
        let rounded = preview(&answer(
            serde_json::json!({"requested_quantity": "50.123456789"}),
        ))
        .expect("a preview");
        assert_eq!(rounded.warnings.len(), 1);
        assert!(
            rounded.warnings[0].contains("50.123456789") && rounded.warnings[0].contains("50.12 ")
        );
    }

    /// The guide's average: `direct_cost_basis / direct_quantity` over the
    /// entries; a zero quantity, a zero basis or no `cost_bases` is no average.
    #[test]
    fn a_crypto_positions_average_is_its_direct_cost_over_direct_quantity() {
        let page = |cost_bases: Value| {
            serde_json::json!({"results": [{
                "currency": {"code": "BTC"},
                "quantity": "3",
                "quantity_transferable": "2",
                "cost_bases": cost_bases,
            }]})
        };
        let average = |cost_bases: Value| {
            let (held, _) = positions(&page(cost_bases)).expect("a page");
            assert_eq!(held[0].side_quantity, Decimal::from(3));
            held[0].avg_entry_price
        };
        assert_eq!(
            average(serde_json::json!([
                {"direct_quantity": "1", "direct_cost_basis": "100"},
                {"direct_quantity": "1", "direct_cost_basis": "300"},
            ])),
            Some(Decimal::from(200))
        );
        assert_eq!(
            average(serde_json::json!([{"direct_quantity": "0", "direct_cost_basis": "0"}])),
            None
        );
        assert_eq!(
            average(serde_json::json!([{"direct_quantity": "2", "direct_cost_basis": "0"}])),
            None
        );
        assert_eq!(
            average(serde_json::json!([
                {"direct_quantity": "1", "direct_cost_basis": "100"},
                {"direct_quantity": "1", "direct_cost_basis": "0"},
            ])),
            None
        );
        assert_eq!(average(serde_json::json!([])), None);
        assert_eq!(average(Value::Null), None);
    }

    fn intent(exec: Exec, tif: Tif, qty: Decimal, notional: Option<Decimal>) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: uuid::Uuid::nil(),
            account: "robinhood_live_999000008".to_string(),
            source: OrderSource::Agent("claude".to_string()),
            ref_price: Decimal::from(60_000),
            ref_price_asof: "2026-09-22T14:30:00Z".parse().expect("an instant"),
            kind: OrderKind::Order {
                instrument: Instrument::Crypto {
                    pair: "BTC/USD".to_string(),
                },
                side: Side::Buy,
                qty,
                entry: Some(exec),
                exits: vec![],
                tif,
                session: EquitySession::Regular,
                notional,
                effect: None,
                constraints: None,
                chase: None,
            },
        }
    }

    /// A vol order is IB's word; the crypto tool refuses it by name.
    #[test]
    fn a_vol_exec_is_unsent() {
        let account = RhsAccount::new("999000006").expect("digits");
        let vol = Exec::Vol {
            volatility: Decimal::new(25, 2),
            per: taji_plugin::vendor::brokerage::VolPer::Annual,
            continuous: false,
            reference: taji_plugin::vendor::brokerage::VolReference::NbboAverage,
            stock_range: None,
            hedge: None,
        };
        let err = build_order(&account, &intent(vol, Tif::Gtc, Decimal::ONE, None)).unwrap_err();
        assert_eq!(
            err.to_string(),
            BrokerageError::unsent(BROKER_ID, "vol").to_string()
        );
    }

    /// Dollars reach the wire as `dollar_amount`, the pair as the venue spells it,
    /// and a market or limit order takes `gtc` alone.
    #[test]
    fn a_crypto_intent_maps_to_the_tools_words() {
        let account = RhsAccount::new("999000006").expect("digits");
        let (dollars, snapshot) = build_order(
            &account,
            &intent(Exec::Market, Tif::Gtc, Decimal::ZERO, Some(Decimal::ONE)),
        )
        .expect("a dollar of it");
        let args = crate::mcp::OrderCall::PlaceCrypto(Box::new(dollars)).arguments();
        assert_eq!(args["symbol"], "BTC-USD");
        assert_eq!(args["dollar_amount"], "1");
        assert_eq!(args["time_in_force"], "gtc");
        assert!(args.get("quantity").is_none(), "{args}");
        assert!(
            snapshot.asked.is_none(),
            "a dollar order asks no coin count"
        );

        let (stop, _) = build_order(
            &account,
            &intent(
                Exec::Stop(Decimal::from(50_000)),
                Tif::Day,
                Decimal::new(1, 4),
                None,
            ),
        )
        .expect("a stop for the day");
        let args = crate::mcp::OrderCall::PlaceCrypto(Box::new(stop)).arguments();
        assert_eq!(args["type"], "stop_loss");
        assert_eq!(args["time_in_force"], "gfd");

        for (exec, tif) in [
            (Exec::Limit(Decimal::ONE), Tif::Day),
            (Exec::Market, Tif::Ioc),
        ] {
            match build_order(&account, &intent(exec, tif, Decimal::ONE, None)) {
                Err(BrokerageError::Unsupported(words)) => {
                    assert!(
                        words.starts_with("robinhood-agentic does not send tif"),
                        "{words}"
                    );
                }
                other => panic!("expected a refusal, got {other:?}"),
            }
        }
    }

    /// A `market_orders_only` pair refuses limit and stop orders before
    /// `preview_crypto_order` or `place_crypto_order`, naming the pair and the
    /// rule, while market orders on it and limit orders on other pairs pass.
    #[tokio::test]
    async fn a_market_orders_only_pair_refuses_non_market_before_preview() {
        use std::sync::Arc;
        use std::time::Duration;
        use wiremock::matchers::{body_partial_json, method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        let rpc = |data: Value| {
            ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "result": {"structuredContent": {"data": data}},
            }))
        };
        Mock::given(method("POST"))
            .and(path("/mcp/trading"))
            .and(body_partial_json(
                serde_json::json!({"method": "tools/call", "params": {"name": "get_currency_pairs"}}),
            ))
            .respond_with(rpc(serde_json::json!({
                "next": null,
                "results": [
                    {
                        "symbol": "XDC-USD",
                        "tradability": "tradable",
                        "min_order_size": "1",
                        "max_order_size": "1000000",
                        "min_order_quantity_increment": "0.1",
                        "min_order_price_increment": "0.000001",
                        "market_orders_only": true,
                    },
                    {
                        "symbol": "BTC-USD",
                        "tradability": "tradable",
                        "min_order_size": "0.00001",
                        "max_order_size": "100",
                        "min_order_quantity_increment": "0.00001",
                        "min_order_price_increment": "0.01",
                        "market_orders_only": false,
                    },
                ],
            })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/mcp/trading"))
            .and(body_partial_json(
                serde_json::json!({"method": "tools/call", "params": {"name": "get_trade_approval_setting"}}),
            ))
            .respond_with(rpc(serde_json::json!({"setting": {"human_must_approve_trades": false}})))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/mcp/trading"))
            .and(body_partial_json(
                serde_json::json!({"method": "tools/call", "params": {"name": "preview_crypto_order"}}),
            ))
            .respond_with(rpc(serde_json::json!({
                "order": {"price": "0.05", "quantity": "10", "net_rounded_estimated_notional": "0.5"},
                "estimated_fee": "0",
            })))
            .mount(&server)
            .await;

        let broker = super::super::RhAgenticBroker::new(
            Arc::new(crate::mcp::session::tests::session_primed(
                server.uri(),
                Duration::from_secs(5),
            )),
            crate::mcp::calls::AccountRef::new("RH1EXAMPLE01").expect("fake"),
            Some(RhsAccount::new("999000006").expect("digits")),
            "robinhood_live_999000008",
        );
        let now_et: jiff::ZonedDateTime =
            "2026-09-17T10:00:00[America/New_York]".parse().expect("ET");
        let pair_intent = |pair: &str, exec: Exec, tif: Tif| {
            let mut it = intent(exec, tif, Decimal::from(10), None);
            if let OrderKind::Order { instrument, .. } = &mut it.kind {
                *instrument = Instrument::Crypto {
                    pair: pair.to_string(),
                };
            }
            it
        };

        for bad in [
            pair_intent("XDC/USD", Exec::Limit(Decimal::new(5, 2)), Tif::Gtc),
            pair_intent("XDC/USD", Exec::Stop(Decimal::new(5, 2)), Tif::Day),
        ] {
            let err = broker.preview_impl(&bad, now_et.clone()).await.unwrap_err();
            assert!(
                matches!(err, BrokerageError::Unsupported(ref words)
                    if words.contains("XDC-USD") && words.contains("market_orders_only")),
                "{err:?}"
            );
        }
        let place_err = broker
            .place_impl(
                &pair_intent("XDC/USD", Exec::Limit(Decimal::new(5, 2)), Tif::Gtc),
                now_et.clone(),
            )
            .await
            .unwrap_err();
        assert!(
            matches!(place_err, BrokerageError::Unsupported(ref words)
                if words.contains("XDC-USD") && words.contains("market_orders_only")),
            "{place_err:?}"
        );

        let calls_before_allowed: Vec<String> = server
            .received_requests()
            .await
            .unwrap()
            .into_iter()
            .filter_map(|r| serde_json::from_slice::<Value>(&r.body).ok())
            .filter_map(|b| b["params"]["name"].as_str().map(str::to_string))
            .collect();
        assert!(
            !calls_before_allowed
                .iter()
                .any(|n| n == "preview_crypto_order" || n == "place_crypto_order"),
            "refused before preview/place: {calls_before_allowed:?}"
        );

        broker
            .preview_impl(
                &pair_intent("XDC/USD", Exec::Market, Tif::Gtc),
                now_et.clone(),
            )
            .await
            .expect("market order allowed on market_orders_only pair");
        broker
            .preview_impl(
                &pair_intent("BTC/USD", Exec::Limit(Decimal::from(50_000)), Tif::Gtc),
                now_et,
            )
            .await
            .expect("limit order allowed on non-restricted pair");
    }
}
