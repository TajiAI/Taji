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
fn a_budget_answers_its_scope_by_the_keys_label() {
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

#[test]
fn clients_on_one_key_share_its_budget() {
    let egress = Egress::new();
    let a = Client::new(admitted(&egress, KEY), BASE_URL);
    let b = Client::new(admitted(&egress, KEY), BASE_URL);
    let other = Client::new(admitted(&egress, "another-key"), BASE_URL);
    assert!(Arc::ptr_eq(&a.budget, &b.budget));
    assert!(!Arc::ptr_eq(&a.budget, &other.budget));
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

#[tokio::test]
async fn a_401_is_refused_in_fmps_words_and_the_key_never_shows() {
    let echo = json!({"Error Message": format!("Invalid API KEY. {KEY} is not known")});
    let (server, c) = answering(ResponseTemplate::new(401).set_body_json(echo)).await;
    let e = c.check().await.unwrap_err();
    assert_eq!(
        e,
        FmpError::Refused("Invalid API KEY. <key> is not known".into())
    );
    assert!(!format!("{e} {e:?} {c:?} {}", BrokerageError::from(e.clone())).contains(KEY));
    assert_eq!(sent(&server).await, 1);
}

/// Cut short before the scrub, the key's first characters would stay.
#[tokio::test]
async fn a_key_across_the_cut_never_shows() {
    let body = format!("{}{KEY}", "- ".repeat(90));
    let (_server, c) = answering(text(403, &body)).await;
    let e = c.check().await.unwrap_err().to_string();
    assert!(!e.contains(&KEY[..8]), "{e}");
}

#[tokio::test]
async fn a_route_off_the_plan_is_plan_refused_and_not_asked_twice() {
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
}

#[tokio::test]
async fn a_symbol_or_limit_off_the_plan_is_no_source_and_the_route_stays_on() {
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
async fn a_limit_is_learned_once_and_the_next_ask_goes_out_at_it() {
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
}

#[tokio::test]
async fn a_limit_refused_again_is_not_resent_again() {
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
async fn a_429_holds_a_minute_and_is_never_resent() {
    let (server, c) = answering(text(429, "")).await;
    let limited = Err(FmpError::RateLimited { retry_after_s: 60 });
    assert_eq!(c.check().await, limited);
    let held = c.check().await;
    assert!(
        matches!(held, Err(FmpError::RateLimited { .. })),
        "{held:?}"
    );
    assert_eq!(sent(&server).await, 1, "the second is unsent");
}

#[tokio::test]
async fn a_429_naming_retry_after_holds_for_it_a_day_at_most() {
    for (named, held) in [("7", 7), ("18446744073709551615", HOLD_MAX_S)] {
        let (_server, c) = answering(text(429, "").insert_header("retry-after", named)).await;
        assert_eq!(
            c.check().await,
            Err(FmpError::RateLimited {
                retry_after_s: held
            })
        );
    }
}

#[tokio::test]
async fn a_5xx_is_resent_until_answered() {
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

#[tokio::test]
async fn a_5xx_is_resent_five_times_then_unreachable() {
    let (server, c) = answering(text(502, "")).await;
    assert!(matches!(c.check().await, Err(FmpError::Unreachable(_))));
    assert_eq!(sent(&server).await, 6);
}

#[tokio::test]
async fn a_failed_connect_is_unreachable_and_carries_no_key() {
    let c = Client {
        budget: Budget::unlimited(ID),
        retry_wait: Duration::ZERO,
        ..Client::new(admitted(&Egress::new(), KEY), "http://127.0.0.1:1")
    };
    let e = c.check().await.unwrap_err();
    assert!(matches!(&e, FmpError::Unreachable(_)), "{e}");
    assert!(!e.to_string().contains(KEY));
    assert_eq!(c.budget.spend().used, 6);
}

#[tokio::test]
async fn a_200_that_is_no_array_is_unreadable() {
    let (_server, c) = answering(text(200, r#"{"Error Message":"try later"}"#)).await;
    assert_eq!(
        c.check().await,
        Err(FmpError::Decode("/stable/quote: try later".into()))
    );
}

#[test]
fn scrub_hides_runs_of_32_alone() {
    assert_eq!(scrub(&format!("a {KEY}, b")), "a <key>, b");
    let (short, long) = (&KEY[1..], format!("{KEY}0"));
    assert_eq!(scrub(short), short);
    assert_eq!(scrub(&long), long);
}

#[test]
fn each_class_is_spelled_as_fmp_lists_it() {
    for (item, fmp) in [
        ("equity:AAPL", "AAPL"),
        ("equity:BRK.B", "BRK-B"),
        ("index:$SPX", "^GSPC"),
        ("index:$MID", "^SP400"),
        ("index:$VIX1D", "^VIX1D"),
        ("index:$VIX9D", "^VIX9D"),
        ("index:$VIX6M", "^VIX6M"),
        ("index:$DXY", "DX-Y.NYB"),
        ("crypto:BTC/USD", "BTCUSD"),
        ("crypto:DOGE/USD", "DOGEUSD"),
        ("forex:EUR/USD", "EURUSD"),
        ("forex:USD/JPY", "USDJPY"),
    ] {
        let item = it(item);
        assert_eq!(spell(&item).as_deref(), Some(fmp), "{item}");
    }
}

#[test]
fn what_has_no_spelling_is_none() {
    for other in ["index:$PUT", "option:SPY261218C00100000", "future:ESZ26"] {
        assert_eq!(spell(&it(other)), None, "{other}");
    }
}
