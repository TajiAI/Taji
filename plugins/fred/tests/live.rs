//! FRED's live suite (the contract: `taji-live`'s header), against the user's
//! own key: `cargo test -p taji-fred --test live -- --ignored
//! --test-threads=1 [filter]`. Without `FRED_API_KEY` a test prints
//! SKIP. Reads only; `check` sends a made-up key and needs none.

use chrono::NaiveDate;
use taji_brokerage::egress::{Egress, Grant};
use taji_fred::{BASE_URL, Client, FredError};
use zeroize::Zeroizing;

fn day(s: &str) -> NaiveDate {
    s.parse().unwrap()
}

/// A client over `key`, admitted toward FRED's host as the kernel admits a
/// linked one.
fn over(key: String) -> Client {
    let login = Egress::new().admit(Grant {
        plugin: "fred",
        record: "fred",
        identity: &["key"],
        fields: vec![("key", Zeroizing::new(key))],
        hosts: &["api.stlouisfed.org"],
        reveal: &[],
    });
    Client::new(login, BASE_URL)
}

fn client(word: &str) -> Option<Client> {
    let key = taji_live::env::secret("FRED_API_KEY");
    if key.is_none() {
        taji_live::cell("fred", "economic", word, "SKIP no FRED_API_KEY");
    }
    key.map(over)
}

/// `got`'s value, else its `REFUSED` CELL line and a panic.
fn answered<T>(word: &str, got: Result<T, FredError>) -> T {
    got.unwrap_or_else(|e| {
        let code = match &e {
            FredError::Refused(_) => "refused",
            FredError::RateLimited { .. } => "rate_limited",
            FredError::Unreachable(_) => "unreachable",
            FredError::Decode(_) => "decode",
        };
        taji_live::cell("fred", "economic", word, &format!("REFUSED {code}"));
        panic!("{word}: {e}")
    })
}

#[tokio::test]
#[ignore = "needs FRED_API_KEY"]
async fn release_dates() {
    let Some(fred) = client("release_dates") else {
        return;
    };
    let got = answered(
        "release_dates",
        fred.release_dates(day("2026-10-26"), day("2026-11-01"))
            .await,
    );
    assert!(
        !got.is_empty() && got.iter().all(|r| !r.release_name.is_empty()),
        "{got:?}"
    );
    taji_live::cell("fred", "economic", "release_dates", "PASS");
}

#[tokio::test]
#[ignore = "needs FRED_API_KEY"]
async fn vintages() {
    let Some(fred) = client("vintages") else {
        return;
    };
    let (v13, v14) = (day("2026-10-13"), day("2026-10-14"));
    let got = answered(
        "vintages",
        fred.vintages("CPIAUCSL", &[v13, v14], day("2026-06-01"))
            .await,
    );
    assert!(
        got.values()
            .any(|m| m.get(&v14).is_some_and(Option::is_some)),
        "{got:?}"
    );
    taji_live::cell("fred", "economic", "vintages", "PASS");
}

#[tokio::test]
#[ignore = "reaches FRED, needs no key"]
async fn check() {
    let fred = over("abcdefghijklmnopqrstuvwxyzabcdef".into());
    match fred.check().await {
        Err(FredError::Refused(why)) => assert!(why.contains("not registered"), "{why}"),
        other => panic!("expected Refused, got {other:?}"),
    }
    taji_live::cell("fred", "economic", "check", "PASS");
}
