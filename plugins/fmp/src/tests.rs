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

#[tokio::test]
async fn the_key_rides_its_header_and_no_url() {
    let server = MockServer::start().await;
    Mock::given(path("/stable/quote"))
        .and(query_param("symbol", "AAPL"))
        .and(header("apikey", KEY))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .expect(1)
        .mount(&server)
        .await;
    client(&server).check().await.unwrap();
    let got = &server.received_requests().await.unwrap()[0];
    assert!(!got.url.as_str().contains(KEY));
}

/// Cut short before the scrub, a key across the cut would keep its first
/// characters.
#[tokio::test]
async fn an_answer_of_no_rows_is_an_error_in_fmps_words_and_never_shows_the_key() {
    let echo = json!({"Error Message": format!("Invalid API KEY. {KEY} is not known")});
    let long = "- ".repeat(90);
    for (answer, want) in [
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
    ] {
        let (server, c) = answering(answer).await;
        let e = c.check().await.unwrap_err();
        let shown = format!("{e} {e:?} {c:?} {}", BrokerageError::from(e.clone()));
        assert!(!shown.contains(&KEY[..8]), "{shown}");
        assert_eq!(e, want);
        assert_eq!(sent(&server).await, 1, "{want:?}");
    }
}

#[tokio::test]
async fn a_route_off_the_plan_is_not_asked_twice_and_a_symbol_or_limit_off_it_is() {
    let server = MockServer::start().await;
    Mock::given(path("/stable/batch-quote"))
        .respond_with(text(402, RESTRICTED_BODY))
        .mount(&server)
        .await;
    Mock::given(path("/stable/quote"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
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
        let (server, c) = answering(text(402, body)).await;
        assert_eq!(c.quote("ZZZ").await, Err(FmpError::NoSource(body.into())));
        assert_eq!(c.quote("ZZZ").await, Err(FmpError::NoSource(body.into())));
        assert_eq!(sent(&server).await, 2, "{body}");
    }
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
async fn a_limit_is_learned_once_for_every_later_ask_and_refused_again_is_not_resent_again() {
    let server = MockServer::start().await;
    Mock::given(query_param("limit", "5"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{"n": 1}])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(past_limit(5))
        .mount(&server)
        .await;
    let c = client(&server);
    let query = [("symbol", "ZZZ".to_string())];
    for want in [30, 120] {
        let rows = c.limited("/stable/income-statement", &query, want).await;
        assert_eq!(rows, Ok(vec![json!({"n": 1})]));
    }
    // Another route's most is its own.
    let other = c.limited("/stable/dividends", &query, 30).await;
    assert_eq!(other, Ok(vec![json!({"n": 1})]));
    let under = c.limited("/stable/income-statement", &query, 2).await;
    assert!(matches!(under, Err(FmpError::NoSource(_))), "{under:?}");
    let asked: Vec<_> = (server.received_requests().await.unwrap().iter())
        .map(|got| got.url.query().unwrap().to_string())
        .collect();
    assert_eq!(
        asked,
        [30, 5, 5, 30, 5, 2].map(|n| format!("symbol=ZZZ&limit={n}"))
    );

    let server = MockServer::start().await;
    Mock::given(query_param("limit", "30"))
        .respond_with(past_limit(5))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(past_limit(1))
        .mount(&server)
        .await;
    let c = client(&server);
    let got = c.limited("/stable/income-statement", &[], 30).await;
    assert!(matches!(got, Err(FmpError::NoSource(_))), "{got:?}");
    assert_eq!(sent(&server).await, 2);
}

#[tokio::test]
async fn a_429_holds_a_minute_or_its_retry_after_a_day_at_most_and_is_never_resent() {
    let (server, c) = answering(text(429, "")).await;
    let limited = Err(FmpError::RateLimited { retry_after_s: 60 });
    assert_eq!(c.check().await, limited);
    let held = c.check().await;
    assert!(
        matches!(held, Err(FmpError::RateLimited { .. })),
        "{held:?}"
    );
    assert_eq!(sent(&server).await, 1, "the second is unsent");

    for (named, held) in [("7", 7), ("18446744073709551615", HOLD_MAX_S)] {
        let (_server, c) = answering(text(429, "").insert_header("retry-after", named)).await;
        assert_eq!(
            c.check().await,
            Err(FmpError::RateLimited {
                retry_after_s: held
            }),
            "{named}"
        );
    }
}

#[tokio::test]
async fn a_failed_connect_or_a_5xx_is_resent_until_answered_five_times_at_most_and_shows_no_key() {
    let c = Client {
        budget: Budget::unlimited(ID),
        retry_wait: Duration::ZERO,
        ..Client::new(admitted(&Egress::new(), KEY), "http://127.0.0.1:1")
    };
    let e = c.check().await.unwrap_err();
    assert!(!e.to_string().contains(KEY));
    assert!(matches!(&e, FmpError::Unreachable(_)), "{e}");
    assert_eq!(c.budget.spend().used, 6);

    let (server, c) = answering(text(502, "")).await;
    assert!(matches!(c.check().await, Err(FmpError::Unreachable(_))));
    assert_eq!(sent(&server).await, 6);

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(2)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    let c = client(&server);
    c.check().await.unwrap();
    assert_eq!(sent(&server).await, 3);
    assert_eq!(c.budget.spend().used, 3, "each attempt is admitted");
}

#[test]
fn scrub_hides_runs_of_32_alone() {
    assert_eq!(scrub(&format!("a {KEY}, b")), "a <key>, b");
    let (short, long) = (&KEY[1..], format!("{KEY}0"));
    assert_eq!(scrub(short), short);
    assert_eq!(scrub(&long), long);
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
