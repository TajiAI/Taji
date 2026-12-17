//! Schwab's live suite (the contract: `taji-live`'s header), against the
//! user's own app and account: from the repo root, `TAJI_LIVE_SIGNIN=1 cargo
//! test -p taji-open --test schwab_live -- --ignored --test-threads=1
//! [filter]`. It sits beside the kernel because its sign-in is the kernel's
//! OAuth code, which a plugin crate may not depend on.
//!
//! Schwab has no paper: every account is live. The app's `SCHWAB_API_KEY` and
//! `SCHWAB_API_SECRET` come from the keys file or the process; under
//! `TAJI_LIVE_SIGNIN=1` the first test runs the kernel's sign-in on them, the
//! person signing in at the URL it prints, and its tokens are held in memory
//! only, never in a file. Without all three every test is a SKIP before any
//! call; an order test is a SKIP unless `SCHWAB_LIVE_ORDERS=1` too, set only
//! after the user's yes, and one that fills a SKIP unless `LIVE_FILLS=1` as
//! well. A login holding several accounts takes `SCHWAB_ACCOUNT` (the
//! number's last digits). Equity orders rest on AAPL, option orders on its
//! call nearest the money three weeks out, each guarded and cancelled in its
//! test.

use std::ops::Deref;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use rust_decimal::Decimal;
use serde_json::Value;
use taji::entitlements::oauth;
use taji_brokerage::egress::{Egress, Grant};
use taji_brokerage::intent::{
    Constraints, Exec, GoodTill, Instrument, Leg, LinkBasis, LinkUnit, NetPrice, OcaMode,
    OptionRight, OrderKind, PositionIntentEffect, PriceLink, Side, Stop, TaxLot, Tif, Trail,
    Tranche, Trigger,
};
use taji_brokerage::traits::LiveStream as _;
use taji_brokerage::{
    BarEvent, EquitySession, ExecutionOps as _, HistoricalData as _, VenueReads as _,
};
use taji_live::env::Held;
use taji_live::{Basis, Placed, Session, Venue, dec, et_minute, fills, globex, note, rth};
use taji_plugin::vendor::Auth as _;
use taji_schwab::auth::{CLIENT_ID, CLIENT_SECRET, REFRESH_TOKEN};
use taji_schwab::market::{self, Projection};
use taji_schwab::stream::{SchwabStream, Service};
use taji_schwab::{
    API_BASE, HOSTS, SchwabAccount, SchwabBars, SchwabBroker, SchwabClient, SchwabReads, TokenStore,
};
use taji_types::Timeframe;
use zeroize::Zeroizing;

const PROVIDER: &str = "schwab";

fn cell(class: &str, word: &str, outcome: &str) {
    taji_live::cell(PROVIDER, class, word, outcome);
}

/// Schwab's status in a refusal (`schwab answered 400: …`), `unsent` for the
/// adapter's own, `validate` for the intent's, else `rejected`: the venue's
/// own `statusDescription` on a rejected order.
fn code_of(why: &str) -> String {
    if why.starts_with("validate") {
        return "validate".into();
    }
    if let Some(rest) = why.split("schwab answered ").nth(1) {
        let code: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if !code.is_empty() {
            return code;
        }
    }
    if why.contains("does not send") {
        return "unsent".into();
    }
    "rejected".into()
}

/// The first body of a raw read's pages.
fn first(
    raw: Result<taji_brokerage::traits::Raw, taji_schwab::SchwabError>,
) -> Result<Value, taji_schwab::SchwabError> {
    Ok(market::documents(&raw?.pages)?.remove(0))
}

fn read_cell<T, E: std::fmt::Display>(class: &str, word: &str, read: &Result<T, E>) {
    match read {
        Ok(_) => cell(class, word, "PASS"),
        Err(e) => cell(class, word, &format!("REFUSED {}", code_of(&e.to_string()))),
    }
}

static HELD: OnceLock<Option<Arc<Held>>> = OnceLock::new();

/// The sign-in's client, `None` (a SKIP, nothing dialled) without the app's
/// key and secret, without `TAJI_LIVE_SIGNIN=1` or after a failed sign-in.
fn signed_in(class: &str, word: &str) -> Option<Signed> {
    let held = HELD.get_or_init(|| {
        let secret = |name| taji_live::env::secret(name).filter(|v| !v.trim().is_empty());
        let (key, secret_word) = (secret("SCHWAB_API_KEY")?, secret("SCHWAB_API_SECRET")?);
        taji_live::env::signed_in(|| sign_in(key, secret_word))
    });
    let Some(held) = held.clone() else {
        cell(class, word, "SKIP no_credentials");
        return None;
    };
    let login = Egress::keeping(held.clone()).admit(Grant {
        plugin: PROVIDER,
        record: PROVIDER,
        identity: &[CLIENT_ID, REFRESH_TOKEN],
        fields: held.fields(),
        hosts: HOSTS,
        reveal: &[],
    });
    Some(Signed(SchwabClient::new(
        API_BASE,
        TokenStore::new(login, API_BASE),
    )))
}

/// The kernel's `link_oauth` on the app's declared callback, its account
/// check left to the tests.
async fn sign_in(
    key: String,
    secret: String,
) -> Result<Vec<(&'static str, Zeroizing<String>)>, String> {
    let decl = taji_schwab::link::Auth::default()
        .sign_in()
        .ok_or("method")?;
    let declared =
        oauth::begin_declared(&decl, PROVIDER, key, secret).map_err(|e| e.to_string())?;
    note(&format!("sign in to Schwab: open {}", declared.url()));
    let tokens = declared.tokens().await.map_err(|e| e.to_string())?;
    Ok(vec![
        (CLIENT_ID, Zeroizing::new(tokens.client_id)),
        (CLIENT_SECRET, Zeroizing::new(tokens.client_secret)),
        (REFRESH_TOKEN, Zeroizing::new(tokens.refresh_token)),
    ])
}

/// The sign-in's client.
struct Signed(SchwabClient);

impl Deref for Signed {
    type Target = SchwabClient;

    fn deref(&self) -> &SchwabClient {
        &self.0
    }
}

/// The account this run reads and orders on: the login's only one, else
/// the one `SCHWAB_ACCOUNT`'s digits end.
async fn account(client: &SchwabClient) -> Arc<SchwabAccount> {
    let listed = taji_schwab::accounts::account_numbers(client)
        .await
        .expect("accountNumbers");
    let named = taji_live::env::secret("SCHWAB_ACCOUNT");
    let wanted = |number: &str| match &named {
        Some(tail) => number.ends_with(tail.trim()),
        None => listed.len() == 1,
    };
    let bound = SchwabAccount::bind(client.clone(), wanted)
        .await
        .expect("accountNumbers");
    Arc::new(bound.expect("one account: name it by SCHWAB_ACCOUNT's last digits"))
}

/// The go-flag is the shell's alone: never `.env`, where a stale line would place live orders.
fn orders_allowed() -> bool {
    std::env::var("SCHWAB_LIVE_ORDERS").as_deref() == Ok("1")
}

struct Sw(Arc<SchwabAccount>);

impl Venue for Sw {
    fn provider() -> &'static str {
        PROVIDER
    }

    fn code_of(why: &str) -> String {
        code_of(why)
    }

    async fn still_open(&self, key: &str) -> bool {
        match self.0.order(key).await {
            Ok(order) => taji_schwab::accounts::snapshot(&order).is_some_and(|s| s.cancelable),
            Err(e) => panic!("order {key} unread: {e}"),
        }
    }
}

/// What a test asserts of the venue's first word.
#[derive(Clone, Copy)]
enum Expect {
    Rest,
    Either,
}

/// One order test's [`Session`] on the live account.
struct Live {
    s: Session<Sw>,
    client: Signed,
}

impl Deref for Live {
    type Target = Session<Sw>;

    fn deref(&self) -> &Session<Sw> {
        &self.s
    }
}

impl Live {
    /// A SKIP without the sign-in, then without `SCHWAB_LIVE_ORDERS=1`, both
    /// before any call.
    async fn open(class: &'static str, word: &'static str) -> Option<Self> {
        let client = signed_in(class, word)?;
        if !orders_allowed() {
            cell(class, word, "SKIP SCHWAB_LIVE_ORDERS_unset");
            return None;
        }
        let account = account(&client).await;
        let broker = Arc::new(SchwabBroker::new(account.clone()));
        let label = format!("schwab_live_{}", tail(account.number()));
        let s = Session::open(Sw(account), broker, label, class, word).await;
        Some(Self { s, client })
    }

    /// As [`Live::open`], a SKIP outside regular hours or without
    /// `LIVE_FILLS=1`.
    async fn open_fills(class: &'static str, word: &'static str) -> Option<Self> {
        if !fills() {
            cell(class, word, "SKIP LIVE_FILLS_unset");
            return None;
        }
        if !rth() {
            cell(class, word, "SKIP outside_rth");
            return None;
        }
        Self::open(class, word).await
    }

    async fn close(self) {
        self.s.close().await;
        drop(self.client);
    }

    async fn last(&self, symbol: &str) -> f64 {
        let quotes = market::quotes(&self.client, &[symbol.to_string()])
            .await
            .expect("a quote");
        let quote = &quotes[symbol]["quote"];
        quote["lastPrice"]
            .as_f64()
            .filter(|p| *p > 0.0)
            .or_else(|| quote["closePrice"].as_f64())
            .expect("a last or a close")
    }

    async fn contract(&self) -> Contract {
        contract(&self.client).await
    }

    /// Place, Schwab's answer, cancel, report.
    async fn rest(&self, kind: &OrderKind, basis: Basis, expect: Expect) {
        let mut w = self.place(to_value(kind), basis).await;
        let answer = w.answer().await;
        let end = w.cancel().await;
        self.report(&answer, &end, expect);
    }

    fn report(&self, answer: &Result<String, String>, end: &str, expect: Expect) {
        match answer {
            Err(why) => {
                self.cell(&format!("REFUSED {}", code_of(why)));
                if let Expect::Rest = expect {
                    panic!("{} refused: {why}", self.word);
                }
            }
            Ok(state) => {
                note(&format!("{} answered {state}, ended {end}", self.word));
                if let Expect::Rest = expect {
                    assert_eq!(end, "canceled", "{} read {state}, ended {end}", self.word);
                }
                self.cell("PASS");
            }
        }
    }

    /// Placed at the market, filled, then sold back at the market.
    async fn round_trip(&self, buy: &OrderKind, sell: impl Fn(Decimal) -> OrderKind, basis: f64) {
        let mut w = self.place(to_value(buy), Basis::Last(basis)).await;
        let answer = w.answer().await;
        let bought = filled(&w).await;
        w.open = false;
        match (&answer, bought) {
            (Err(why), _) => self.cell(&format!("REFUSED {}", code_of(why))),
            (Ok(_), Some(qty)) => {
                let mut back = self.place(to_value(&sell(qty)), Basis::Last(basis)).await;
                back.answer().await.expect("the sell-back is taken");
                assert!(filled(&back).await.is_some(), "the sell-back fills");
                back.open = false;
                self.cell("PASS");
            }
            (Ok(state), None) => {
                w.open = true;
                let end = w.cancel().await;
                panic!("{} read {state}, ended {end} unfilled", self.word);
            }
        }
    }
}

/// The filled quantity within 30 s, `None` if it did not fill.
async fn filled(w: &Placed<'_, Sw>) -> Option<Decimal> {
    for _ in 0..60 {
        if let Ok(s) = w.s.broker.order_status("", &w.key).await
            && s.state == "filled"
        {
            return Some(
                s.legs
                    .iter()
                    .flat_map(|l| &l.executions)
                    .map(|e| e.quantity)
                    .sum(),
            );
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    None
}

fn tail(number: &str) -> &str {
    &number[number.len().saturating_sub(4)..]
}

fn to_value(kind: &OrderKind) -> Value {
    serde_json::to_value(kind).expect("a kind")
}

/// `last × k` to the cent.
fn cents(last: f64, k: f64) -> Decimal {
    dec((last * k * 100.0).round() / 100.0)
}

/// `mark × k` to the nickel, never under one.
fn nickels(mark: f64, k: f64) -> Decimal {
    dec(((mark * k * 20.0).round() / 20.0).max(0.05))
}

fn tomorrow() -> jiff::Timestamp {
    taji_types::clock::now() + jiff::SignedDuration::from_hours(24)
}

/// The next weekday at 20:00 UTC, a good-till inside a session.
fn good_till() -> GoodTill {
    let mut day = taji_live::et_now().date();
    loop {
        day = day.tomorrow().expect("a day");
        if !matches!(
            day.weekday(),
            jiff::civil::Weekday::Saturday | jiff::civil::Weekday::Sunday
        ) {
            break;
        }
    }
    GoodTill::At(
        day.at(20, 0, 0, 0)
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .expect("an instant")
            .timestamp(),
    )
}

// ---- equity, on AAPL ----

fn shares(side: Side, exec: Exec, tif: Tif, constraints: Option<Constraints>) -> OrderKind {
    OrderKind::Order {
        instrument: Instrument::Equity {
            symbol: "AAPL".into(),
        },
        side,
        qty: Decimal::ONE,
        entry: Some(exec),
        exits: vec![],
        tif,
        session: EquitySession::Regular,
        notional: None,
        effect: None,
        constraints,
        chase: None,
    }
}

fn buy(exec: Exec, tif: Tif) -> OrderKind {
    shares(Side::Buy, exec, tif, None)
}

/// A buy limit at 0.6× with `c`.
fn held_limit(last: f64, c: Constraints) -> OrderKind {
    shares(Side::Buy, Exec::Limit(cents(last, 0.6)), Tif::Day, Some(c))
}

/// One test per word: `$body` runs on `$p`, an open [`Live`] (a SKIP without
/// the sign-in or the user's yes), which closes after it.
macro_rules! order_test {
    ($name:ident, $class:literal, $word:literal, |$p:ident| $body:block) => {
        order_test!($name, $class, $word, open, |$p| $body);
    };
    ($name:ident, $class:literal, $word:literal, $open:ident, |$p:ident| $body:block) => {
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        #[ignore = "needs a Schwab sign-in and SCHWAB_LIVE_ORDERS=1 (a live account)"]
        async fn $name() {
            let Some($p) = Live::$open($class, $word).await else {
                return;
            };
            $body
            $p.close().await;
        }
    };
}

macro_rules! equity_rest {
    ($name:ident, $word:literal, $expect:expr, |$last:ident| $kind:expr) => {
        order_test!($name, "equity", $word, |p| {
            let $last = p.last("AAPL").await;
            p.rest(&$kind, Basis::Last($last), $expect).await;
        });
    };
}

/// A word whose order this suite will not place on a live account.
macro_rules! never_placed {
    ($name:ident, $class:literal, $word:literal, $why:literal) => {
        #[test]
        #[ignore = "never placed on a live account"]
        fn $name() {
            cell($class, $word, concat!("SKIP ", $why));
        }
    };
}

order_test!(equity_market, "equity", "market", open_fills, |p| {
    let last = p.last("AAPL").await;
    p.round_trip(
        &buy(Exec::Market, Tif::Day),
        |qty| OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "AAPL".into(),
            },
            side: Side::Sell,
            qty,
            entry: Some(Exec::Market),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: Some(PositionIntentEffect::Close),
            constraints: None,
            chase: None,
        },
        last,
    )
    .await;
});

order_test!(equity_notional, "equity", "notional", open_fills, |p| {
    let last = p.last("AAPL").await;
    let dollars = OrderKind::Order {
        instrument: Instrument::Equity {
            symbol: "AAPL".into(),
        },
        side: Side::Buy,
        qty: Decimal::ZERO,
        entry: Some(Exec::Market),
        exits: vec![],
        tif: Tif::Day,
        session: EquitySession::Regular,
        notional: Some(cents(last, 0.9)),
        effect: None,
        constraints: None,
        chase: None,
    };
    p.round_trip(
        &dollars,
        |qty| OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "AAPL".into(),
            },
            side: Side::Sell,
            qty,
            entry: Some(Exec::Market),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: Some(PositionIntentEffect::Close),
            constraints: None,
            chase: None,
        },
        last,
    )
    .await;
});

equity_rest!(equity_limit, "limit", Expect::Rest, |last| buy(
    Exec::Limit(cents(last, 0.6)),
    Tif::Day
));
equity_rest!(equity_day, "day", Expect::Rest, |last| buy(
    Exec::Limit(cents(last, 0.6)),
    Tif::Day
));
equity_rest!(equity_gtc, "gtc", Expect::Rest, |last| buy(
    Exec::Limit(cents(last, 0.6)),
    Tif::Gtc
));
equity_rest!(equity_gtd, "gtd", Expect::Rest, |last| buy(
    Exec::Limit(cents(last, 0.6)),
    Tif::Gtd(good_till())
));
equity_rest!(equity_fok, "fok", Expect::Either, |last| buy(
    Exec::Limit(cents(last, 0.6)),
    Tif::Fok
));
equity_rest!(equity_stop, "stop", Expect::Rest, |last| buy(
    Exec::Stop(cents(last, 1.4)),
    Tif::Day
));
equity_rest!(equity_stop_limit, "stop_limit", Expect::Rest, |last| buy(
    Exec::StopLimit {
        stop: cents(last, 1.4),
        limit: cents(last, 1.45),
    },
    Tif::Day
));
equity_rest!(
    equity_trailing_stop,
    "trailing_stop",
    Expect::Rest,
    |last| buy(
        Exec::TrailingStop(Trail::Amount(cents(last, 0.4))),
        Tif::Day
    )
);
equity_rest!(
    equity_trailing_stop_limit,
    "trailing_stop_limit",
    Expect::Rest,
    |last| buy(
        Exec::TrailingStopLimit {
            trail: Trail::Amount(cents(last, 0.4)),
            limit_offset: cents(last, 0.4),
        },
        Tif::Day
    )
);

order_test!(equity_moc, "equity", "moc", open_fills, |p| {
    if et_minute() >= 15 * 60 + 30 {
        p.cell("SKIP past_the_close_cutoff");
    } else {
        let last = p.last("AAPL").await;
        p.rest(&buy(Exec::Moc, Tif::Day), Basis::Last(last), Expect::Rest)
            .await;
    }
});

order_test!(equity_loc, "equity", "loc", |p| {
    if !rth() || et_minute() >= 15 * 60 + 30 {
        p.cell("SKIP outside_the_loc_window");
    } else {
        let last = p.last("AAPL").await;
        let kind = buy(Exec::Loc(cents(last, 0.6)), Tif::Day);
        p.rest(&kind, Basis::Last(last), Expect::Rest).await;
    }
});

equity_rest!(equity_bracket, "bracket", Expect::Rest, |last| {
    OrderKind::Order {
        instrument: Instrument::Equity {
            symbol: "AAPL".into(),
        },
        side: Side::Buy,
        qty: Decimal::ONE,
        entry: Some(Exec::Limit(cents(last, 0.6))),
        exits: vec![Tranche {
            qty: Decimal::ONE,
            take: Some(cents(last, 1.4)),
            stop: Stop {
                price: cents(last, 0.5),
                limit: None,
                adjust: None,
            },
            oca: OcaMode::CancelWithBlock,
        }],
        tif: Tif::Day,
        session: EquitySession::Regular,
        notional: None,
        effect: None,
        constraints: None,
        chase: None,
    }
});

equity_rest!(equity_oto, "oto", Expect::Rest, |last| {
    OrderKind::Order {
        instrument: Instrument::Equity {
            symbol: "AAPL".into(),
        },
        side: Side::Buy,
        qty: Decimal::ONE,
        entry: Some(Exec::Limit(cents(last, 0.6))),
        exits: vec![Tranche {
            qty: Decimal::ONE,
            take: None,
            stop: Stop {
                price: cents(last, 0.5),
                limit: None,
                adjust: None,
            },
            oca: OcaMode::default(),
        }],
        tif: Tif::Day,
        session: EquitySession::Regular,
        notional: None,
        effect: None,
        constraints: None,
        chase: None,
    }
});

// A buy-side pair, the exit of a short: a limit under the market and a stop
// over it, so neither leg sells what the account does not hold.
equity_rest!(equity_oco, "oco", Expect::Either, |last| {
    OrderKind::Order {
        instrument: Instrument::Equity {
            symbol: "AAPL".into(),
        },
        side: Side::Buy,
        qty: Decimal::ONE,
        entry: None,
        exits: vec![Tranche {
            qty: Decimal::ONE,
            take: Some(cents(last, 0.6)),
            stop: Stop {
                price: cents(last, 1.4),
                limit: None,
                adjust: None,
            },
            oca: OcaMode::CancelWithBlock,
        }],
        tif: Tif::Day,
        session: EquitySession::Regular,
        notional: None,
        effect: None,
        constraints: None,
        chase: None,
    }
});

equity_rest!(equity_all_or_none, "all_or_none", Expect::Rest, |last| {
    held_limit(
        last,
        Constraints {
            all_or_none: true,
            ..Constraints::default()
        },
    )
});
equity_rest!(
    equity_do_not_reduce,
    "do_not_reduce",
    Expect::Rest,
    |last| {
        held_limit(
            last,
            Constraints {
                do_not_reduce: true,
                ..Constraints::default()
            },
        )
    }
);
equity_rest!(equity_route, "route", Expect::Either, |last| held_limit(
    last,
    Constraints {
        route: Some("NASDAQ".into()),
        ..Constraints::default()
    }
));
equity_rest!(equity_activate_at, "activate_at", Expect::Either, |last| {
    held_limit(
        last,
        Constraints {
            activate_at: Some(tomorrow()),
            ..Constraints::default()
        },
    )
});
equity_rest!(
    equity_tax_lot,
    "tax_lot",
    Expect::Either,
    |last| held_limit(
        last,
        Constraints {
            tax_lot: Some(TaxLot::Fifo),
            ..Constraints::default()
        }
    )
);
equity_rest!(equity_trigger, "trigger", Expect::Either, |last| shares(
    Side::Buy,
    Exec::Stop(cents(last, 1.4)),
    Tif::Day,
    Some(Constraints {
        trigger: Some(Trigger::Last),
        ..Constraints::default()
    })
));
equity_rest!(
    equity_activation_price,
    "activation_price",
    Expect::Either,
    |last| shares(
        Side::Buy,
        Exec::TrailingStop(Trail::Amount(cents(last, 0.4))),
        Tif::Day,
        Some(Constraints {
            activation_price: Some(cents(last, 1.4)),
            ..Constraints::default()
        })
    )
);
equity_rest!(
    equity_stop_link,
    "stop_link",
    Expect::Either,
    |last| shares(
        Side::Buy,
        Exec::TrailingStop(Trail::Amount(cents(last, 0.4))),
        Tif::Day,
        Some(Constraints {
            stop_link: Some(LinkBasis::Mark),
            ..Constraints::default()
        })
    )
);
equity_rest!(equity_limit_link, "limit_link", Expect::Either, |last| {
    shares(
        Side::Buy,
        Exec::TrailingStopLimit {
            trail: Trail::Amount(cents(last, 0.4)),
            limit_offset: cents(last, 0.4),
        },
        Tif::Day,
        Some(Constraints {
            limit_link: Some(PriceLink {
                basis: LinkBasis::Last,
                unit: LinkUnit::Value,
            }),
            ..Constraints::default()
        }),
    )
});

// A short sale resting far over the market; refused on a cash account.
equity_rest!(equity_short, "short", Expect::Either, |last| {
    OrderKind::Order {
        instrument: Instrument::Equity {
            symbol: "AAPL".into(),
        },
        side: Side::Sell,
        qty: Decimal::ONE,
        entry: Some(Exec::Limit(cents(last, 1.4))),
        exits: vec![],
        tif: Tif::Day,
        session: EquitySession::Regular,
        notional: None,
        effect: Some(PositionIntentEffect::Open),
        constraints: None,
        chase: None,
    }
});

never_placed!(
    equity_all_shares,
    "equity",
    "all_shares",
    "sells_the_whole_position"
);

// ---- options, on AAPL's call nearest the money three weeks out ----

/// The contract every option test trades, its put twin, and the next strike
/// up for a spread, each with its mark.
struct Contract {
    call: (Leg, f64),
    put: (Leg, f64),
    higher: (Leg, f64),
}

fn leg_of(row: &Value, side: Side, effect: PositionIntentEffect) -> Option<(Leg, f64)> {
    let symbol = row["symbol"].as_str()?.replace(' ', "");
    let right = match row["putCall"].as_str()? {
        "CALL" => OptionRight::Call,
        "PUT" => OptionRight::Put,
        _ => return None,
    };
    let (date, _) = symbol.split_at(symbol.len() - 9);
    let date = &date[date.len() - 6..];
    let expiry = jiff::civil::Date::strptime("%y%m%d", date).ok()?;
    let strike = dec(row["strikePrice"].as_f64()?);
    let mark = row["mark"].as_f64().filter(|m| *m > 0.0)?;
    Some((
        Leg {
            instrument: Instrument::Option {
                root: "AAPL".into(),
                expiry,
                strike,
                right,
            },
            side,
            ratio: 1,
            effect: Some(effect),
        },
        mark,
    ))
}

async fn contract(client: &SchwabClient) -> Contract {
    let today = taji_live::et_now().date();
    let from = today
        .checked_add(jiff::Span::new().days(21))
        .expect("a date");
    let to = today
        .checked_add(jiff::Span::new().days(45))
        .expect("a date");
    let chain = first(
        market::chains_raw(
            client,
            "AAPL",
            &[
                ("strikeCount", "4".to_string()),
                ("fromDate", from.to_string()),
                ("toDate", to.to_string()),
            ],
        )
        .await,
    )
    .expect("AAPL's chain");
    let under = chain["underlyingPrice"].as_f64().expect("the underlying");
    let rows = |map: &str| -> Vec<Value> {
        chain[map]
            .as_object()
            .and_then(|m| m.values().next())
            .and_then(Value::as_object)
            .map(|strikes| {
                strikes
                    .values()
                    .filter_map(|r| r[0].as_object())
                    .map(|r| Value::Object(r.clone()))
                    .collect()
            })
            .unwrap_or_default()
    };
    let nearest = |rows: &[Value]| -> usize {
        (0..rows.len())
            .min_by(|a, b| {
                let gap =
                    |i: &usize| (rows[*i]["strikePrice"].as_f64().unwrap_or(0.0) - under).abs();
                gap(a).total_cmp(&gap(b))
            })
            .expect("a strike")
    };
    let mut calls = rows("callExpDateMap");
    calls.sort_by(|a, b| {
        a["strikePrice"]
            .as_f64()
            .unwrap_or(0.0)
            .total_cmp(&b["strikePrice"].as_f64().unwrap_or(0.0))
    });
    let puts = rows("putExpDateMap");
    let at = nearest(&calls);
    let open = PositionIntentEffect::Open;
    Contract {
        call: leg_of(&calls[at], Side::Buy, open).expect("the call"),
        put: leg_of(&puts[nearest(&puts)], Side::Sell, open).expect("the put"),
        higher: leg_of(
            calls.get(at + 1).expect("a higher strike"),
            Side::Sell,
            open,
        )
        .expect("the higher call"),
    }
}

/// One contract of `leg`'s, its side and effect, with no exits.
fn contracts(leg: &Leg, exec: Exec, tif: Tif, constraints: Option<Constraints>) -> OrderKind {
    group(leg, Decimal::ONE, Some(exec), vec![], tif, constraints)
}

fn group(
    leg: &Leg,
    qty: Decimal,
    entry: Option<Exec>,
    exits: Vec<Tranche>,
    tif: Tif,
    constraints: Option<Constraints>,
) -> OrderKind {
    OrderKind::Order {
        instrument: leg.instrument.clone(),
        side: leg.side,
        qty,
        entry,
        exits,
        tif,
        session: EquitySession::Regular,
        notional: None,
        effect: leg.effect,
        constraints,
        chase: None,
    }
}

macro_rules! option_rest {
    ($name:ident, $word:literal, $expect:expr, |$leg:ident, $mark:ident| $kind:expr) => {
        order_test!($name, "option", $word, |p| {
            if !rth() {
                p.cell("SKIP outside_rth");
            } else {
                let c = p.contract().await;
                let ($leg, $mark) = (&c.call.0, c.call.1);
                p.rest(&$kind, Basis::Last($mark), $expect).await;
            }
        });
    };
}

/// A buy limit at half the mark with `tif`.
fn half(leg: &Leg, mark: f64, tif: Tif) -> OrderKind {
    contracts(leg, Exec::Limit(nickels(mark, 0.5)), tif, None)
}

fn half_with(leg: &Leg, mark: f64, c: Constraints) -> OrderKind {
    contracts(leg, Exec::Limit(nickels(mark, 0.5)), Tif::Day, Some(c))
}

order_test!(option_market, "option", "market", open_fills, |p| {
    let c = p.contract().await;
    let (leg, mark) = c.call;
    let close = Leg {
        side: Side::Sell,
        effect: Some(PositionIntentEffect::Close),
        ..leg.clone()
    };
    p.round_trip(
        &contracts(&leg, Exec::Market, Tif::Day, None),
        |qty| group(&close, qty, Some(Exec::Market), vec![], Tif::Day, None),
        mark,
    )
    .await;
});

option_rest!(option_limit, "limit", Expect::Rest, |leg, mark| half(
    leg,
    mark,
    Tif::Day
));
option_rest!(option_day, "day", Expect::Rest, |leg, mark| half(
    leg,
    mark,
    Tif::Day
));
option_rest!(option_gtc, "gtc", Expect::Rest, |leg, mark| half(
    leg,
    mark,
    Tif::Gtc
));
option_rest!(option_gtd, "gtd", Expect::Either, |leg, mark| half(
    leg,
    mark,
    Tif::Gtd(good_till())
));
option_rest!(option_fok, "fok", Expect::Either, |leg, mark| half(
    leg,
    mark,
    Tif::Fok
));
option_rest!(option_ioc, "ioc", Expect::Either, |leg, mark| half(
    leg,
    mark,
    Tif::Ioc
));
option_rest!(
    option_end_of_week,
    "end_of_week",
    Expect::Either,
    |leg, mark| { half(leg, mark, Tif::EndOfWeek) }
);
option_rest!(
    option_end_of_month,
    "end_of_month",
    Expect::Either,
    |leg, mark| { half(leg, mark, Tif::EndOfMonth) }
);
option_rest!(
    option_next_end_of_month,
    "next_end_of_month",
    Expect::Either,
    |leg, mark| half(leg, mark, Tif::NextEndOfMonth)
);
option_rest!(option_stop, "stop", Expect::Either, |leg, mark| contracts(
    leg,
    Exec::Stop(nickels(mark, 1.5)),
    Tif::Day,
    None
));
option_rest!(
    option_stop_limit,
    "stop_limit",
    Expect::Either,
    |leg, mark| {
        contracts(
            leg,
            Exec::StopLimit {
                stop: nickels(mark, 1.5),
                limit: nickels(mark, 1.6),
            },
            Tif::Day,
            None,
        )
    }
);
option_rest!(
    option_trailing_stop,
    "trailing_stop",
    Expect::Either,
    |leg, mark| {
        contracts(
            leg,
            Exec::TrailingStop(Trail::Amount(nickels(mark, 0.5))),
            Tif::Day,
            None,
        )
    }
);
option_rest!(option_bracket, "bracket", Expect::Either, |leg, mark| {
    group(
        leg,
        Decimal::ONE,
        Some(Exec::Limit(nickels(mark, 0.5))),
        vec![Tranche {
            qty: Decimal::ONE,
            take: Some(nickels(mark, 1.5)),
            stop: Stop {
                price: nickels(mark, 0.25),
                limit: None,
                adjust: None,
            },
            oca: OcaMode::default(),
        }],
        Tif::Day,
        None,
    )
});
option_rest!(option_oto, "oto", Expect::Either, |leg, mark| {
    group(
        leg,
        Decimal::ONE,
        Some(Exec::Limit(nickels(mark, 0.5))),
        vec![Tranche {
            qty: Decimal::ONE,
            take: None,
            stop: Stop {
                price: nickels(mark, 0.25),
                limit: None,
                adjust: None,
            },
            oca: OcaMode::default(),
        }],
        Tif::Day,
        None,
    )
});
// The exit of a short call: a buy-to-close limit under the mark and a stop
// over it; Schwab refuses it where no short is held.
option_rest!(option_oco, "oco", Expect::Either, |leg, mark| {
    let close = Leg {
        side: Side::Buy,
        effect: Some(PositionIntentEffect::Close),
        ..leg.clone()
    };
    group(
        &close,
        Decimal::ONE,
        None,
        vec![Tranche {
            qty: Decimal::ONE,
            take: Some(nickels(mark, 0.5)),
            stop: Stop {
                price: nickels(mark, 1.5),
                limit: None,
                adjust: None,
            },
            oca: OcaMode::default(),
        }],
        Tif::Day,
        None,
    )
});
option_rest!(
    option_all_or_none,
    "all_or_none",
    Expect::Either,
    |leg, mark| {
        half_with(
            leg,
            mark,
            Constraints {
                all_or_none: true,
                ..Constraints::default()
            },
        )
    }
);
option_rest!(
    option_do_not_reduce,
    "do_not_reduce",
    Expect::Either,
    |leg, mark| {
        half_with(
            leg,
            mark,
            Constraints {
                do_not_reduce: true,
                ..Constraints::default()
            },
        )
    }
);
option_rest!(
    option_route,
    "route",
    Expect::Either,
    |leg, mark| half_with(
        leg,
        mark,
        Constraints {
            route: Some("CBOE".into()),
            ..Constraints::default()
        }
    )
);
option_rest!(
    option_activate_at,
    "activate_at",
    Expect::Either,
    |leg, mark| {
        half_with(
            leg,
            mark,
            Constraints {
                activate_at: Some(tomorrow()),
                ..Constraints::default()
            },
        )
    }
);
option_rest!(option_tax_lot, "tax_lot", Expect::Either, |leg, mark| {
    half_with(
        leg,
        mark,
        Constraints {
            tax_lot: Some(TaxLot::Fifo),
            ..Constraints::default()
        },
    )
});
option_rest!(option_trigger, "trigger", Expect::Either, |leg, mark| {
    contracts(
        leg,
        Exec::Stop(nickels(mark, 1.5)),
        Tif::Day,
        Some(Constraints {
            trigger: Some(Trigger::Last),
            ..Constraints::default()
        }),
    )
});
option_rest!(
    option_activation_price,
    "activation_price",
    Expect::Either,
    |leg, mark| contracts(
        leg,
        Exec::TrailingStop(Trail::Amount(nickels(mark, 0.5))),
        Tif::Day,
        Some(Constraints {
            activation_price: Some(nickels(mark, 1.5)),
            ..Constraints::default()
        })
    )
);
option_rest!(
    option_stop_link,
    "stop_link",
    Expect::Either,
    |leg, mark| {
        contracts(
            leg,
            Exec::TrailingStop(Trail::Amount(nickels(mark, 0.5))),
            Tif::Day,
            Some(Constraints {
                stop_link: Some(LinkBasis::Mark),
                ..Constraints::default()
            }),
        )
    }
);

never_placed!(
    option_all_shares,
    "option",
    "all_shares",
    "sells_the_whole_position"
);

// A debit call spread at half its marks' difference.
order_test!(option_multi_leg, "option", "multi_leg", |p| {
    if !rth() {
        p.cell("SKIP outside_rth");
    } else {
        let c = p.contract().await;
        let spread = (c.call.1 - c.higher.1).max(0.1);
        let kind = OrderKind::Spread {
            legs: vec![c.call.0.clone(), c.higher.0.clone()],
            qty: Decimal::ONE,
            net: NetPrice::Debit(nickels(spread, 0.5)),
            tif: Tif::Day,
            session: EquitySession::Regular,
            constraints: None,
            chase: None,
            exits: vec![],
        };
        p.rest(&kind, Basis::Last(spread), Expect::Either).await;
    }
});

// A put sold to open far over its mark.
order_test!(option_short, "option", "short", |p| {
    if !rth() {
        p.cell("SKIP outside_rth");
    } else {
        let c = p.contract().await;
        let (leg, mark) = &c.put;
        let kind = contracts(leg, Exec::Limit(nickels(*mark, 1.5)), Tif::Day, None);
        p.rest(&kind, Basis::Last(*mark), Expect::Either).await;
    }
});

/// Each declared word's test where its name is not `<class>_<word>`.
const NAMED: &[(&str, &str, &str)] = &[];

#[test]
fn every_declared_word_has_a_test() {
    let missing = taji_live::untested(&taji_schwab::schwab_capabilities(), NAMED);
    assert!(missing.is_empty(), "declared, no test: {missing:#?}");
}

// ---- data, off the sign-in alone ----

macro_rules! read_test {
    ($name:ident, $class:literal, $word:literal, |$c:ident| $body:block) => {
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        #[ignore = "needs a Schwab sign-in (reads a live account's data)"]
        async fn $name() {
            let Some($c) = signed_in($class, $word) else {
                return;
            };
            $body
        }
    };
}

/// `pricehistory` at `timeframe` over the last `days`, recorded as a CELL; the
/// candles it answered, none for a refusal.
async fn bars(
    c: &SchwabClient,
    class: &str,
    symbol: &str,
    timeframe: Timeframe,
    days: i64,
) -> usize {
    let now = taji_types::clock::now().as_second();
    let read = SchwabBars::new(c.clone())
        .get_bars(&item(symbol), timeframe, now - days * 86_400, now)
        .await;
    read_cell(class, "bars", &read);
    let Ok(rows) = &read else { return 0 };
    note(&format!("{symbol} {timeframe}: {} bars", rows.len()));
    rows.len()
}

read_test!(data_equity_bars, "equity", "bars", |c| {
    bars(&c, "equity", "equity:AAPL", Timeframe::OneMinute, 4).await;
    bars(&c, "equity", "equity:AAPL", Timeframe::Daily, 30).await;
});
read_test!(data_index_bars, "index", "bars", |c| {
    for timeframe in [Timeframe::OneMinute, Timeframe::Daily] {
        let days = if timeframe == Timeframe::Daily { 30 } else { 4 };
        let got = bars(&c, "index", "index:$SPX", timeframe, days).await;
        assert!(got > 0, "$SPX {timeframe}: no candles");
    }
});
read_test!(data_future_bars, "future", "bars", |c| {
    // `/ES` is keyed by the contract it stands for (`/ESZ26`).
    let quoted = market::quotes(&c, &["/ES".into()]).await.expect("/ES");
    let front = quoted
        .as_object()
        .and_then(|m| m.keys().next())
        .map(|key| taji_schwab::symbol::from_schwab(key))
        .expect("a keyed /ES");
    let dated = format!("future:{front}");
    for symbol in ["continuous:@ES", &dated] {
        for timeframe in [Timeframe::OneMinute, Timeframe::Daily] {
            let days = if timeframe == Timeframe::Daily { 30 } else { 4 };
            let got = bars(&c, "future", symbol, timeframe, days).await;
            assert!(got > 0, "{symbol} {timeframe}: no candles");
        }
    }
});
read_test!(data_option_bars, "option", "bars", |c| {
    let contract = contract(&c).await;
    let symbol = occ(&contract.call.0);
    bars(&c, "option", &symbol, Timeframe::OneMinute, 4).await;
    let got = bars(&c, "option", &symbol, Timeframe::Daily, 30).await;
    assert!(got > 0, "{symbol} daily: no candles");
});

async fn quote(c: &SchwabClient, class: &str, symbol: &str) {
    let read = market::quotes(c, &[symbol.to_string()]).await;
    read_cell(class, "quotes", &read);
    if let Ok(body) = &read {
        note(&format!(
            "{symbol}: {}",
            body.as_object().map_or(0, |m| m.len())
        ));
    }
}

read_test!(data_equity_quotes, "equity", "quotes", |c| {
    quote(&c, "equity", "AAPL").await;
});
read_test!(data_index_quotes, "index", "quotes", |c| {
    quote(&c, "index", "$SPX").await;
});
read_test!(data_future_quotes, "future", "quotes", |c| {
    quote(&c, "future", "/ES").await;
});
read_test!(data_option_quotes, "option", "quotes", |c| {
    let contract = contract(&c).await;
    let symbol = taji_schwab::symbol::spell(&item(&occ(&contract.call.0))).expect("an OCC");
    quote(&c, "option", &symbol).await;
});

/// A leg on AAPL as an item, `option:<OCC>`.
fn occ(leg: &Leg) -> String {
    format!("option:{}", leg.instrument.id())
}

/// `text`, `kind:key`, as an item.
fn item(text: &str) -> taji_brokerage::Subject {
    text.parse().expect("an item")
}

read_test!(data_chains, "option", "chains", |c| {
    let read = first(market::chains_raw(&c, "AAPL", &[("strikeCount", "2".to_string())]).await);
    read_cell("option", "chains", &read);
    let expirations = first(market::expirations_raw(&c, "AAPL").await);
    read_cell("option", "expirations", &expirations);
});
read_test!(data_screener, "equity", "screener", |c| {
    let read = first(market::movers_raw(&c, "$SPX", None, None).await);
    read_cell("equity", "screener", &read);
});
read_test!(data_search, "equity", "search", |c| {
    for projection in [Projection::SymbolSearch, Projection::DescSearch] {
        let read = first(
            market::instruments_raw(&c, market::SEARCH_FORMAT, &[("AAPL", projection)]).await,
        );
        read_cell("equity", "search", &read);
    }
});
read_test!(data_fundamentals, "equity", "fundamentals", |c| {
    let read = first(
        market::instruments_raw(
            &c,
            market::FUNDAMENTALS_FORMAT,
            &[("AAPL", Projection::Fundamental)],
        )
        .await,
    );
    read_cell("equity", "fundamentals", &read);
});
read_test!(data_instrument, "equity", "instrument", |c| {
    let read = first(market::instrument_raw(&c, "037833100").await);
    read_cell("equity", "instrument", &read);
});
read_test!(data_equity_reference, "equity", "reference", |c| {
    let symbols = ["AAPL".to_string()];
    let read = market::quotes_with(&c, &symbols, &["reference"]).await;
    read_cell("equity", "reference", &read);
    if let Ok(body) = &read {
        let keys: Vec<&String> = body["AAPL"]["reference"]
            .as_object()
            .map(|o| o.keys().collect())
            .unwrap_or_default();
        note(&format!("AAPL reference keys: {keys:?}"));
    }
});

read_test!(data_quotes_fields, "equity", "quote_fields", |c| {
    let symbols = ["SPY".to_string()];
    for fields in [
        &["quote"][..],
        &["fundamental"],
        &["extended"],
        &["reference"],
        &["regular"],
    ] {
        let read = market::quotes_with(&c, &symbols, fields).await;
        read_cell("equity", "quote_fields", &read);
    }
});
read_test!(data_quote_one_symbol, "equity", "quote_one", |c| {
    let read = market::quote(&c, "AAPL", &["quote"]).await;
    read_cell("equity", "quote_one", &read);
});
read_test!(data_price_history, "equity", "price_history", |c| {
    for (period_type, period, frequency_type, frequency) in [
        ("day", 1, "minute", 10),
        ("month", 1, "weekly", 1),
        ("year", 20, "monthly", 1),
        ("ytd", 1, "daily", 1),
    ] {
        let read = taji_schwab::history::price_history(
            &c,
            &taji_schwab::history::PriceHistory {
                symbol: "AAPL",
                period_type,
                period: Some(period),
                frequency_type,
                frequency,
                start_ms: None,
                end_ms: None,
                extended: false,
                previous_close: true,
            },
        )
        .await;
        read_cell("equity", "price_history", &read);
        if let Ok(body) = &read {
            note(&format!(
                "{period} {period_type} every {frequency} {frequency_type}: {} candles, previousClose {}",
                body["candles"].as_array().map_or(0, Vec::len),
                body["previousClose"]
            ));
        }
    }
});
read_test!(data_chain_strategies, "option", "chain_strategy", |c| {
    for strategy in ["ANALYTICAL", "VERTICAL", "CALENDAR", "STRADDLE"] {
        let mut params = vec![
            ("strategy", strategy.to_string()),
            ("strikeCount", "2".to_string()),
            ("range", "NTM".to_string()),
            ("includeUnderlyingQuote", "true".to_string()),
        ];
        if strategy == "ANALYTICAL" {
            params.extend([
                ("volatility", "30".to_string()),
                ("underlyingPrice", "200".to_string()),
                ("interestRate", "4".to_string()),
                ("daysToExpiration", "30".to_string()),
            ]);
        } else if strategy != "STRADDLE" {
            params.push(("interval", "5".to_string()));
        }
        let read = first(market::chains_raw(&c, "AAPL", &params).await);
        read_cell("option", "chain_strategy", &read);
    }
});
read_test!(data_screener_sorts, "equity", "screener_sort", |c| {
    for sort in market::MOVER_SORTS {
        let read = first(market::movers_raw(&c, "$SPX", Some(sort), Some(60)).await);
        read_cell("equity", "screener_sort", &read);
    }
});
read_test!(
    data_search_projections,
    "equity",
    "search_projection",
    |c| {
        for (symbol, projection) in [
            ("AAP.*", Projection::SymbolRegex),
            ("APPLE.*", Projection::DescRegex),
            ("AAPL", Projection::Search),
        ] {
            let read = first(
                market::instruments_raw(&c, market::SEARCH_FORMAT, &[(symbol, projection)]).await,
            );
            read_cell("equity", "search_projection", &read);
        }
    }
);
read_test!(data_markets, "equity", "markets", |c| {
    let date = taji_live::et_now().date().to_string();
    for one in market::MARKETS {
        let read = market::market(&c, one, Some(&date)).await;
        read_cell("equity", "markets", &read);
    }
});
read_test!(data_tier, "equity", "tier", |c| {
    let read = market::quotes_with(
        &c,
        &["AAPL".into(), "$SPX".into(), "/ES".into()],
        &["quote"],
    )
    .await;
    read_cell("equity", "tier", &read);
    if let Ok(body) = &read {
        for (symbol, entry) in body.as_object().into_iter().flatten() {
            note(&format!("{symbol} realtime {}", entry["realtime"]));
        }
    }
});

// ---- the streamer ----

/// The first frame of `service` on `symbol` within 20 s.
async fn first_frame(c: &SchwabClient, class: &str, word: &str, service: Service, symbol: &str) {
    let stream = SchwabStream::of(c.clone());
    let mut rx = stream
        .subscribe(service, &item(symbol))
        .expect("subscribed");
    let frame = tokio::time::timeout(Duration::from_secs(20), rx.recv()).await;
    match frame {
        Ok(Ok(row)) if row["status"] == "lapsed" => {
            cell(class, word, "REFUSED lapsed");
            panic!("{}", row["message"]);
        }
        Ok(Ok(_)) => cell(class, word, "PASS"),
        other => {
            cell(class, word, "REFUSED no_frame");
            panic!("{word} {symbol}: {other:?}");
        }
    }
}

macro_rules! live_test {
    ($name:ident, $class:literal, $word:literal, $hours:expr, |$c:ident| $body:block) => {
        read_test!($name, $class, $word, |$c| {
            if $hours {
                $body
            } else {
                cell($class, $word, "SKIP outside_hours");
            }
        });
    };
}

live_test!(live_equity_quotes, "equity", "live_quotes", rth(), |c| {
    first_frame(
        &c,
        "equity",
        "live_quotes",
        Service::LevelOneEquities,
        "equity:AAPL",
    )
    .await;
});
live_test!(live_option_quotes, "option", "live_quotes", rth(), |c| {
    let contract = contract(&c).await;
    first_frame(
        &c,
        "option",
        "live_quotes",
        Service::LevelOneOptions,
        &occ(&contract.call.0),
    )
    .await;
});
live_test!(live_index_quotes, "index", "live_quotes", rth(), |c| {
    first_frame(
        &c,
        "index",
        "live_quotes",
        Service::LevelOneEquities,
        "index:$SPX",
    )
    .await;
});
live_test!(live_future_quotes, "future", "live_quotes", globex(), |c| {
    first_frame(
        &c,
        "future",
        "live_quotes",
        Service::LevelOneFutures,
        "continuous:@ES",
    )
    .await;
});
live_test!(live_equity_depth, "equity", "depth", rth(), |c| {
    first_frame(&c, "equity", "depth", Service::NasdaqBook, "equity:AAPL").await;
    first_frame(&c, "equity", "depth", Service::NyseBook, "equity:IBM").await;
});
live_test!(live_option_depth, "option", "depth", rth(), |c| {
    let contract = contract(&c).await;
    first_frame(
        &c,
        "option",
        "depth",
        Service::OptionsBook,
        &occ(&contract.call.0),
    )
    .await;
});

/// One closed 1m bar within 75 s, past the forming frames before it.
async fn live_bar(c: &SchwabClient, class: &str, symbol: &str) {
    let stream = SchwabStream::of(c.clone());
    let mut rx = stream
        .subscribe_bars(&item(symbol), Timeframe::OneMinute, None)
        .await
        .expect("subscribed");
    let closed = tokio::time::timeout(Duration::from_secs(75), async {
        loop {
            match rx.recv().await {
                Ok(BarEvent::Live(bar)) if bar.is_closed => return Ok(bar),
                Ok(_) => {}
                Err(e) => return Err(e),
            }
        }
    })
    .await;
    match closed {
        Ok(Ok(_)) => cell(class, "live_bars", "PASS"),
        other => {
            cell(class, "live_bars", "REFUSED no_bar");
            panic!("{symbol}: {other:?}");
        }
    }
}

live_test!(live_equity_bars, "equity", "live_bars", rth(), |c| {
    live_bar(&c, "equity", "equity:AAPL").await;
});
live_test!(live_future_bars, "future", "live_bars", globex(), |c| {
    live_bar(&c, "future", "continuous:@ES").await;
});

/// The minute forming off level-one trades: over up to 150 s, forming frames
/// for a minute, then its chart row closed; it fails on a forming frame for
/// a sealed minute. Noted: each minute's frames and largest gap (level one's
/// cadence, an `## Open` line of the vendor doc), each chart row's lateness
/// past its minute, and a row landing after the next minute formed (never
/// held for it).
async fn live_forming(c: &SchwabClient, class: &str, symbol: &str) {
    use tokio::sync::broadcast::error::RecvError;
    let stream = SchwabStream::of(c.clone());
    let mut rx = stream
        .subscribe_bars(&item(symbol), Timeframe::OneMinute, None)
        .await
        .expect("subscribed");
    let mut frames: std::collections::BTreeMap<i64, (u32, Duration, std::time::Instant)> =
        std::collections::BTreeMap::new();
    let mut sealed: Option<i64> = None;
    let mut broken: Vec<String> = Vec::new();
    let watched = tokio::time::timeout(Duration::from_secs(150), async {
        loop {
            let bar = match rx.recv().await {
                Ok(BarEvent::Live(bar)) => bar,
                Ok(_) | Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => return "closed",
            };
            let minute = bar.bar.time;
            if bar.is_closed {
                let late = taji_types::clock::now().as_millisecond() - (minute + 60) * 1000;
                note(&format!(
                    "{symbol} closed {minute}, {late} ms past its minute: o {} h {} l {} c {} v {}",
                    bar.bar.open, bar.bar.high, bar.bar.low, bar.bar.close, bar.bar.volume
                ));
                if let Some((newest, _)) = frames.last_key_value()
                    && minute < *newest
                {
                    note(&format!("{symbol} closed {minute} after {newest} formed"));
                }
                sealed = Some(sealed.map_or(minute, |s| s.max(minute)));
                continue;
            }
            if sealed.is_some_and(|s| minute <= s) {
                broken.push(format!("forming {minute} after its seal"));
                continue;
            }
            let now = std::time::Instant::now();
            let entry = frames.entry(minute).or_insert((0, Duration::ZERO, now));
            entry.0 += 1;
            entry.1 = entry.1.max(now - entry.2);
            entry.2 = now;
            // A sealed minute that formed, and the next one forming: seen.
            if let Some(s) = sealed
                && minute > s
                && frames.range(..=s).next().is_some()
            {
                return "seen";
            }
        }
    })
    .await;
    for (minute, (n, gap, _)) in &frames {
        note(&format!(
            "{symbol} forming {minute}: {n} frames, largest gap {gap:?}"
        ));
    }
    let formed_then_sealed = sealed.is_some_and(|s| frames.range(..=s).next().is_some());
    if formed_then_sealed && broken.is_empty() {
        cell(class, "live_forming", "PASS");
    } else {
        cell(class, "live_forming", "REFUSED no_forming");
        panic!(
            "{symbol}: watched {watched:?}, sealed {sealed:?}, broken {broken:?}, frames {frames:?}"
        );
    }
}

live_test!(live_equity_forming, "equity", "live_forming", rth(), |c| {
    live_forming(&c, "equity", "equity:AAPL").await;
});
live_test!(
    live_future_forming,
    "future",
    "live_forming",
    globex(),
    |c| {
        live_forming(&c, "future", "continuous:@ES").await;
    }
);

/// A screener's first row within 20 s.
async fn screener_frame(c: &SchwabClient, class: &str, service: Service, prefix: &str) {
    let stream = SchwabStream::of(c.clone());
    let mut rx = stream
        .screener(service, prefix, "VOLUME", 0)
        .expect("subscribed");
    match tokio::time::timeout(Duration::from_secs(20), rx.recv()).await {
        Ok(Ok(row)) if row["status"] != "lapsed" => cell(class, "live_screener", "PASS"),
        other => {
            cell(class, "live_screener", "REFUSED no_frame");
            panic!("{prefix}: {other:?}");
        }
    }
}

live_test!(
    live_screener_equity,
    "equity",
    "live_screener",
    rth(),
    |c| {
        screener_frame(&c, "equity", Service::ScreenerEquity, "$SPX").await;
    }
);
live_test!(
    live_screener_option,
    "option",
    "live_screener",
    rth(),
    |c| {
        screener_frame(&c, "option", Service::ScreenerOption, "OPTION_ALL").await;
    }
);

// Each connect answers `{"status": "connected"}` before any order event.
read_test!(live_account_activity, "account", "activity", |c| {
    let stream = SchwabStream::of(c.clone());
    let mut rx = stream.account_activity();
    let first = tokio::time::timeout(Duration::from_secs(20), rx.recv()).await;
    match first {
        Ok(Ok(row)) if row["status"] == "connected" => cell("account", "activity", "PASS"),
        other => {
            cell("account", "activity", "REFUSED no_connect");
            panic!("{other:?}");
        }
    }
});

// ---- the account ----

read_test!(account_numbers, "account", "numbers", |c| {
    let read = taji_schwab::accounts::account_numbers(&c).await;
    read_cell("account", "numbers", &read);
    note(&format!("{} accounts", read.map_or(0, |rows| rows.len())));
});
read_test!(account_money, "account", "money", |c| {
    let reads = SchwabReads::new(account(&c).await);
    read_cell("account", "money", &reads.money("").await);
});
read_test!(account_positions, "account", "positions", |c| {
    let broker = SchwabBroker::new(account(&c).await);
    let read = broker.positions("", "").await;
    read_cell("account", "positions", &read);
});
read_test!(account_orders, "account", "orders", |c| {
    let broker = SchwabBroker::new(account(&c).await);
    let since = taji_types::clock::now() - jiff::SignedDuration::from_hours(24 * 30);
    let read = broker.orders_since("", "", since).await;
    read_cell("account", "orders", &read);
    if let Ok(rows) = &read {
        note(&format!("{} orders in 30 days", rows.len()));
    }
});
read_test!(account_margin, "account", "margin", |c| {
    let reads = SchwabReads::new(account(&c).await);
    read_cell("account", "margin", &reads.margin("").await);
});
read_test!(account_preferences, "account", "preferences", |c| {
    let read = c.get("/trader/v1/userPreference", &[]).await;
    read_cell("account", "preferences", &read);
});
read_test!(account_routes, "account", "routes", |c| {
    let reads = SchwabReads::new(account(&c).await);
    read_cell("account", "routes", &reads.routes().await);
});
