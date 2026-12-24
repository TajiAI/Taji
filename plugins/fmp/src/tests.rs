use serde_json::json;
use taji_plugin::vendor::brokerage::egress::{Egress, Grant};
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};
use zeroize::Zeroizing;

use super::*;

/// A made-up key of an FMP key's form.
const KEY: &str = "FMPTESTKEY0123456789ABCDEFGHIJKL";

pub(crate) const RESTRICTED_BODY: &str = "Restricted Endpoint: This endpoint is not available under your current subscription please visit our subscription page";

pub(crate) fn admitted(egress: &Egress, key: &str) -> Login {
    egress.admit(Grant {
        plugin: "fmp",
        record: "fmp",
        identity: &["key"],
        fields: vec![("key", Zeroizing::new(key.to_owned()))],
        hosts: &["127.0.0.1"],
        reveal: &[],
    })
}

/// On a budget of its own, resending at once: every test sends [`KEY`].
pub(crate) fn client(server: &MockServer) -> Client {
    Client {
        budget: Budget::unlimited(ID),
        retry_wait: Duration::ZERO,
        ..Client::new(admitted(&Egress::new(), KEY), &server.uri())
    }
}

pub(crate) async fn sent(server: &MockServer) -> usize {
    server.received_requests().await.unwrap().len()
}

pub(crate) async fn answering(template: ResponseTemplate) -> (MockServer, Client) {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(template)
        .mount(&server)
        .await;
    let c = client(&server);
    (server, c)
}

pub(crate) fn text(status: u16, body: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_string(body)
}

/// 2026-12-21 00:00Z, a Monday.
pub(crate) const MONDAY: i64 = 1_797_811_200;

pub(crate) fn it(text: &str) -> Subject {
    text.parse().expect("an item")
}

#[test]
fn clients_on_one_key_share_its_budget_which_answers_its_scope_by_the_keys_label() {
    let egress = Egress::new();
    let a = Client::new(admitted(&egress, KEY), BASE_URL);
    let b = Client::new(admitted(&egress, KEY), BASE_URL);
    let other = Client::new(admitted(&egress, "another-key"), BASE_URL);
    assert!(Arc::ptr_eq(&a.budget, &b.budget));
    assert!(!Arc::ptr_eq(&a.budget, &other.budget));

    let _held = budget(&admitted(&Egress::new(), "every-scope-key-WXYZ"));
    let all = rate_limits();
    let (_, scopes) = (all.iter().find(|(login, _)| login == "WXYZ")).expect("the key");
    assert_eq!(
        (scopes[0].name.as_str(), scopes[0].quota),
        ("requests", None)
    );
    for (_, product, _) in source::READS {
        assert!(scopes[0].draws.contains(&product.wire()), "{product:?}");
    }
}

/// Cut short before the scrub, a key across the cut would keep its first
/// characters.
#[tokio::test]
async fn the_key_rides_its_header_alone_and_an_error_in_fmps_words_never_shows_it() {
    let server = MockServer::start().await;
    Mock::given(path("/stable/quote"))
        .and(query_param("symbol", "AAPL"))
        .and(header("apikey", KEY))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    let c = client(&server);
    c.check().await.unwrap();
    let got = &server.received_requests().await.unwrap()[0];
    assert!(!got.url.as_str().contains(KEY));

    let echo = json!({"Error Message": format!("Invalid API KEY. {KEY} is not known")});
    let long = "- ".repeat(90);
    for (asks, (answer, want)) in (2..).zip([
        (
            ResponseTemplate::new(401).set_body_json(echo),
            FmpError::Refused("Invalid API KEY. <key> is not known".into()),
        ),
        (
            text(403, &format!("{long}{KEY}")),
            FmpError::Refused(format!("{long}<key>")),
        ),
        (
            text(200, r#"{"Error Message":"try later"}"#),
            FmpError::Decode("/stable/quote: try later".into()),
        ),
    ]) {
        Mock::given(method("GET"))
            .respond_with(answer)
            .up_to_n_times(1)
            .mount(&server)
            .await;
        let e = c.check().await.unwrap_err();
        let shown = format!("{e} {e:?} {c:?} {}", BrokerageError::from(e.clone()));
        assert!(!shown.contains(&KEY[..8]), "{shown}");
        assert_eq!(e, want);
        assert_eq!(sent(&server).await, asks, "asked once: {want:?}");
    }

    // A run of 32 alone is a key's form.
    assert_eq!(scrub(&format!("a {KEY}, b")), "a <key>, b");
    let (short, long) = (&KEY[1..], format!("{KEY}0"));
    assert_eq!(scrub(short), short);
    assert_eq!(scrub(&long), long);
}

#[tokio::test]
async fn a_402_is_learned_of_a_route_and_of_its_limit_and_not_of_a_symbol() {
    let server = MockServer::start().await;
    let ok = |rows: Value| ResponseTemplate::new(200).set_body_json(rows);
    let (income, dividends, balance) = (
        "/stable/income-statement",
        "/stable/dividends",
        "/stable/balance-sheet-statement",
    );
    let on = |route: &str| Mock::given(path(route));
    for mock in [
        on("/stable/batch-quote").respond_with(text(402, RESTRICTED_BODY)),
        (on("/stable/quote").and(query_param("symbol", "AAPL"))).respond_with(ok(json!([]))),
        (on(income).and(query_param("limit", "5"))).respond_with(ok(json!([{"n": 1}]))),
        on(income).respond_with(past_limit(5)),
        (on(dividends).and(query_param("limit", "5"))).respond_with(ok(json!([{"n": 1}]))),
        on(dividends).respond_with(past_limit(5)),
        (on(balance).and(query_param("limit", "30"))).respond_with(past_limit(5)),
        on(balance).respond_with(past_limit(1)),
    ] {
        mock.mount(&server).await;
    }

    let c = client(&server);
    let first = c.quotes(&["AAPL", "MSFT"]).await;
    assert_eq!(first, Err(FmpError::PlanRefused(RESTRICTED_BODY.into())));
    assert_eq!(
        c.quotes(&["KO", "PEP"]).await,
        first,
        "in FMP's words again"
    );
    assert_eq!(sent(&server).await, 1, "the second is unsent");
    c.quote("AAPL").await.expect("another route is still asked");
    assert!(client(&server).quotes(&["AAPL", "MSFT"]).await.is_err());
    assert_eq!(sent(&server).await, 3, "a new seat's client asks again");

    for body in [
        "Premium Query Parameter: 'Special Endpoint : This value set for 'symbol' is not available under your current subscription",
        "Premium Query Parameter: 'Special Parameters : The values for 'limit' must be between 0 and 5",
    ] {
        let before = sent(&server).await;
        (on("/stable/quote").and(query_param("symbol", "ZZZ")))
            .respond_with(text(402, body))
            .up_to_n_times(2)
            .mount(&server)
            .await;
        assert_eq!(c.quote("ZZZ").await, Err(FmpError::NoSource(body.into())));
        assert_eq!(c.quote("ZZZ").await, Err(FmpError::NoSource(body.into())));
        assert_eq!(sent(&server).await, before + 2, "{body}");
    }

    let before = sent(&server).await;
    let query = [("symbol", "ZZZ".to_string())];
    for want in [30, 120] {
        let rows = c.limited(income, &query, want).await;
        assert_eq!(rows, Ok(vec![json!({"n": 1})]));
    }
    // Another route's most is its own.
    let other = c.limited(dividends, &query, 30).await;
    assert_eq!(other, Ok(vec![json!({"n": 1})]));
    let under = c.limited(income, &query, 2).await;
    assert!(matches!(under, Err(FmpError::NoSource(_))), "{under:?}");
    let asked: Vec<_> = (server.received_requests().await.unwrap().iter())
        .skip(before)
        .map(|got| got.url.query().unwrap().to_string())
        .collect();
    assert_eq!(
        asked,
        [30, 5, 5, 30, 5, 2].map(|n| format!("symbol=ZZZ&limit={n}"))
    );

    let before = sent(&server).await;
    let got = c.limited(balance, &[], 30).await;
    assert!(matches!(got, Err(FmpError::NoSource(_))), "{got:?}");
    assert_eq!(
        sent(&server).await,
        before + 2,
        "refused at its most, a limit is not resent again"
    );
}

/// FMP's refusal of a `limit` past `most`.
pub(crate) fn past_limit(most: u32) -> ResponseTemplate {
    let said = "Premium Query Parameter: 'Special Parameters : The values for 'limit' must be";
    text(
        402,
        &format!("{said} between 0 and {most} on your current plan"),
    )
}

#[tokio::test]
async fn a_failed_connect_or_a_5xx_is_resent_five_times_at_most_and_a_429_never_but_held() {
    let c = Client {
        budget: Budget::unlimited(ID),
        retry_wait: Duration::ZERO,
        ..Client::new(admitted(&Egress::new(), KEY), "http://127.0.0.1:1")
    };
    let e = c.check().await.unwrap_err();
    assert!(!e.to_string().contains(KEY));
    assert!(matches!(&e, FmpError::Unreachable(_)), "{e}");
    assert_eq!(c.budget.spend().used, 6);

    // What the server answers, in turn.
    let server = MockServer::start().await;
    for (answer, times) in [
        (ResponseTemplate::new(503), 2),
        (ResponseTemplate::new(200).set_body_json(json!([])), 1),
        (text(502, ""), 6),
        (text(429, ""), 1),
    ] {
        Mock::given(method("GET"))
            .respond_with(answer)
            .up_to_n_times(times)
            .mount(&server)
            .await;
    }
    let c = client(&server);
    c.check().await.unwrap();
    assert_eq!(sent(&server).await, 3);
    assert_eq!(c.budget.spend().used, 3, "each attempt is admitted");

    assert!(matches!(c.check().await, Err(FmpError::Unreachable(_))));
    assert_eq!(sent(&server).await, 3 + 6);

    let limited = Err(FmpError::RateLimited { retry_after_s: 60 });
    assert_eq!(c.check().await, limited);
    let held = c.check().await;
    assert!(
        matches!(held, Err(FmpError::RateLimited { .. })),
        "{held:?}"
    );
    assert_eq!(sent(&server).await, 3 + 6 + 1, "the second is unsent");

    for (named, held) in [("7", 7), ("18446744073709551615", HOLD_MAX_S)] {
        Mock::given(method("GET"))
            .respond_with(text(429, "").insert_header("retry-after", named))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        // On a budget not yet held.
        assert_eq!(
            client(&server).check().await,
            Err(FmpError::RateLimited {
                retry_after_s: held
            }),
            "{named}"
        );
    }
}

#[test]
fn each_class_is_spelled_as_fmp_lists_it_and_what_it_does_not_list_is_none() {
    for (item, fmp) in [
        ("equity:AAPL", Some("AAPL")),
        ("equity:BRK.B", Some("BRK-B")),
        ("index:$SPX", Some("^GSPC")),
        ("index:$MID", Some("^SP400")),
        ("index:$VIX1D", Some("^VIX1D")),
        ("index:$VIX9D", Some("^VIX9D")),
        ("index:$VIX6M", Some("^VIX6M")),
        ("index:$DXY", Some("DX-Y.NYB")),
        ("crypto:BTC/USD", Some("BTCUSD")),
        ("crypto:DOGE/USD", Some("DOGEUSD")),
        ("forex:EUR/USD", Some("EURUSD")),
        ("forex:USD/JPY", Some("USDJPY")),
        ("index:$PUT", None),
        ("option:SPY261218C00100000", None),
        ("future:ESZ26", None),
    ] {
        assert_eq!(spell(&it(item)).as_deref(), fmp, "{item}");
    }
}
