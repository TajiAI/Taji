//! The OpenAPI document's examples: a request for each route an agent or a
//! script calls first, and a response for each core JSON route whose answer
//! the repo captures, in `tests/fixtures/wire/` (the fixture writer's) or a
//! docs example (`make docs-capture`'s), 16 KB at most, an Arrow answer's and
//! a filtered one's left out. A capture that moves stales `schema/wire.json`:
//! rerun the fixture writer.

/// A request example by its route's key (`<METHOD> <route>`): a `POST`'s JSON
/// body, a `GET`'s query string.
pub const REQUESTS: &[(&str, &str)] = &[
    (
        "POST /verb/trading/orders/<class>/place",
        r#"{"kind": {"Order": {"instrument": {"Equity": {"symbol": "SPY"}}, "side": "Buy", "qty": "1", "entry": {"Limit": "600.00"}, "tif": "Day"}}, "account": "taji_sim"}"#,
    ),
    (
        "POST /verb/trading/orders/<class>/preview",
        r#"{"kind": {"Order": {"instrument": {"Equity": {"symbol": "SPY"}}, "side": "Buy", "qty": "1", "entry": {"Limit": "600.00"}, "tif": "Day"}}, "account": "taji_sim"}"#,
    ),
    (
        "POST /verb/trading/<acct>/draft/stage",
        r#"{"symbol": "equity:SPY", "side": "buy", "qty": 10, "order_type": "limit", "price": 600, "spot": 601.25}"#,
    ),
    (
        "POST /verb/trading/<acct>/draft/edit",
        r#"{"rev": "01a241ad-34c0-7b9e-8ddf-2d0500000001", "price": 599.5}"#,
    ),
    (
        "POST /verb/trading/<acct>/draft/place",
        r#"{"rev": "01a241ad-34c0-7b9e-8ddf-2d0500000001"}"#,
    ),
    ("POST /verb/trading/<acct>/orders/<order>/cancel", "{}"),
    ("GET /get/bars", "symbols=equity:SPY&timeframe=D&limit=5"),
    ("GET /get/quotes", "symbols=equity:SPY,equity:QQQ"),
    (
        "GET /get/chains",
        "symbols=equity:SPY&expiry=2026-12-18&strikes=2&right=call",
    ),
    ("POST /verb/desks/new", r#"{"name": "Open Drive"}"#),
    (
        "POST /verb/desk/<id>/indicators/compare",
        r#"{"symbol": "equity:SPY", "timeframe": "D", "from": 1767225600, "to": 1796400000, "a": {"definition": "sma", "params": {"period": 20}, "plot": "sma"}, "b": {"values": [{"at": 1796342400, "value": "684.30"}]}}"#,
    ),
    (
        "POST /verb/desk/<id>/studies/run",
        r#"{"events": {"list": [{"symbol": "equity:SPY", "at_utc": 1796400000}], "timeframe": "D"}, "measure": "forward", "horizons": [1, 5, 20]}"#,
    ),
    (
        "POST /verb/desk/<id>/watches/add",
        r#"{"symbol": "equity:SPY", "when": "crosses_up", "price": 610, "trigger": "once", "message": "SPY is through my level"}"#,
    ),
];

macro_rules! fixture {
    ($name:literal) => {
        include_str!(concat!("../../tests/fixtures/wire/", $name, ".json"))
    };
}

macro_rules! docs {
    ($path:literal) => {
        include_str!(concat!("../../../../../docs/", $path))
    };
}

/// A response example by its route's key and status: the captured answer.
pub const RESPONSES: &[(&str, u16, &str)] = &[
    ("GET /read/data/cache", 200, fixture!("data-cache")),
    ("GET /read/data/datasets", 200, fixture!("data-datasets")),
    (
        "GET /read/data/freshness/<class>",
        200,
        fixture!("data-freshness-equity"),
    ),
    ("GET /read/desk/<id>", 200, fixture!("desk")),
    (
        "GET /read/desk/<id>/drawings/<oid>",
        200,
        fixture!("desk-drawing"),
    ),
    ("GET /read/desk/<id>/layouts", 200, fixture!("desk-layouts")),
    (
        "GET /read/desk/<id>/watchlist",
        200,
        fixture!("desk-watchlist"),
    ),
    ("GET /read/link", 200, fixture!("link-linked")),
    ("GET /read/options/finder", 200, fixture!("options-finder")),
    (
        "GET /read/options/surface",
        200,
        fixture!("options-surface"),
    ),
    (
        "GET /read/trading/<acct>/capability",
        200,
        fixture!("trading-capability"),
    ),
    ("GET /read/trading/book", 200, fixture!("trading-book")),
    (
        "GET /read/trading/book/fills",
        200,
        fixture!("trading-book-fills"),
    ),
    (
        "GET /read/trading/book/trades",
        200,
        fixture!("trading-book-trades"),
    ),
    (
        "GET /describe/plugins",
        200,
        docs!("plugins/examples/overview/plugins.json"),
    ),
    (
        "GET /read/approvals/<id>",
        200,
        docs!("cookbook/examples/agent-sim-order/approval.json"),
    ),
    (
        "GET /read/catalog/<kind>/<id>",
        200,
        docs!("api/examples/catalog/pane.json"),
    ),
    (
        "GET /read/channels",
        200,
        docs!("plugins/examples/channel/channels.json"),
    ),
    (
        "GET /read/data/coverage/<class>",
        200,
        docs!("plugins/examples/provider/coverage.json"),
    ),
    (
        "GET /read/desk/<id>/chart/<pane>/view",
        200,
        docs!("guide/examples/agent/view.json"),
    ),
    (
        "GET /read/desk/<id>/chart/indicators",
        200,
        docs!("cookbook/examples/orderflow-footprint/bound.json"),
    ),
    (
        "GET /read/desk/<id>/layout",
        200,
        docs!("plugins/examples/pane/layout.json"),
    ),
    (
        "GET /read/desk/<id>/watches",
        200,
        docs!("guide/examples/alerts/watches.json"),
    ),
    (
        "GET /read/desks",
        200,
        docs!("guide/examples/install/desks.json"),
    ),
    (
        "GET /read/link/accounts",
        200,
        docs!("guide/examples/trading/accounts.json"),
    ),
    (
        "GET /read/link/rate_limits",
        200,
        docs!("plugins/examples/provider/limits.json"),
    ),
    (
        "GET /read/plugins/<id>/health",
        200,
        docs!("plugins/examples/written-pane/health.json"),
    ),
    (
        "GET /read/plugins/<id>/versions",
        200,
        docs!("plugins/examples/written/versions.json"),
    ),
    (
        "GET /read/plugins/index",
        200,
        docs!("plugins/examples/publish/installed.json"),
    ),
    (
        "GET /read/strategies",
        200,
        docs!("plugins/examples/strategy/left.json"),
    ),
    (
        "GET /read/trading/<acct>/orders",
        200,
        docs!("cookbook/examples/agent-sim-order/order.json"),
    ),
    (
        "GET /read/trading/<acct>/ticket",
        200,
        docs!("guide/examples/trading-track/after.json"),
    ),
    (
        "GET /read/ui",
        200,
        docs!("api/examples/first-call/ui.json"),
    ),
    (
        "GET /read/voice",
        200,
        docs!("guide/examples/agent/voice.json"),
    ),
    (
        "POST /verb/desk/<id>/chart/<pane>/add_indicator",
        200,
        docs!("guide/examples/fit-your-workflow/bind.json"),
    ),
    (
        "POST /verb/desk/<id>/chart/<pane>/set_provider",
        200,
        docs!("guide/examples/fit-your-workflow/pin.json"),
    ),
    (
        "POST /verb/desk/<id>/chart/<pane>/set_symbol",
        200,
        docs!("plugins/examples/layer/symbol.json"),
    ),
    (
        "POST /verb/desk/<id>/chart/<pane>/set_timeframe",
        200,
        docs!("plugins/examples/layer/timeframe.json"),
    ),
    (
        "POST /verb/desk/<id>/chart/add_indicator",
        200,
        docs!("guide/examples/agent/indicator.json"),
    ),
    (
        "POST /verb/desk/<id>/indicators/check",
        200,
        docs!("indicators/examples/pine/bars_counted.json"),
    ),
    (
        "POST /verb/desk/<id>/indicators/write",
        200,
        docs!("guide/examples/fit-your-workflow/write.json"),
    ),
    (
        "POST /verb/desk/<id>/layout/add_pane",
        200,
        docs!("guide/examples/desks/chart.json"),
    ),
    (
        "POST /verb/desk/<id>/layout/set_sync",
        200,
        docs!("guide/examples/desks/sync.json"),
    ),
    (
        "POST /verb/desk/<id>/layouts/add",
        200,
        docs!("guide/examples/desks/layout.json"),
    ),
    (
        "POST /verb/desk/<id>/layouts/rename",
        200,
        docs!("guide/examples/fit-your-workflow/keep.json"),
    ),
    (
        "POST /verb/desk/<id>/rename",
        200,
        docs!("guide/examples/desks/rename.json"),
    ),
    (
        "POST /verb/desk/<id>/watches/add",
        200,
        docs!("guide/examples/alerts/price.json"),
    ),
    (
        "POST /verb/desk/<id>/watchlist/add",
        200,
        docs!("guide/examples/desks/listed.json"),
    ),
    (
        "POST /verb/link/accounts/<handle>/approvals",
        200,
        docs!("guide/examples/trading/approvals_on.json"),
    ),
    (
        "POST /verb/plugins/<id>/check",
        200,
        docs!("plugins/examples/written/check.json"),
    ),
    (
        "POST /verb/plugins/<id>/edit",
        200,
        docs!("plugins/examples/written/edit.json"),
    ),
    (
        "POST /verb/plugins/<id>/write",
        200,
        docs!("plugins/examples/written-pane/write.json"),
    ),
    (
        "POST /verb/strategies/<desk>/<id>/<name>/disarm",
        200,
        docs!("plugins/examples/strategy/disarmed.json"),
    ),
    (
        "POST /verb/strategies/<desk>/<id>/<name>/halt",
        200,
        docs!("plugins/examples/strategy/halted.json"),
    ),
    (
        "POST /verb/strategies/<desk>/<id>/<name>/resume",
        200,
        docs!("plugins/examples/strategy/resumed.json"),
    ),
    (
        "POST /verb/trading/<acct>/draft/edit",
        200,
        docs!("guide/examples/trading-track/typed.json"),
    ),
    (
        "POST /verb/trading/<acct>/draft/place",
        202,
        docs!("guide/examples/first-session/place.json"),
    ),
    (
        "POST /verb/trading/<acct>/draft/stage",
        200,
        docs!("guide/examples/agent/stage.json"),
    ),
    (
        "POST /verb/trading/orders/<class>/route",
        200,
        docs!("architecture/examples/orders/route.json"),
    ),
];

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::tests::{get_as, post_as, wire_over};
    use super::{REQUESTS, RESPONSES};

    /// A path whose every binding is filled with a word the route takes.
    fn filled(route: &str) -> String {
        (route.split('/'))
            .map(|segment| match segment {
                "<class>" => "equity",
                "<acct>" => "taji_sim",
                "<order>" => "01a241ad-34c0-7b9e-8ddf-2d0500000002",
                "<id>" => "01a241ad-34c0-7b9e-8ddf-2d0500000003",
                s => s,
            })
            .collect::<Vec<_>>()
            .join("/")
    }

    #[test]
    fn every_request_example_is_no_bad_ask() {
        let addr = wire_over(Arc::default());
        for (key, example) in REQUESTS {
            let (method, route) = key.split_once(' ').expect("a key is a method and a route");
            let path = filled(route);
            let (status, body) = match method {
                "GET" => get_as(
                    addr,
                    super::super::tests::TOKEN,
                    &format!("{path}?{example}"),
                ),
                _ => post_as(addr, super::super::tests::TOKEN, &path, example),
            };
            assert!(
                !(status == 400 && body.contains("bad_ask")),
                "{key}'s example is a bad ask: {body}"
            );
        }
    }

    #[test]
    fn every_example_lands_once_in_the_document() {
        let document = super::super::answers::document(&crate::plugin::Registry::default());
        let (mut requests, mut responses) = (0, 0);
        for methods in document["paths"].as_object().expect("paths").values() {
            for op in methods.as_object().expect("operations").values() {
                let body = &op["requestBody"]["content"]["application/json"];
                let queried = (op["parameters"].as_array().into_iter().flatten())
                    .any(|p| p.get("example").is_some());
                requests += usize::from(body.get("example").is_some() || queried);
                responses += (op["responses"].as_object().into_iter().flatten())
                    .filter(|(_, r)| r["content"]["application/json"].get("example").is_some())
                    .count();
            }
        }
        assert_eq!((requests, responses), (REQUESTS.len(), RESPONSES.len()));
    }
}
