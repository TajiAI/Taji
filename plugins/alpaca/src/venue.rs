//! Alpaca as an order venue: its facts, its arm, and the helpers the arm binds
//! through.

use std::sync::Arc;

use rust_decimal::Decimal;
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::egress::Login;
use taji_plugin::vendor::brokerage::traits::VenueReads;
use taji_plugin::vendor::brokerage::{BrokerageError, InstrumentClass};
use taji_plugin::vendor::venue::{Owns, assert_broker_id};
use taji_plugin::vendor::{
    Bind, BindError, Bound, Env, Fee, Levy, LinkFacts, LinkMethod, VendorError, VenueArm,
    VenueFacts,
};
use tokio::sync::broadcast;

use crate::exec::AlpacaEquityBroker;
use crate::exec::http::AlpacaHttpClient;
use crate::ratelimit::RateLimits;
use crate::{LIVE_TRADING_URL, PAPER_TRADING_URL, WARM_EVERY};

/// REST-only client, so a total timeout is correct. Matches every Alpaca
/// construction site in the substrate.
pub const HTTP_TIMEOUT_SECS: u64 = 30;

/// A SUBSTRING check on `paper-api`, not equality against [`PAPER_TRADING_URL`]:
/// what it must catch is a client that ended up pointed somewhere else —
/// `api.alpaca.markets`, `broker-api.alpaca.markets`, a localhost proxy, an
/// empty string. Every one of those fails the substring.
pub fn assert_paper_base_url(url: &str) -> Result<(), VendorError> {
    if !url.contains("paper-api") {
        return Err(VendorError::PaperPin(format!(
            "the alpaca-paper arm's order base URL {url:?} does not contain 'paper-api'. This \
             arm places orders ONLY against paper-api.alpaca.markets (fail-closed -- never a \
             live endpoint)."
        )));
    }
    Ok(())
}

/// Host EQUALITY, not a substring: `api.alpaca.markets` is a suffix of
/// `paper-api.alpaca.markets` and `broker-api.alpaca.markets`, so only the
/// parsed host pins the live arm, and a `paper-api` anywhere refuses as well.
pub fn assert_live_base_url(url: &str) -> Result<(), VendorError> {
    let host = url
        .strip_prefix("https://")
        .map(|rest| rest.split(['/', ':', '?', '#']).next().unwrap_or_default());
    if host != Some("api.alpaca.markets") || url.contains("paper-api") {
        return Err(VendorError::LivePin(format!(
            "the alpaca-live arm's order base URL {url:?} is not https://api.alpaca.markets. \
             This arm places orders ONLY against api.alpaca.markets (fail-closed)."
        )));
    }
    Ok(())
}

/// The Alpaca trading host a key of `env` answers on: paper and live keys are
/// separate pairs, and neither host takes the other's.
pub fn trading_url(env: Env) -> &'static str {
    match env {
        Env::Paper => PAPER_TRADING_URL,
        Env::Live => LIVE_TRADING_URL,
    }
}

/// [`trading_url`]'s host, the one a login of `env` is granted beside the
/// data hosts.
pub fn trading_host(env: Env) -> &'static str {
    let url = trading_url(env);
    url.split_once("://").map_or(url, |(_, host)| host)
}

/// The venue's own number for the account `login` reaches, off the trading
/// host at `base` ([`trading_url`]). A key the host refuses is `Auth`.
pub async fn account_number(
    login: &Login,
    base: &str,
    limits: Arc<RateLimits>,
) -> Result<String, BrokerageError> {
    let http = AlpacaHttpClient::new(base.to_string(), login.clone(), HTTP_TIMEOUT_SECS, limits)?;
    Ok(http.get_account().await?.account_number)
}

/// The account an Alpaca key pair reaches, refused unless it is the one the row
/// names. One key pair reaches one account, so this is an equality rather than
/// a search — and a read that did not land refuses too: a row bound to an
/// account nothing confirmed is exactly what the hash exists to prevent.
async fn reaches(login: &Login, env: Env, owns: Owns<'_>, tail: &str) -> Result<(), VendorError> {
    let number = account_number(login, trading_url(env), crate::ratelimit::limits(login))
        .await
        .map_err(|e| VendorError::Config(format!("the venue did not name account {tail}: {e}")))?;
    if !owns(&number) {
        return Err(VendorError::Config(format!(
            "account {tail} is not the key's"
        )));
    }
    Ok(())
}

/// Alpaca's facts. Paper is the venue's own record; live is `alpaca-live`,
/// with no fallback to paper.
pub static FACTS: VenueFacts = VenueFacts {
    name: "Alpaca",
    handle: "alpaca",
    records: &[(Env::Paper, "alpaca"), (Env::Live, "alpaca-live")],
    fee,
    // The schedule passes the SEC fee through on equity and option sells (README § Fees).
    levies: &[Levy::Sec31],
    declared: || {
        (
            vec![crate::exec::broker::alpaca_capabilities()],
            vec![crate::exec::broker::alpaca_protection()],
        )
    },
    env_pair: Some(("ALPACA_API_KEY", "ALPACA_API_SECRET")),
    link: Some(&LINK),
    offer: Some(&crate::offer::VENUE_OFFER),
    ..VenueFacts::NONE
};

static LINK: LinkFacts = LinkFacts {
    plans: true,
    ..LinkFacts::of(LinkMethod::Key)
};

fn fee(class: InstrumentClass) -> Option<Fee> {
    let zero = Decimal::ZERO;
    match class {
        // $0 commission on US-listed equities through the trading API.
        InstrumentClass::Equity => Some(Fee {
            per_order: zero,
            per_share: zero,
            per_contract: zero,
            per_micro: None,
            source: FEES,
            as_of: "2026-09-17",
        }),
        // $0.50 per index-option contract, $0 for equity options; one Option
        // row, so the higher fee stands.
        InstrumentClass::Option => Some(Fee {
            per_order: zero,
            per_share: zero,
            per_contract: Decimal::new(50, 2),
            per_micro: None,
            source: FEES,
            as_of: "2026-09-17",
        }),
        _ => None,
    }
}

const FEES: &str = "files.alpaca.markets/disclosures/library/BrokFeeSched.pdf";

/// Alpaca's arm, paper and live.
pub struct Arm;

#[taji_plugin::async_trait]
impl VenueArm for Arm {
    fn id(&self) -> &'static str {
        crate::ID
    }

    fn facts(&self) -> &'static VenueFacts {
        &FACTS
    }

    /// The arm keeps its own warm through [`Cx::keep_arm_warm`] (off the
    /// provider's data gate) and its own `trade_updates` task on `cx.spawn`.
    async fn bind(&self, cx: &Cx, row: Bind<'_>) -> Result<Bound, BindError> {
        match row.env {
            Env::Paper => paper_arm(cx, row.login, row.account, row.owns, row.tail).await,
            Env::Live => live_arm(cx, row.login, row.account, row.owns, row.tail).await,
        }
        .map_err(BindError::from)
    }

    /// The trading host of `env`.
    fn hosts(&self, env: Env) -> Vec<String> {
        vec![trading_host(env).to_owned()]
    }
}

/// The alpaca-paper arm.
///
/// The pair is the row's `login`, sent only as its markers: what comes back is
/// an `Arc<dyn ExecutionOps>` whose client holds that login, and a CLONE of
/// the same client for the reads that are not order flow — the account's
/// money and the venue clock, which stadium's `ExecutionOps` does not carry
/// and must not grow for us.
async fn paper_arm(
    cx: &Cx,
    login: Login,
    account: &str,
    owns: Owns<'_>,
    tail: &str,
) -> Result<Bound, VendorError> {
    // Once on the literal, before any client exists.
    assert_paper_base_url(PAPER_TRADING_URL)?;
    reaches(&login, Env::Paper, owns, tail).await?;
    let http = AlpacaHttpClient::new(
        PAPER_TRADING_URL.to_string(),
        login.clone(),
        HTTP_TIMEOUT_SECS,
        crate::ratelimit::limits(&login),
    )
    .map_err(|_| VendorError::ClientBuild)?;
    // And again on what was actually built.
    assert_paper_base_url(http.base_url())?;
    let reads = Arc::new(http.clone()) as Arc<dyn VenueReads>;
    let broker = Arc::new(AlpacaEquityBroker::new(http, account.to_string()));
    assert_broker_id(broker.as_ref(), crate::venue().broker_id())?;
    cx.keep_arm_warm(
        &broker,
        WARM_EVERY,
        |b| async move { b.http().warm().await },
    );
    let wake = trade_updates(cx, PAPER_TRADING_URL, login.clone(), account);
    Ok(Bound {
        arm: (broker, reads, Some(wake)),
        login: login.id().to_string(),
    })
}

/// The alpaca-live arm: [`paper_arm`] on the live endpoint, its login
/// off the `alpaca-live` record, which has no `.env` fallback.
async fn live_arm(
    cx: &Cx,
    login: Login,
    account: &str,
    owns: Owns<'_>,
    tail: &str,
) -> Result<Bound, VendorError> {
    assert_live_base_url(LIVE_TRADING_URL)?;
    reaches(&login, Env::Live, owns, tail).await?;
    let http = AlpacaHttpClient::new(
        LIVE_TRADING_URL.to_string(),
        login.clone(),
        HTTP_TIMEOUT_SECS,
        crate::ratelimit::limits(&login),
    )
    .map_err(|_| VendorError::ClientBuild)?;
    assert_live_base_url(http.base_url())?;
    let reads = Arc::new(http.clone()) as Arc<dyn VenueReads>;
    let broker = Arc::new(AlpacaEquityBroker::new(http, account.to_string()));
    assert_broker_id(broker.as_ref(), crate::venue().broker_id())?;
    cx.keep_arm_warm(
        &broker,
        WARM_EVERY,
        |b| async move { b.http().warm().await },
    );
    let wake = trade_updates(cx, LIVE_TRADING_URL, login.clone(), account);
    Ok(Bound {
        arm: (broker, reads, Some(wake)),
        login: login.id().to_string(),
    })
}

/// The account's `trade_updates` stream on `base`'s host. A frame or a connect
/// journals nothing: it only wakes the reconcile pass.
fn trade_updates(cx: &Cx, base: &str, login: Login, account: &str) -> broadcast::Receiver<()> {
    let (events, mut heard) = broadcast::channel(64);
    let (tx, rx) = broadcast::channel(64);
    let run = crate::exec::ws::run_trade_updates(
        format!("{}/stream", base.replacen("https://", "wss://", 1)),
        login,
        account.to_string(),
        events,
        tx.clone(),
    );
    // A relink boots a new root; the old socket goes when its reconcile driver does.
    cx.spawn(async move {
        let forward = async {
            while !matches!(heard.recv().await, Err(broadcast::error::RecvError::Closed)) {
                let _ = tx.send(());
            }
        };
        tokio::select! {
            () = run => {}
            () = forward => {}
            () = tx.closed() => {}
        }
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_paper_assert_refuses_every_non_paper_host() {
        for url in [
            "https://api.alpaca.markets",
            "https://broker-api.alpaca.markets",
            "http://localhost:8080",
            "",
        ] {
            assert!(assert_paper_base_url(url).is_err(), "{url} was accepted");
        }
        assert!(assert_paper_base_url(PAPER_TRADING_URL).is_ok());
    }

    #[test]
    fn the_live_assert_refuses_every_non_live_host() {
        for url in [
            "https://paper-api.alpaca.markets",
            "https://broker-api.alpaca.markets",
            "http://localhost:8080",
            "http://api.alpaca.markets",
            "https://api.alpaca.markets.evil.example",
            "https://api.alpaca.markets/paper-api",
            "",
        ] {
            assert!(assert_live_base_url(url).is_err(), "{url} was accepted");
        }
        assert!(assert_live_base_url(LIVE_TRADING_URL).is_ok());
    }
}
