//! A continuous future its provider serves none of: live, the contract the
//! provider states it trades as, keyed by the continuous; history, the next
//! ranked provider's, else `not_served` naming the refusal.
use super::*;

use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn at_nq() -> Subject {
    it("continuous:@NQ")
}

/// A hub whose TradeStation streams no continuous: its bars off `client`, its
/// ticks off a fake that refuses a continuous; its `instrument` reads off
/// `server`.
fn hub_on(server: &MockServer, client: Arc<FakeStream>) -> Arc<Hub> {
    let hub = Hub::sourced(
        vec![(taji_tradestation::provider(), client as Arc<dyn LiveStream>)],
        tradestation_on(&server.uri()),
        tokio::runtime::Handle::current(),
        Store::temp(),
    );
    *lock(&hub.wanted) = vec![taji_tradestation::provider()];
    *lock(&hub.ticks.fake) = Some(Arc::new(move |ask: &stream::TickAsk, _, tx| {
        if let Subject::Continuous { .. } = ask.asked {
            return Err(TradingError::NoContinuous(
                "the fake streams no continuous".into(),
            ));
        }
        Ok(tokio::spawn(async move {
            let _held = tx;
            std::future::pending::<()>().await;
        })
        .abort_handle())
    }));
    hub
}

/// No contract stated (`@NQ` unknown, its root listing none), the minutes are
/// refused for good, `not_served` naming the provider's words, never re-opened.
#[tokio::test(flavor = "multi_thread")]
async fn a_continuous_with_no_stated_contract_is_refused_for_good() {
    let server = MockServer::start().await;
    let unknown = json!({"Symbols": [], "Errors": [{"Symbol": "@NQ", "Error": "NotFound", "Message": "INVALID SYMBOL"}]});
    Mock::given(method("GET"))
        .and(path_regex("^/v3/marketdata/symbols/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(unknown))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex("^/v2/data/symbols/search/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    let client = FakeStream::without_continuous();
    let hub = hub_on(&server, client.clone());
    let session = EquitySession::default_for(InstrumentClass::Future, Timeframe::OneMinute);
    let mut feed = hub
        .stream(&minutes(&at_nq(), session), &Policy::default())
        .expect("held");
    let mut events = feed.events();
    let first = tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .expect("an event");
    let Ok(FeedEvent::Refused(ReadError::NotServed { skipped, .. })) = first else {
        panic!("{first:?}");
    };
    assert!(skipped[0].provider == taji_tradestation::provider() && skipped[0].continuous);
    assert!(
        skipped[0]
            .reason
            .starts_with("the fake streams no continuous"),
        "{skipped:?}"
    );
    assert_eq!(client.asked().len(), 1, "no contract subscribed");
}

/// A statement whose read fails for now (a 429) lapses the minutes, for the
/// series to re-open them: never refused for good, never the contract.
#[tokio::test(flavor = "multi_thread")]
async fn a_continuous_whose_statement_fails_for_now_lapses() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path_regex("^/v3/marketdata/symbols/"))
        .respond_with(ResponseTemplate::new(429))
        .mount(&server)
        .await;
    let client = FakeStream::without_continuous();
    let hub = hub_on(&server, client.clone());
    let session = EquitySession::default_for(InstrumentClass::Future, Timeframe::OneMinute);
    let mut feed = hub
        .stream(&minutes(&at_nq(), session), &Policy::default())
        .expect("held");
    let mut events = feed.events();
    let first = tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .expect("an event");
    assert!(matches!(first, Ok(FeedEvent::Lapsed(_))), "{first:?}");
    assert_eq!(client.asked().len(), 1, "no contract subscribed");
}

/// A bars vendor that serves no continuous future, as Massive, listing
/// contracts alone.
struct NoRoll;

impl HistoricalData for NoRoll {
    fn get_bars(
        &self,
        _item: &Subject,
        _timeframe: Timeframe,
        _start: i64,
        _end: i64,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>,
    > {
        Box::pin(async {
            Err(BrokerageError::NoContinuous(
                "the fake serves no continuous".into(),
            ))
        })
    }

    fn get_bars_adjusted(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        _adjustment: Adjustment,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>,
    > {
        self.get_bars(item, timeframe, start, end)
    }
}

/// Unpinned, a continuous the first ranked provider serves no history of is
/// the next one's; pinned, the answer is `not_served` naming the refusal.
#[test]
fn a_continuous_its_first_provider_serves_no_history_of_falls_to_the_next() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let next = Arc::new(FakeHistory::new());
    hub.seat(taji_massive::provider(), Arc::new(NoRoll));
    hub.seat(taji_tradestation::provider(), next.clone());
    *lock(&hub.wanted) = vec![taji_massive::provider(), taji_tradestation::provider()];
    // 2018-03-01 00:00 UTC, an hour of a closed month.
    let from = 1_519_862_400;
    let ask = HistoryAsk {
        item: at_nq(),
        timeframe: Timeframe::OneMinute,
        from,
        to: from + 3_600,
        adjustment: Adjustment::SplitSpinoff,
        session: EquitySession::Regular,
        limit: None,
    };
    let unpinned = Policy {
        prefer: Some(taji_massive::provider()),
        ..Policy::default()
    };
    let part = sole_part(
        hub.fetch_cut(&bars_get(std::slice::from_ref(&ask)), &unpinned)
            .block(),
    )
    .expect("the next provider serves");
    assert_eq!(
        part.provider,
        Some(taji_tradestation::provider()),
        "{part:?}"
    );
    assert_eq!(
        next.asked(),
        [("continuous:@NQ".to_string(), Timeframe::OneMinute)]
    );
    let refused = read_one(&hub, &ask, Some(taji_massive::provider())).expect_err("pinned");
    assert!(
        matches!(&refused, ReadError::NotServed { skipped, .. }
            if skipped.iter().any(|s| s.provider == taji_massive::provider()
                && s.continuous && s.reason == "the fake serves no continuous")),
        "{refused:?}"
    );
}
