//! SSGA's live suite (the contract: `taji-live`'s header): `cargo test -p ssga
//! --test live -- --ignored --test-threads=1`. Public, no key; one GET of the
//! real SPY file through [`Ssga`] itself. A run that cannot reach
//! `www.ssga.com` prints SKIP.

use std::sync::Arc;
use std::time::Duration;

use jiff::civil::Weekday;
use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};
use taji_plugin::vendor::{Source, Unit};
use taji_trading::hub::Hub;
use taji_trading::hub::fake;

use ssga::source::Ssga;

/// Whether `www.ssga.com` answers a TCP open, else the test's SKIP line.
async fn reached(word: &str) -> bool {
    let open = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::TcpStream::connect((ssga::HOST, 443)),
    )
    .await;
    let up = matches!(open, Ok(Ok(_)));
    if !up {
        taji_live::cell("ssga", "index", word, "SKIP www.ssga.com unreachable");
    }
    up
}

/// The weekday `days` weekdays before `from`, holidays not counted.
fn weekdays_before(from: jiff::civil::Date, days: usize) -> jiff::civil::Date {
    let mut day = from;
    let mut left = days;
    while left > 0 {
        day = day.yesterday().expect("a date");
        if !matches!(day.weekday(), Weekday::Saturday | Weekday::Sunday) {
            left -= 1;
        }
    }
    day
}

/// The file's holdings: members in count, weights summing to the fund's,
/// a fresh "As of" day, `BRK.B` as the plugin writes it, and no cash,
/// note or contingent-value row.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "reads www.ssga.com"]
async fn constituents() {
    if !reached("constituents").await {
        return;
    }
    let (_tmp, store) = fake::store();
    let hub = Hub::sourced(
        Vec::new(),
        vec![Arc::new(Ssga::new())],
        tokio::runtime::Handle::current(),
        store,
    );
    let ask = Unit {
        product: DataProduct::Constituents,
        class: InstrumentClass::Index,
        asked: Some("index:$SPX".parse().expect("a subject")),
        from: None,
        to: None,
        limit: None,
        words: Default::default(),
        refresh: false,
    };
    let raw = Ssga::new()
        .raw_read(&fake::cx(&hub, ssga::provider()), &ask)
        .await
        .expect("a raw read")
        .unwrap_or_else(|e| {
            taji_live::cell("ssga", "index", "constituents", "REFUSED vendor");
            panic!("constituents: {e}")
        });
    let [page] = raw.pages.as_slice() else {
        panic!("one page: {}", raw.pages.len());
    };
    let held = ssga::holdings(page).expect("a parse with no error");

    let n = held.members.len();
    assert!((495..=510).contains(&n), "{n} members");
    let total: rust_decimal::Decimal = held.members.iter().map(|m| m.weight).sum();
    assert!(
        (rust_decimal::Decimal::new(995, 1)..=rust_decimal::Decimal::new(1005, 1)).contains(&total),
        "weights sum to {total}"
    );

    let as_of = jiff::Timestamp::from_second(held.as_of)
        .expect("a timestamp")
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .date();
    let today = (taji_plugin::clock::now().in_tz("America/New_York"))
        .expect("Eastern time")
        .date();
    let oldest = weekdays_before(today, 5);
    assert!(
        (oldest..=today).contains(&as_of),
        "as of {as_of}, today {today}"
    );

    assert!(
        held.members.iter().any(|m| m.symbol == "BRK.B"),
        "BRK.B among the members"
    );
    let stray: Vec<_> = (held.members.iter())
        .filter(|m| !m.symbol.starts_with(|c: char| c.is_ascii_alphabetic()))
        .map(|m| &m.symbol)
        .collect();
    assert!(stray.is_empty(), "cash, note or CVR rows kept: {stray:?}");
    taji_live::cell("ssga", "index", "constituents", "PASS");
}
