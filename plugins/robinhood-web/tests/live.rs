//! Robinhood web's market-data reads against the person's own sign-in (the
//! contract: `taji-live`'s header): `TAJI_LIVE_SIGNIN=1 cargo test -p
//! taji-robinhood-web --test live -- --ignored --test-threads=1 [filter]`.
//! Under the flag the first test runs `taji-link robinhood-web`'s capture
//! (`agent/src/mcp/robinhood.ts`, on `bun`): the person signs in to Robinhood
//! in the Chrome window it opens, and the pair it captures is held in memory
//! only, never in a file, the refresh token the grant rotates included.
//! Without the flag a test prints SKIP. Reads only, none under an account,
//! order or position path.

use std::process::{Command, Stdio};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use taji_brokerage::egress::{Egress, Grant};
use taji_brokerage::{HistoricalData, Subject};
use taji_live::env::Held;
use taji_plugin::vendor::captured::{DEVICE_TOKEN, REFRESH_TOKEN};
use taji_plugin::vendor::types::Timeframe;
use taji_robinhood_web::client::{HOSTS, WebClient};
use taji_robinhood_web::{Feed, RhWebStream, Tick};
use zeroize::Zeroizing;

const PROVIDER: &str = "robinhood-web";

/// How long a quote may take on an open market.
const QUOTE_WAIT: Duration = Duration::from_secs(20);

static HELD: OnceLock<Option<Arc<Held>>> = OnceLock::new();

/// `None`, nothing dialled, without `TAJI_LIVE_SIGNIN=1` or after a failed
/// capture.
fn stream() -> Option<RhWebStream> {
    let held = HELD
        .get_or_init(|| taji_live::env::signed_in(capture))
        .clone()?;
    let login = Egress::keeping(held.clone()).admit(Grant {
        plugin: PROVIDER,
        record: PROVIDER,
        identity: &[DEVICE_TOKEN, REFRESH_TOKEN],
        fields: held.fields(),
        hosts: HOSTS,
        reveal: &[],
    });
    let client = WebClient::new(login).expect("a client");
    Some(RhWebStream::new(Arc::new(client)))
}

/// `robinhoodPair`, the capture `taji-link robinhood-web` runs, its notice on
/// stderr and the pair read off its stdout pipe: `key` the refresh token,
/// `secret` the device token.
async fn capture() -> Result<Vec<(&'static str, Zeroizing<String>)>, String> {
    let module = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../agent/src/mcp/robinhood.ts"
    );
    let script = format!(
        "const {{ robinhoodPair }} = await import({module:?});\n\
         process.stdout.write(JSON.stringify(await robinhoodPair(console.error)));"
    );
    let out = Command::new("bun")
        .args(["-e", &script])
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("bun did not start ({})", e.kind()))?;
    if !out.status.success() {
        return Err(format!("the capture ended ({})", out.status));
    }
    let stdout = Zeroizing::new(out.stdout);
    let pair: serde_json::Value =
        serde_json::from_slice(&stdout).map_err(|_| "the capture answered no pair".to_owned())?;
    let field = |name| Zeroizing::new(pair[name].as_str().unwrap_or_default().to_owned());
    Ok(vec![
        (DEVICE_TOKEN, field("secret")),
        (REFRESH_TOKEN, field("key")),
    ])
}

#[tokio::test]
#[ignore = "needs the captured Robinhood web sign-in"]
async fn equity_bars() {
    let Some(stream) = stream() else {
        taji_live::cell(PROVIDER, "equity", "bars", "SKIP no_credentials");
        return;
    };
    let subject: Subject = "equity:AAPL".parse().expect("a subject");
    let end = jiff::Timestamp::now().as_second();
    let rows = stream
        .get_bars(&subject, Timeframe::Daily, end - 10 * 86_400, end)
        .await
        .unwrap_or_else(|e| panic!("AAPL daily: {e}"));
    stream.end("test done");
    assert!(!rows.is_empty(), "AAPL daily: no bars");
    taji_live::cell(PROVIDER, "equity", "bars", "PASS");
}

/// Quotes are silent while the market is closed: a SKIP then, a failure in
/// the regular session.
#[tokio::test]
#[ignore = "needs the captured Robinhood web sign-in"]
async fn equity_quotes() {
    let Some(stream) = stream() else {
        taji_live::cell(PROVIDER, "equity", "quotes", "SKIP no_credentials");
        return;
    };
    let subject: Subject = "equity:AAPL".parse().expect("a subject");
    let mut rx = stream
        .subscribe_ticks(Feed::Quotes, &subject)
        .await
        .unwrap_or_else(|e| panic!("AAPL quotes: {e}"));
    let first = tokio::time::timeout(QUOTE_WAIT, rx.recv()).await;
    stream.end("test done");
    match first {
        Ok(Ok(Tick::Rows(rows))) => {
            assert!(!rows.is_empty(), "AAPL quotes: an empty frame");
            taji_live::cell(PROVIDER, "equity", "quotes", "PASS");
        }
        Ok(other) => panic!("AAPL quotes: {other:?}"),
        Err(_) if taji_live::rth() => panic!("AAPL quotes: none in {QUOTE_WAIT:?} in RTH"),
        Err(_) => taji_live::cell(PROVIDER, "equity", "quotes", "SKIP closed"),
    }
}
