//! A provider live suite: the adapter against its vendor's paper or demo
//! host, no kernel, window or vault.
//!
//! Shape. A provider's suite is `plugins/<dir>/tests/live.rs`, every live test
//! `#[ignore = "<what it needs>"]`, run from the repo root with
//! `cargo test -p <package> --test live -- --ignored --test-threads=1
//! [filter]`. It calls the adapter's own types (the `ExecutionOps` impl and
//! the crate's data reads), raw vendor calls only where the adapter has none.
//! One test per order word and per data product, named after the word, so a
//! filter runs one cell. Each test prints one `CELL <provider> <class> <word>
//! <PASS|REFUSED code|SKIP why> <utc>` line ([`cell`]): the dated evidence a
//! coverage cell, `depth` or a vendor-doc `## Open` line may change on.
//! Safety: the suite's own open refuses any non-paper/non-demo host, port or
//! account before the first call; a provider with no paper has its open refuse
//! every order test unless its own live-orders switch is set, only on the
//! user's yes in that session, and its reads run on the live account. [`guard`] holds
//! qty to 1, a resting price ≥30 % from its basis and market execs to
//! `LIVE_FILLS=1` ([`fills`]);
//! every order is cancelled in its test ([`Placed::cancel`], a drop guard on
//! a panic) and a fill is sold back in it, the book reading as at open
//! ([`Session::close`]). The ibkr suite and Schwab's
//! (`engine/crates/taji-open/tests/schwab_live.rs`) each carry one non-ignored
//! test, `every_declared_word_has_a_test`, that fails on [`untested`]: a
//! declared word the suite cannot place is a test printing SKIP or REFUSED,
//! never a missing test.
//!
//! Auth, per provider, never in the repo, a log or an assert message:
//! [`env::secret`] reads the process environment, else the gitignored `.env`
//! named by `TAJI_LIVE_ENV`, else `.env` beside the git common dir (a
//! worktree reads the main checkout's), under the names each provider's live
//! suite already holds. A sign-in token is never written to a file: a suite
//! that signs in does so in its own process under `TAJI_LIVE_SIGNIN=1`
//! ([`env::signed_in`]), through its plugin's own sign-in with the user at
//! the browser, and holds the tokens, rotations included, in memory until it
//! exits. A provider that dials the user's own gateway needs
//! a port and no secret; the others their keys, a demo host only where one
//! exists.

#![forbid(unsafe_code)]

pub mod env;

use std::future::Future;
use std::io::Write as _;
use std::sync::Arc;
use std::time::Duration;

use rust_decimal::Decimal;
use serde_json::Value;
use taji_brokerage::intent::{HedgeRef, OrderSource};
use taji_brokerage::{
    CapabilityMatrix, ExecutionOps, InstrumentClass, OrderIntent, OrderKind, Tri,
};

/// What each provider's suite owns.
pub trait Venue: Send + Sync {
    /// The CELL's provider word.
    fn provider() -> &'static str;
    /// The vendor's code in a refusal.
    fn code_of(why: &str) -> String;
    /// The venue's own read: does it still hold a working row of `key`.
    fn still_open(&self, key: &str) -> impl Future<Output = bool> + Send;
}

/// The suite measures the vendor's clock against the real one; no `Clock` here.
#[allow(clippy::disallowed_methods)]
fn wall_now() -> jiff::Timestamp {
    taji_brokerage::clock::now()
}

/// One line per test, written past the harness's capture.
pub fn cell(provider: &str, class: &str, word: &str, outcome: &str) {
    let at = wall_now().strftime("%Y-%m-%dT%H:%M:%SZ");
    note(&format!("CELL {provider} {class} {word} {outcome} {at}"));
}

/// A line past the harness's capture, on its own line.
pub fn note(line: &str) {
    let _ = writeln!(std::io::stdout().lock(), "\n{line}");
}

/// Asserts the distinct `HH:MM` wall-clock starts of `times` (UTC seconds) in
/// `zone` are exactly `expected`, and prints them: the hour tiers' starts a
/// vendor answers.
///
/// # Panics
/// No bars, or a start set other than `expected`.
pub fn assert_starts(
    label: &str,
    times: impl IntoIterator<Item = i64>,
    zone: &str,
    expected: &[&str],
) {
    let starts: std::collections::BTreeSet<String> = times
        .into_iter()
        .map(|t| {
            jiff::Timestamp::from_second(t)
                .expect("an instant")
                .in_tz(zone)
                .expect("a zone")
                .strftime("%H:%M")
                .to_string()
        })
        .collect();
    note(&format!("{label}: starts in {zone} {starts:?}"));
    let expected: std::collections::BTreeSet<String> =
        expected.iter().map(ToString::to_string).collect();
    assert!(!starts.is_empty(), "{label}: no bars");
    assert_eq!(starts, expected, "{label}: starts in {zone}");
}

#[must_use]
pub fn fills() -> bool {
    std::env::var("LIVE_FILLS").as_deref() == Ok("1")
}

/// What a price is checked against.
#[derive(Debug, Clone, Copy)]
pub enum Basis {
    /// At least 30 % from this.
    Last(f64),
    /// At or under this: a fixed price far under any print, where paper sends
    /// no last.
    Under(f64),
}

/// The keys whose number is a price an order rests at or triggers on.
const PRICES: &[&str] = &[
    "Limit", "Stop", "Loc", "Loo", "Mit", "limit", "stop", "trigger", "take", "price", "at",
    "Debit", "Credit",
];

/// The execs that fill at the market.
const MARKETS: &[&str] = &["Market", "Mtl", "Moc", "Moo"];

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::String(s) => s.parse().ok(),
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
}

/// Panics on a kind outside the suite's rules: a size over 1, a market exec
/// without `LIVE_FILLS=1`, or a price inside 30 % of its basis.
pub fn guard(kind: &Value, basis: Basis) {
    match kind {
        Value::Object(map) => {
            for (k, v) in map {
                if k == "qty" {
                    let qty = num(v).expect("a qty");
                    assert!(qty <= 1.0, "qty {qty} over 1");
                }
                if PRICES.contains(&k.as_str())
                    && let Some(p) = num(v)
                {
                    let p = if k == "Credit" { -p } else { p };
                    match basis {
                        Basis::Last(b) => {
                            assert!((p - b).abs() >= 0.3 * b.abs(), "{k} {p} within 30 % of {b}")
                        }
                        Basis::Under(cap) => assert!(p <= cap, "{k} {p} over {cap}"),
                    }
                }
                guard(v, basis);
            }
        }
        Value::Array(rows) => rows.iter().for_each(|v| guard(v, basis)),
        Value::String(s) => assert!(
            !MARKETS.contains(&s.as_str()) || fills(),
            "{s} fills: LIVE_FILLS=1 only"
        ),
        _ => {}
    }
}

#[must_use]
pub fn dec(price: f64) -> Decimal {
    format!("{price:.4}").parse().expect("a price")
}

#[must_use]
pub fn et_now() -> jiff::ZonedDateTime {
    wall_now().in_tz("America/New_York").expect("the ET zone")
}

/// Minutes since ET midnight.
#[must_use]
pub fn et_minute() -> i32 {
    let now = et_now();
    i32::from(now.hour()) * 60 + i32::from(now.minute())
}

/// Inside the regular session on the US equities calendar.
#[must_use]
pub fn rth() -> bool {
    taji_brokerage::calendar::equity_session(wall_now())
        == taji_brokerage::capabilities::EquitySession::Regular
}

/// CME Globex: ET Sunday 18:00 to Friday 17:00, less 17:00–18:00.
#[must_use]
pub fn globex() -> bool {
    use jiff::civil::Weekday;
    let m = et_minute();
    match et_now().weekday() {
        Weekday::Saturday => false,
        Weekday::Sunday => m >= 18 * 60,
        Weekday::Friday => m < 17 * 60,
        _ => !(17 * 60..18 * 60).contains(&m),
    }
}

fn sorted(mut rows: Vec<taji_brokerage::InstrumentPosition>) -> Vec<(String, Decimal)> {
    rows.sort_by(|a, b| a.instrument_id.cmp(&b.instrument_id));
    rows.into_iter()
        .map(|p| (p.instrument_id, p.side_quantity))
        .collect()
}

/// One order test's session: the broker on a paper account, the class and
/// word its CELL names, and the book it started on.
pub struct Session<V: Venue> {
    pub venue: V,
    pub broker: Arc<dyn ExecutionOps>,
    pub account: String,
    pub class: &'static str,
    pub word: &'static str,
    held: Vec<(String, Decimal)>,
}

impl<V: Venue> Session<V> {
    /// Reads the book it must end on.
    pub async fn open(
        venue: V,
        broker: Arc<dyn ExecutionOps>,
        account: impl Into<String>,
        class: &'static str,
        word: &'static str,
    ) -> Self {
        let account = account.into();
        let held = sorted(broker.positions("", &account).await.expect("positions"));
        Self {
            venue,
            broker,
            account,
            class,
            word,
            held,
        }
    }

    pub fn cell(&self, outcome: &str) {
        cell(V::provider(), self.class, self.word, outcome);
    }

    /// The book reads as it did at open, within 30 s (a sell-back lands).
    pub async fn close(self) {
        let mut now = Vec::new();
        for _ in 0..30 {
            now = sorted(
                self.broker
                    .positions("", &self.account)
                    .await
                    .expect("positions"),
            );
            if now == self.held {
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        assert_eq!(now, self.held, "the book changed");
    }

    /// Guarded, then sent.
    pub async fn place(&self, kind: Value, basis: Basis) -> Placed<'_, V> {
        guard(&kind, basis);
        let reference = match basis {
            Basis::Last(b) | Basis::Under(b) => b.abs(),
        };
        self.send(kind, reference, None).await
    }

    /// The intent through `validate` and `place_order`, nothing checked.
    pub async fn send(&self, kind: Value, ref_price: f64, hedge: Option<f64>) -> Placed<'_, V> {
        let kind: OrderKind = serde_json::from_value(kind).expect("a Taji kind");
        let now = wall_now();
        let intent = OrderIntent {
            intent_id: taji_brokerage::ids::mint("intent"),
            account: self.account.clone(),
            source: OrderSource::Human,
            ref_price: dec(ref_price),
            ref_price_asof: now,
            kind,
            hedge_ref: hedge.map(|price| HedgeRef {
                price: dec(price),
                asof: now,
            }),
        };
        let mut key = intent.intent_id.to_string();
        let refused = match intent.validate() {
            Err(e) => Some(format!("validate: {e}")),
            Ok(()) => match self.broker.place_order("", &intent).await {
                Ok(placed) => {
                    key = placed.order_id;
                    None
                }
                Err(e) => Some(e.to_string()),
            },
        };
        Placed {
            s: self,
            key,
            open: refused.is_none(),
            refused,
        }
    }
}

/// One placed order, cancelled on drop while it may still work.
pub struct Placed<'a, V: Venue> {
    pub s: &'a Session<V>,
    /// The order id the venue's place answered, the intent id where none did.
    pub key: String,
    pub refused: Option<String>,
    pub open: bool,
}

impl<V: Venue> Placed<'_, V> {
    /// The venue's first word: `Ok(state)` once it left `pendingsubmit`,
    /// `Err(why)` on a refusal.
    pub async fn answer(&mut self) -> Result<String, String> {
        if let Some(why) = &self.refused {
            return Err(why.clone());
        }
        let mut last = String::from("unread");
        for _ in 0..40 {
            if let Ok(s) = self.s.broker.order_status("", &self.key).await {
                if s.state == "rejected" {
                    self.open = false;
                    return Err(s.why.unwrap_or(s.state));
                }
                if s.state != "pendingsubmit" {
                    return Ok(s.state);
                }
                last = s.state;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        Ok(last)
    }

    /// Cancel, then the venue's last word within 30 s, and no working row of
    /// the order left on the venue within 5 s.
    pub async fn cancel(&mut self) -> String {
        if self.refused.is_some() {
            return "rejected".into();
        }
        if let Err(e) = self.s.broker.cancel_order("", &self.key).await {
            println!("{} cancel: {e}", self.s.word);
        }
        let mut end = String::new();
        for _ in 0..60 {
            if let Ok(s) = self.s.broker.order_status("", &self.key).await {
                end = s.state;
                if ["canceled", "rejected", "filled", "terminal_partial"].contains(&end.as_str()) {
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        for _ in 0..5 {
            if !self.s.venue.still_open(&self.key).await {
                self.open = false;
                return end;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        panic!("{} still open on the venue after its cancel", self.key);
    }
}

impl<V: Venue> Drop for Placed<'_, V> {
    fn drop(&mut self) {
        if self.open {
            let (broker, key) = (self.s.broker.clone(), self.key.clone());
            tokio::task::block_in_place(|| {
                tokio::runtime::Handle::current().block_on(async move {
                    if let Err(e) = broker.cancel_order("", &key).await {
                        eprintln!("drop guard: cancelling {key}: {e}");
                    }
                });
            });
        }
    }
}

/// Every order kind, TIF and constraint word `m` declares per class, plus
/// `notional`, `fractional` and `short` where declared, in their serde words.
#[must_use]
pub fn declared(m: &CapabilityMatrix) -> Vec<(&'static str, &'static str)> {
    let mut out = Vec::new();
    for class in InstrumentClass::ORDERABLE {
        let c = class.wire();
        let o = &m.get(class).orders;
        out.extend(o.kinds.iter().map(|w| (c, w.wire())));
        out.extend(o.tifs.iter().map(|w| (c, w.wire())));
        out.extend(o.constraints.iter().map(|w| (c, w.wire())));
        for (word, on) in [
            ("notional", o.notional),
            ("fractional", o.fractional),
            ("short", o.short == Tri::Yes),
        ] {
            if on {
                out.push((c, word));
            }
        }
    }
    out
}

/// The tests this test binary holds, as libtest lists them.
#[must_use]
pub fn listed() -> Vec<String> {
    let exe = std::env::current_exe().expect("the test binary");
    let out = std::process::Command::new(exe)
        .args(["--list", "--format", "terse"])
        .output()
        .expect("the test binary lists its tests");
    String::from_utf8(out.stdout)
        .expect("utf-8")
        .lines()
        .filter_map(|line| line.strip_suffix(": test").map(str::to_string))
        .collect()
}

/// Each word [`declared`] by `m` whose test is not in [`listed`], as
/// `<class> <word> (<test>)`. A word's test is `<class>_<word>` unless
/// `named` maps `(class, word)` to another.
#[must_use]
pub fn untested(m: &CapabilityMatrix, named: &[(&str, &str, &str)]) -> Vec<String> {
    let tests = listed();
    declared(m)
        .into_iter()
        .filter_map(|(class, word)| {
            let test = named
                .iter()
                .find(|(c, w, _)| *c == class && *w == word)
                .map_or_else(|| format!("{class}_{word}"), |(_, _, t)| (*t).to_string());
            (!tests.contains(&test)).then(|| format!("{class} {word} ({test})"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use taji_brokerage::{AssetCapability, ConstraintWord, OrderCoverage, OrderWord, TifWord};

    #[test]
    fn the_words_are_their_serde_words() {
        for w in OrderWord::ALL {
            assert_eq!(serde_json::json!(w), w.wire());
        }
        for w in TifWord::ALL {
            assert_eq!(serde_json::json!(w), w.wire());
        }
        for w in ConstraintWord::ALL {
            assert_eq!(serde_json::json!(w), w.wire());
        }
    }

    #[test]
    fn declared_lists_each_class_s_words() {
        let m = CapabilityMatrix {
            crypto: AssetCapability {
                orders: OrderCoverage {
                    kinds: vec![OrderWord::Limit],
                    tifs: vec![TifWord::Ioc],
                    constraints: vec![ConstraintWord::AllOrNone],
                    notional: true,
                    short: Tri::No,
                    ..OrderCoverage::default()
                },
                ..AssetCapability::default()
            },
            ..CapabilityMatrix::default()
        };
        assert_eq!(
            declared(&m),
            [
                ("crypto", "limit"),
                ("crypto", "ioc"),
                ("crypto", "all_or_none"),
                ("crypto", "notional"),
            ]
        );
    }

    /// A venue that answers a place under its own id and records every id
    /// it is asked about.
    struct OwnIds(std::sync::Mutex<Vec<String>>);

    type Fut<'a, T> = std::pin::Pin<
        Box<dyn Future<Output = Result<T, taji_brokerage::BrokerageError>> + Send + 'a>,
    >;

    fn snap(id: &str, state: &str) -> taji_brokerage::OrderSnapshot {
        taji_brokerage::OrderSnapshot {
            order_id: id.into(),
            native_id: Some(id.into()),
            ref_id: None,
            state: state.into(),
            cancelable: state == "working",
            legs: Vec::new(),
            asked: None,
            why: None,
        }
    }

    impl ExecutionOps for OwnIds {
        fn broker_id(&self) -> &'static str {
            "own-ids"
        }
        fn capabilities(&self) -> CapabilityMatrix {
            CapabilityMatrix::default()
        }
        fn expected_ref(&self, _: &OrderIntent) -> Option<String> {
            None
        }
        fn place_order(&self, _: &str, _: &OrderIntent) -> Fut<'_, taji_brokerage::OrderSnapshot> {
            Box::pin(async { Ok(snap("V-1", "working")) })
        }
        fn order_status(&self, _: &str, id: &str) -> Fut<'_, taji_brokerage::OrderSnapshot> {
            self.0.lock().unwrap().push(id.to_string());
            let state = if id == "V-1" { "canceled" } else { "unread" };
            let answer = snap(id, state);
            Box::pin(async move { Ok(answer) })
        }
        fn orders_since(
            &self,
            _: &str,
            _: &str,
            _: jiff::Timestamp,
        ) -> Fut<'_, Vec<taji_brokerage::OrderSnapshot>> {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn positions(&self, _: &str, _: &str) -> Fut<'_, Vec<taji_brokerage::InstrumentPosition>> {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn cancel_order(&self, _: &str, id: &str) -> Fut<'_, ()> {
            self.0.lock().unwrap().push(id.to_string());
            Box::pin(async { Ok(()) })
        }
    }

    struct Quiet;

    impl Venue for Quiet {
        fn provider() -> &'static str {
            "own-ids"
        }
        fn code_of(why: &str) -> String {
            why.into()
        }
        async fn still_open(&self, _: &str) -> bool {
            false
        }
    }

    /// A venue that keys its orders by its own id is
    /// read and cancelled under the id its place answered.
    #[test]
    fn a_placed_order_is_read_and_cancelled_under_the_venue_s_id() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_time()
            .build()
            .unwrap();
        let broker = Arc::new(OwnIds(std::sync::Mutex::default()));
        runtime.block_on(async {
            let s = Session::open(Quiet, broker.clone(), "acct", "equity", "limit").await;
            let kind = serde_json::json!({"Order": {"instrument": {"Equity": {"symbol": "AAPL"}},
                "side": "Buy", "qty": "1", "entry": {"Limit": "50"}, "tif": "Day"}});
            let mut placed = s.place(kind, Basis::Last(100.0)).await;
            assert_eq!(placed.key, "V-1");
            assert_eq!(placed.answer().await.as_deref(), Ok("canceled"));
            assert_eq!(placed.cancel().await, "canceled");
        });
        assert!(
            broker.0.lock().unwrap().iter().all(|id| id == "V-1"),
            "{:?}",
            broker.0.lock().unwrap()
        );
    }

    #[test]
    #[should_panic(expected = "within 30 %")]
    fn guard_refuses_a_price_near_its_basis() {
        guard(&serde_json::json!({"Limit": "90"}), Basis::Last(100.0));
    }
}
