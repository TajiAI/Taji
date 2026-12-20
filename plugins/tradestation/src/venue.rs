//! TradeStation as an order venue: its facts and fees, and the client its token mints and account listings ride.

use std::sync::Arc;

use rust_decimal::Decimal;
use taji_plugin::Cx;
use taji_plugin::vendor::LinkRefusal;
use taji_plugin::vendor::brokerage::InstrumentClass;
use taji_plugin::vendor::brokerage::egress::Login;
use taji_plugin::vendor::brokerage::traits::{ExecutionOps, VenueReads};
use taji_plugin::vendor::venue::{Owns, assert_broker_id, declaration};
use taji_plugin::vendor::{
    Admission, Bind, BindError, Bound, Env, Fee, LinkFacts, LinkMethod, Listed, VendorError,
    VenueArm, VenueFacts,
};
use tokio::sync::broadcast;

use crate::TsError;
use crate::brokerage_stream::{self as ts_stream, SnapshotPhase, StreamUpdate};
use crate::http::{TsClient, WARM_EVERY};
use crate::reconnect::{Action, ReconnectPolicy, Reconnector};
use crate::source::TS_CALLER;

/// A token mint or a bound row's account listing that has not answered in 10 s will not:
/// the mint's own retry budget is 3 s, and the order path's tightest operation
/// budget (`PLACE_PHASE_BUDGET`) is 4 s. Streams are not on this client.
const REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// The process's one client for TradeStation token mints and a bound row's
/// account listings: one config for every sign-in, so one pool. It follows no
/// redirect: a 307 or 308 would send the mint's form again.
///
/// # Errors
/// `ClientBuild` where the client cannot be built.
pub fn http() -> Result<reqwest::Client, VendorError> {
    static HTTP: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    if let Some(http) = HTTP.get() {
        return Ok(http.clone());
    }
    let http = reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| VendorError::ClientBuild)?;
    Ok(HTTP.get_or_init(|| http).clone())
}

/// TradeStation's facts: one sign-in serves both hosts, so one record.
pub static FACTS: VenueFacts = VenueFacts {
    name: "TradeStation",
    handle: "tradestation",
    records: &[(Env::Paper, "tradestation"), (Env::Live, "tradestation")],
    fee,
    // The adapters `arm` constructs: futures alone on a
    // `futures` account, equity and options on every other.
    declared: || {
        (
            vec![
                crate::equity_broker::ts_equity_capabilities(),
                crate::options_broker::ts_options_capabilities(),
                crate::futures_broker::ts_futures_capabilities(),
            ],
            vec![
                crate::equity_broker::ts_equity_protection(),
                crate::options_broker::tradestation_protection(),
                crate::futures_broker::tradestation_protection(),
            ],
        )
    },
    sign_in_hosts: crate::HOSTS,
    link: Some(&LINK),
    offer: Some(&crate::offer::VENUE_OFFER),
    ..VenueFacts::NONE
};

static LINK: LinkFacts = LinkFacts {
    refresh_given: true,
    tier_by_class: true,
    ..LinkFacts::of(LinkMethod::Oauth)
};

pub fn fee(class: InstrumentClass) -> Option<Fee> {
    let zero = Decimal::ZERO;
    match class {
        // $0 on equities at every volume tier. Options are a tier-dependent
        // RANGE on the same page, which is not one figure.
        InstrumentClass::Equity => Some(Fee {
            per_order: zero,
            per_share: zero,
            per_contract: zero,
            per_micro: None,
            source: FEES,
            as_of: "2026-09-21",
        }),
        // The 0–500 contracts/month tier every new account pays, commission only.
        InstrumentClass::Future => Some(Fee {
            per_order: zero,
            per_share: zero,
            per_contract: Decimal::new(175, 2),
            per_micro: Some(Decimal::new(50, 2)),
            source: FEES,
            as_of: "2026-10-06",
        }),
        _ => None,
    }
}

pub const FEES: &str = "tradestation.com/pricing/";

/// The TradeStation host a row of `env` trades on — the only mapping. There is
/// no `sim` env word: the practice account IS the paper env.
fn ts_env(env: Env) -> crate::Env {
    match env {
        Env::Paper => crate::Env::Sim,
        Env::Live => crate::Env::Live,
    }
}

/// The API host a row of `env` trades on.
fn ts_base(env: Env) -> &'static str {
    match ts_env(env) {
        crate::Env::Sim => crate::SIM_API_BASE,
        crate::Env::Live => crate::API_BASE,
    }
}

/// The account listing on the host a row of `env` trades on.
pub fn ts_accounts_url(env: Env) -> String {
    format!("{}/v3/brokerage/accounts", ts_base(env))
}

/// The pin, spelled apart from [`ts_env`] so a wrong mapping or a constructor
/// that ignores it fails here: a paper row reaches only the SIM host, a live
/// row only the live one.
fn assert_ts_env(expected: Env, got: &[crate::Env]) -> Result<(), VendorError> {
    let want = match expected {
        Env::Paper => crate::Env::Sim,
        Env::Live => crate::Env::Live,
    };
    if let Some(wrong) = got.iter().find(|g| **g != want) {
        let msg = format!("a tradestation {expected:?} arm holds an adapter on {wrong:?}");
        return Err(match expected {
            Env::Paper => VendorError::PaperPin(msg),
            Env::Live => VendorError::LivePin(msg),
        });
    }
    Ok(())
}

/// The accounts one TradeStation host lists: `(AccountID, lowercased
/// AccountType, AccountDetail.OptionApprovalLevel)` off `GET
/// /v3/brokerage/accounts`, the level `None` where the row carries none. The read IS the validation —
/// a token the venue will not take answers 401/403, the only `invalid_key`.
///
/// One function for two callers: the sign-in lists the
/// accounts it mints rows for, and the arm lists them again to find the number
/// a row's hash names.
///
/// # Errors
/// `invalid_key` when the venue refused the token or listed nothing,
/// `exchange` when the read did not land.
pub async fn tradestation_accounts(
    http: &reqwest::Client,
    url: &str,
    login: &Login,
) -> Result<Listed, LinkRefusal> {
    let bearer = crate::auth::TokenStore::new(login.clone(), http.clone()).bearer();
    let answer = login
        .send(
            http.get(url)
                .header(reqwest::header::AUTHORIZATION, bearer)
                .header("Accept", "application/json"),
        )
        .await
        .map_err(|_| LinkRefusal::Exchange)?;
    let status = answer.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(LinkRefusal::InvalidKey);
    }
    if !status.is_success() {
        return Err(LinkRefusal::Exchange);
    }
    let body: serde_json::Value = answer.json().await.map_err(|_| LinkRefusal::Exchange)?;
    tradestation_listed(&body)
}

/// [`tradestation_accounts`]' rows off the listing's body.
fn tradestation_listed(body: &serde_json::Value) -> Result<Listed, LinkRefusal> {
    let rows: Listed = body
        .get("Accounts")
        .and_then(serde_json::Value::as_array)
        .ok_or(LinkRefusal::InvalidKey)?
        .iter()
        .filter_map(|row| {
            Some((
                row.get("AccountID")?.as_str()?.to_string(),
                row.get("AccountType")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_lowercase(),
                row["AccountDetail"]["OptionApprovalLevel"]
                    .as_i64()
                    .map(|level| level.to_string()),
            ))
        })
        .collect();
    if rows.is_empty() {
        return Err(LinkRefusal::InvalidKey);
    }
    Ok(rows)
}

/// `env`'s host's accounts on a client of the link's budget.
pub(crate) async fn tradestation_link_listing(
    env: Env,
    login: &Login,
) -> Result<Listed, LinkRefusal> {
    let http = reqwest::Client::builder()
        .timeout(crate::link::TS_LINK_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| LinkRefusal::Exchange)?;
    tradestation_accounts(&http, &ts_accounts_url(env), login).await
}

/// The account number a row's hash names, the venue's kind word for it
/// (`futures`, `margin`, …) and its options level, read back off the row's host's own listing over
/// the login's token. The number is never on disk, so this is the only way
/// the arm learns the word `brokerage/accounts/{}/…` takes.
async fn tradestation_number(
    login: &Login,
    env: Env,
    owns: Owns<'_>,
    tail: &str,
) -> Result<(String, String, Option<String>), VendorError> {
    let http = http()?;
    (crate::auth::TokenStore::new(login.clone(), http.clone()))
        .token()
        .await
        .map_err(token_refresh_failed)?;
    let listed = tradestation_accounts(&http, &ts_accounts_url(env), login)
        .await
        .map_err(|word| VendorError::Config(format!("the venue listed no accounts ({word})")))?;
    listed
        .into_iter()
        .find(|(number, ..)| owns(number))
        .ok_or_else(|| VendorError::Config(format!("account {tail} not listed")))
}

/// A sealed sign-in whose token would not mint: the row reads why, the
/// vendor's status included, never "no credential"; one the token endpoint
/// refused is [`VendorError::SignIn`].
fn token_refresh_failed(e: crate::TsError) -> VendorError {
    match e {
        crate::TsError::SignIn(why) => VendorError::SignIn(why),
        e => VendorError::Config(format!("token refresh failed: {e}")),
    }
}

/// TradeStation's arm, SIM and live, on the one sign-in this device stored:
/// its token serves both hosts. A refresh token the venue rotates is sealed
/// into the login and kept by the host's vault, never written here.
pub struct Arm;

#[taji_plugin::async_trait]
impl VenueArm for Arm {
    fn id(&self) -> &'static str {
        crate::ID
    }

    fn facts(&self) -> &'static VenueFacts {
        &FACTS
    }

    /// An arm on the host [`ts_env`] maps the row's env to, the sign-in's data
    /// plan probed on the live host first ([`crate::source::probe_tier`]).
    async fn bind(&self, cx: &Cx, row: Bind<'_>) -> Result<Bound, BindError> {
        assert_ts_env(row.env, &[ts_env(row.env)])?;
        let (number, kind, options_level) =
            tradestation_number(&row.login, row.env, row.owns, row.tail).await?;
        let data = TsClient::new(
            TS_CALLER,
            crate::auth::TokenStore::new(row.login.clone(), http()?),
            crate::auth::limits(&row.login),
        );
        if let Err(e) = crate::source::probe_tier(cx, &data).await {
            log::warn!("tradestation: the data plan probe would not answer: {e}");
        }
        arm(
            cx,
            row.login,
            row.env,
            row.account,
            &number,
            &kind,
            options_level,
        )
        .map_err(BindError::from)
    }

    /// The API host of `env`; the token host and the live host's data are the
    /// source's.
    fn hosts(&self, env: Env) -> Vec<String> {
        let base = ts_base(env);
        vec![
            base.split_once("://")
                .map_or(base, |(_, host)| host)
                .to_owned(),
        ]
    }

    fn admission(&self) -> Admission {
        Admission::OAuth
    }

    /// On a client of the sign-in ceremony's budget ([`crate::link::TS_LINK_TIMEOUT`]):
    /// a link lists here.
    async fn accounts(&self, env: Env, login: &Login) -> Option<Result<Listed, LinkRefusal>> {
        Some(tradestation_link_listing(env, login).await)
    }
}

/// The arm over one sign-in's login, whose token store, budgets and write
/// slot every arm and the hub's clients on it share. The row's id names the
/// journal and the tree; the venue is addressed by `number`, which
/// [`tradestation_number`] just resolved and which is the only word
/// `brokerage/accounts/{}/…` accepts — so one sign-in serves as many arms as
/// it lists accounts.
///
/// A `futures` account places through `TsFuturesBroker` alone; `cash` and
/// `margin` through [`Split`]; any other kind is not armed.
///
/// Split from [`Arm::bind`] so the account the broker is scoped to
/// is observable without a venue round trip.
pub fn arm(
    cx: &Cx,
    login: Login,
    env: Env,
    account: &str,
    number: &str,
    kind: &str,
    options_level: Option<String>,
) -> Result<Bound, VendorError> {
    if !matches!(kind, "cash" | "margin" | "futures") {
        return Err(VendorError::Config(format!(
            "tradestation {kind} accounts are not armed"
        )));
    }
    let host = ts_env(env);
    let slot = login.id().to_string();
    let number = number.to_string();
    let limits = crate::auth::limits(&login);
    let store = crate::auth::TokenStore::new(login, http()?);
    let tokens = || store.clone();
    let wake = brokerage_wakes(
        TsClient::with_http_and_env(
            TS_CALLER,
            host,
            crate::http::shared_http(),
            tokens(),
            limits.clone(),
        ),
        number.clone(),
    );
    let reads = crate::venue_reads::TsVenueReads::new(
        TS_CALLER,
        host,
        tokens(),
        limits.clone(),
        number.clone(),
        account,
    )
    .with_account(kind, options_level);
    // A future group places through the equity broker on the same account.
    let groups = || {
        crate::equity_broker::TsEquityBroker::new(
            TS_CALLER,
            host,
            tokens(),
            limits.clone(),
            number.clone(),
            account,
        )
        .map_err(|_| VendorError::ClientBuild)
    };
    if kind == "futures" {
        let futures = crate::futures_broker::TsFuturesBroker::new(
            TS_CALLER,
            host,
            tokens(),
            limits.clone(),
            number.clone(),
            account,
            groups()?,
        )
        .map_err(|_| VendorError::ClientBuild)?;
        assert_ts_env(env, &[reads.env(), futures.env()])?;
        let futures = Arc::new(futures);
        // Its own tag, not the venue word: the journal says which adapter acked.
        assert_broker_id(futures.as_ref(), "tradestation_futures")?;
        let reads = Arc::new(reads);
        cx.keep_arm_warm(&futures, WARM_EVERY, |f| async move { f.warm().await });
        cx.keep_arm_warm(&reads, WARM_EVERY, |r| async move { r.warm().await });
        return Ok(Bound {
            arm: (futures, reads as Arc<dyn VenueReads>, Some(wake)),
            login: slot,
        });
    }
    let broker = crate::equity_broker::TsEquityBroker::new(
        TS_CALLER,
        host,
        tokens(),
        limits.clone(),
        number.clone(),
        account,
    )
    .map_err(|_| VendorError::ClientBuild)?;
    let options = crate::options_broker::TsOptionsBroker::new(
        TS_CALLER,
        host,
        tokens(),
        limits.clone(),
        number.clone(),
    )
    .map_err(|_| VendorError::ClientBuild)?;
    assert_ts_env(env, &[reads.env(), broker.env(), options.env()])?;
    let (equity, options, reads) = (Arc::new(broker), Arc::new(options), Arc::new(reads));
    let ops = Arc::new(Split {
        equity: equity.clone(),
        options: options.clone(),
    });
    assert_broker_id(ops.as_ref(), crate::venue().broker_id())?;
    cx.keep_arm_warm(&equity, WARM_EVERY, |e| async move { e.warm().await });
    cx.keep_arm_warm(&options, WARM_EVERY, |o| async move { o.warm().await });
    cx.keep_arm_warm(&reads, WARM_EVERY, |r| async move { r.warm().await });
    Ok(Bound {
        arm: (ops, reads as Arc<dyn VenueReads>, Some(wake)),
        login: slot,
    })
}

/// The account's order and position streams on `client`'s host, as
/// Alpaca's `trade_updates` is: a frame journals nothing, it only wakes the
/// reconcile pass. The task ends when the driver drops the receiver, before
/// its first dial if that is already so.
fn brokerage_wakes(client: TsClient, number: String) -> broadcast::Receiver<()> {
    let (tx, rx) = broadcast::channel(64);
    tokio::spawn(async move {
        let accounts = [number.as_str()];
        let streams = async {
            tokio::join!(
                redial(
                    &client,
                    "order",
                    ts_stream::orders_stream_url(&client, &accounts),
                    SnapshotPhase::orders,
                    &tx,
                ),
                redial(
                    &client,
                    "position",
                    ts_stream::positions_stream_url(&client, &accounts),
                    SnapshotPhase::positions,
                    &tx,
                ),
            );
        };
        tokio::select! {
            biased;
            () = tx.closed() => {}
            () = streams => {}
        }
    });
    rx
}

/// One brokerage stream, redialled per `crate::reconnect`; a stop
/// leaves reconcile on its cadence.
async fn redial<T: Wakes>(
    client: &TsClient,
    what: &str,
    url: crate::Result<String>,
    open: fn(reqwest::Response, std::time::Duration) -> SnapshotPhase<T>,
    tx: &broadcast::Sender<()>,
) {
    let url = match url {
        Ok(url) => url,
        Err(e) => {
            log::warn!("the TradeStation {what} stream has no URL: {e}");
            return;
        }
    };
    let mut reconnector = Reconnector::new(ReconnectPolicy::default());
    let why = loop {
        let (proved, err) = match client.get_stream(&url).await {
            Err(e) => (false, Some(e)),
            Ok(resp) => wake_per_frame(open(resp, ts_stream::SUGGESTED_READ_DEADLINE), tx).await,
        };
        match reconnector.on_stream_end(u64::from(proved), err.as_ref()) {
            Action::Stop { reason } => break reason,
            Action::ReconnectNow => {}
            Action::ReconnectAfter {
                delay,
                refresh_token,
            } => {
                if refresh_token {
                    let _ = client.refresh_token().await;
                }
                tokio::time::sleep(delay).await;
            }
        }
    };
    log::warn!("the TradeStation {what} stream stopped; reconcile keeps its cadence: {why}");
}

/// What a stream item states that a reconcile pass reads.
pub trait Wakes {
    /// A position's id and signed quantity; `None` for an order, which
    /// always wakes.
    fn held(&self) -> Option<(&str, Decimal)>;
}

impl Wakes for ts_stream::StreamedOrder {
    fn held(&self) -> Option<(&str, Decimal)> {
        None
    }
}

impl Wakes for ts_stream::StreamedPosition {
    fn held(&self) -> Option<(&str, Decimal)> {
        Some((&self.position_id, self.position.side_quantity))
    }
}

/// One `()` when the snapshot completes and one per order, or per position
/// whose quantity moved, after it, until the response ends: the stream
/// re-sends a whole position on every mark, which changes nothing a pass
/// reads. A heartbeat carries no state and wakes nothing. The flag is whether
/// the connection proved itself: a live item, or a stall or a GoAway after a
/// whole snapshot, because a position stream sends no heartbeat and an idle
/// account stalls every read deadline.
pub async fn wake_per_frame<T: Wakes>(
    phase: SnapshotPhase<T>,
    tx: &broadcast::Sender<()>,
) -> (bool, Option<TsError>) {
    let (snapshot, mut live) = match phase.snapshot().await {
        Ok(phases) => phases,
        Err(e) => return (false, Some(e)),
    };
    let mut held: std::collections::HashMap<String, Decimal> = (snapshot.items().iter())
        .filter_map(|item| item.held().map(|(id, qty)| (id.to_string(), qty)))
        .collect();
    let _ = tx.send(());
    let mut heard = false;
    loop {
        match live.next_batch().await {
            Ok(None) => return (heard, None),
            Err(e) => return (heard || matches!(e, TsError::StreamStalled { .. }), Some(e)),
            Ok(Some(batch)) => {
                for update in batch {
                    let item = match update {
                        StreamUpdate::Item(item) => item,
                        StreamUpdate::Heartbeat(_) => continue,
                        StreamUpdate::GoAway => return (true, None),
                    };
                    heard = true;
                    let moved = item
                        .held()
                        .is_none_or(|(id, qty)| held.insert(id.to_string(), qty) != Some(qty));
                    if moved {
                        let _ = tx.send(());
                    }
                }
            }
        }
    }
}

/// A `cash` or `margin` TradeStation row's two adapters: equity orders,
/// single-leg options and the equity groups on `TsEquityBroker`, spreads on
/// `TsOptionsBroker`. TradeStation keeps futures in their own accounts, so a
/// `futures` row is armed with `TsFuturesBroker` alone and this row trades none.
///
/// Two adapters rather than one because the multi-leg POST carries its own
/// budgets and read-back, measured separately. The SPLIT is by the intent's
/// own `OrderKind`, which is the only thing that says which body an order takes.
///
/// Everything keyed by an ORDER ID goes to the equity adapter, and that is not
/// a default: both spell the same `orderexecution/orders/{id}` and read the
/// same account-scoped `/orders` and `/positions`, so one answer is the
/// account's whole truth and asking each would double every row. So does every
/// preview: `TsEquityBroker` spells the `orderconfirm` body of every kind but a
/// spread. So does a regroup: the groups are the account's, not a leg's.
struct Split {
    equity: Arc<crate::equity_broker::TsEquityBroker>,
    options: Arc<crate::options_broker::TsOptionsBroker>,
}

impl Split {
    /// The adapter an intent's own kind routes to.
    fn of(
        &self,
        intent: &taji_plugin::vendor::brokerage::intent::OrderIntent,
    ) -> &dyn ExecutionOps {
        use taji_plugin::vendor::brokerage::InstrumentClass;
        use taji_plugin::vendor::brokerage::intent::OrderKind;
        match (&intent.kind, intent.kind.class()) {
            (OrderKind::Spread { .. }, InstrumentClass::Option) => &*self.options,
            _ => &*self.equity,
        }
    }
}

impl ExecutionOps for Split {
    fn broker_id(&self) -> &'static str {
        self.equity.broker_id()
    }

    fn capabilities(&self) -> taji_plugin::vendor::brokerage::capabilities::CapabilityMatrix {
        let mut matrix = declaration(&FACTS).0;
        matrix.future.trade = false;
        matrix.future_option.trade = false;
        matrix
    }

    fn protection(&self) -> taji_plugin::vendor::brokerage::capabilities::ProtectionMatrix {
        declaration(&FACTS).1
    }

    fn expected_ref(
        &self,
        intent: &taji_plugin::vendor::brokerage::intent::OrderIntent,
    ) -> Option<String> {
        self.of(intent).expected_ref(intent)
    }

    fn place_order<'a>(
        &'a self,
        token: &str,
        intent: &taji_plugin::vendor::brokerage::intent::OrderIntent,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<
                        taji_plugin::vendor::brokerage::execution::OrderSnapshot,
                        taji_plugin::vendor::brokerage::error::BrokerageError,
                    >,
                > + Send
                + 'a,
        >,
    > {
        self.of(intent).place_order(token, intent)
    }

    fn order_status<'a>(
        &'a self,
        token: &str,
        order_id: &str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<
                        taji_plugin::vendor::brokerage::execution::OrderSnapshot,
                        taji_plugin::vendor::brokerage::error::BrokerageError,
                    >,
                > + Send
                + 'a,
        >,
    > {
        self.equity.order_status(token, order_id)
    }

    fn orders_since<'a>(
        &'a self,
        token: &str,
        account: &str,
        since: jiff::Timestamp,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<
                        Vec<taji_plugin::vendor::brokerage::execution::OrderSnapshot>,
                        taji_plugin::vendor::brokerage::error::BrokerageError,
                    >,
                > + Send
                + 'a,
        >,
    > {
        self.equity.orders_since(token, account, since)
    }

    fn positions<'a>(
        &'a self,
        token: &str,
        account: &str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<
                        Vec<taji_plugin::vendor::brokerage::execution::InstrumentPosition>,
                        taji_plugin::vendor::brokerage::error::BrokerageError,
                    >,
                > + Send
                + 'a,
        >,
    > {
        self.equity.positions(token, account)
    }

    fn cancel_order<'a>(
        &'a self,
        token: &str,
        order_id: &str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<(), taji_plugin::vendor::brokerage::error::BrokerageError>,
                > + Send
                + 'a,
        >,
    > {
        self.equity.cancel_order(token, order_id)
    }

    fn supports_replace(
        &self,
        class: taji_plugin::vendor::brokerage::InstrumentClass,
    ) -> taji_plugin::vendor::brokerage::capabilities::Tri {
        self.equity.supports_replace(class)
    }

    fn replace_order<'a>(
        &'a self,
        token: &str,
        order_id: &str,
        req: &taji_plugin::vendor::brokerage::amend::ReplaceRequest,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<
                        taji_plugin::vendor::brokerage::amend::ReplaceAck,
                        taji_plugin::vendor::brokerage::error::BrokerageError,
                    >,
                > + Send
                + 'a,
        >,
    > {
        self.equity.replace_order(token, order_id, req)
    }

    fn preview_order<'a>(
        &'a self,
        token: &str,
        intent: &taji_plugin::vendor::brokerage::intent::OrderIntent,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<
                        taji_plugin::vendor::brokerage::OrderPreview,
                        taji_plugin::vendor::brokerage::error::BrokerageError,
                    >,
                > + Send
                + 'a,
        >,
    > {
        self.equity.preview_order(token, intent)
    }

    fn regroup<'a>(
        &'a self,
        token: &str,
        req: &taji_plugin::vendor::brokerage::Regroup,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<
                        Vec<String>,
                        taji_plugin::vendor::brokerage::error::BrokerageError,
                    >,
                > + Send
                + 'a,
        >,
    > {
        self.equity.regroup(token, req)
    }
}

/// The equity adapter over a throwaway credential, so its DECLARATION can be
/// read: nothing here reaches a venue, and no method that sends is called.
#[cfg(any(test, feature = "test-support"))]
pub fn declaration_only() -> Arc<crate::equity_broker::TsEquityBroker> {
    use crate::auth::{CLIENT_ID, CLIENT_SECRET, REFRESH_TOKEN};
    let (_, login) = taji_plugin::vendor::brokerage::egress::harness::fixed(
        "tradestation",
        &[CLIENT_ID, REFRESH_TOKEN],
        &[
            (CLIENT_ID, "declaration-only"),
            (CLIENT_SECRET, "declaration-only"),
            (REFRESH_TOKEN, "declaration-only"),
        ],
    );
    Arc::new(
        crate::equity_broker::TsEquityBroker::new(
            TS_CALLER,
            crate::Env::Sim,
            crate::auth::TokenStore::new(login, reqwest::Client::new()),
            Arc::new(crate::ratelimit::RateLimits::new()),
            "SIM-TEST",
            "ts-test-label",
        )
        .expect("the client builds"),
    )
}

/// The declaration-only sign-in as a login in a table of its own, holding
/// `held` beside it.
#[cfg(any(test, feature = "test-support"))]
pub fn ts_holding(held: &[(&str, &str)]) -> Login {
    use crate::auth::{CLIENT_ID, CLIENT_SECRET, REFRESH_TOKEN};
    let mut fields = vec![
        (CLIENT_ID, "declaration-only"),
        (CLIENT_SECRET, "declaration-only"),
        (REFRESH_TOKEN, "declaration-only"),
    ];
    fields.extend_from_slice(held);
    taji_plugin::vendor::brokerage::egress::harness::fixed(
        "tradestation",
        &[CLIENT_ID, REFRESH_TOKEN],
        &fields,
    )
    .1
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The position stream re-sends a whole position on every mark, which would
    /// wake a pass per tick and spend the account's read budgets; only the
    /// snapshot and a moved quantity wake a pass.
    #[tokio::test]
    async fn a_position_wakes_reconcile_only_when_its_quantity_moves() {
        use wiremock::matchers::method;
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let frame = |qty: &str, last: u32| {
            serde_json::json!({"AccountID": "SIM-TEST", "PositionID": "100000010",
                "Symbol": "MNQZ26", "Quantity": qty, "LongShort": "Long",
                "Last": last.to_string()})
            .to_string()
        };
        let mut tape = vec![
            frame("1", 21000),
            r#"{"StreamStatus":"EndSnapshot"}"#.into(),
        ];
        tape.extend((1..=10).map(|tick| frame("1", 21000 + tick)));
        tape.push(frame("2", 21011));
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string(tape.join("\n") + "\n"))
            .mount(&server)
            .await;
        let resp = reqwest::get(server.uri()).await.expect("the tape");
        let (tx, mut rx) = broadcast::channel(64);
        let (proved, err) = wake_per_frame(
            SnapshotPhase::positions(resp, ts_stream::SUGGESTED_READ_DEADLINE),
            &tx,
        )
        .await;
        assert!(proved && err.is_none(), "{err:?}");
        let mut wakes = 0;
        while rx.try_recv().is_ok() {
            wakes += 1;
        }
        assert_eq!(wakes, 2, "the snapshot and the moved quantity");
    }

    /// The vendor sends GoAway before it rotates a stream; on a quiet account
    /// nothing else proves the connection, and the stream must redial, not stop.
    #[tokio::test]
    async fn a_go_away_after_a_quiet_snapshot_redials_now() {
        use wiremock::matchers::method;
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let pos = serde_json::json!({
            "AccountID": "SIM-TEST", "PositionID": "100000010",
            "Symbol": "MNQZ26", "Quantity": "1", "LongShort": "Long",
            "Last": "21000"
        })
        .to_string();
        let tape = [
            pos,
            r#"{"StreamStatus":"EndSnapshot"}"#.into(),
            r#"{"StreamStatus":"GoAway"}"#.into(),
        ];
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string(tape.join("\n") + "\n"))
            .mount(&server)
            .await;
        let resp = reqwest::get(server.uri()).await.expect("the tape");
        let (tx, mut rx) = broadcast::channel(64);
        let (proved, err) = wake_per_frame(
            SnapshotPhase::positions(resp, ts_stream::SUGGESTED_READ_DEADLINE),
            &tx,
        )
        .await;
        let mut reconnector = Reconnector::new(ReconnectPolicy::default());
        let action = reconnector.on_stream_end(u64::from(proved), err.as_ref());
        assert_eq!(
            action,
            Action::ReconnectNow,
            "GoAway after snapshot must reconnect now, not stop: proved={proved} err={err:?}"
        );
        let mut wakes = 0;
        while rx.try_recv().is_ok() {
            wakes += 1;
        }
        assert_eq!(wakes, 1, "snapshot woke reconcile once");
    }

    /// The account listing as it leaves, on its own client and `Accept`, a
    /// loopback vendor answering it.
    #[tokio::test]
    async fn the_tradestation_listing_sends_as_it_did() {
        use taji_plugin::vendor::brokerage::egress::harness::{Upstream, golden};
        let up = Upstream::start().await;
        up.answer(
            200,
            r#"{"Accounts":[{"AccountID":"SIM-TEST","AccountType":"Margin"}]}"#,
        )
        .await;
        let url = format!("{}/v3/brokerage/accounts", up.http());
        let login = ts_holding(&[(crate::auth::ACCESS_TOKEN, "AT-TEST-1")]);
        let listed = tradestation_accounts(&http().unwrap(), &url, &login).await;
        assert_eq!(
            listed,
            Ok(vec![("SIM-TEST".to_owned(), "margin".to_owned(), None)])
        );
        golden(
            concat!(
                env!("TAJI_CHECKOUT"),
                "/engine/crates/taji-trading/tests/egress/tradestation_accounts.txt"
            ),
            &up.sent().await,
        );
    }

    /// The mint's client answers a 307 itself: following it would re-send the
    /// refresh form, the client secret in it.
    #[tokio::test]
    async fn the_mints_client_follows_no_redirect() {
        use taji_plugin::vendor::brokerage::egress::harness::Upstream;
        let (first, second) = (Upstream::start().await, Upstream::start().await);
        second.answer(200, "{}").await;
        first
            .redirect(307, &format!("{}/oauth/token", second.http()))
            .await;
        let answer = (http().unwrap())
            .post(format!("{}/oauth/token", first.http()))
            .form(&[("grant_type", "refresh_token")])
            .send()
            .await
            .expect("answered");
        assert_eq!(answer.status(), 307);
        assert!(second.sent().await.is_empty());
    }

    /// A refresh the token endpoint refuses (a dead refresh token) binds never:
    /// only a new sign-in repairs it, no timed retry.
    #[tokio::test]
    async fn a_refused_sign_in_binds_never() {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::method("POST"))
            .and(wiremock::matchers::path("/oauth/token"))
            .respond_with(wiremock::ResponseTemplate::new(403).set_body_json(
                serde_json::json!({"error": "invalid_grant", "error_description": "Unknown or invalid refresh token."}),
            ))
            .mount(&server)
            .await;
        let mut store = crate::auth::TokenStore::new(crate::test_login("tok-A"), http().unwrap())
            .with_signin_base(server.uri());
        let refused = token_refresh_failed(store.refresh().await.unwrap_err());
        assert!(
            matches!(BindError::from(refused), BindError::Never(_)),
            "a refused sign-in is retried"
        );
    }

    /// A sealed sign-in whose token will not mint is not a missing one: the
    /// row's reason names the refresh and the vendor's status, never
    /// "no credential … stored".
    #[test]
    fn a_failed_token_refresh_says_so() {
        let why = token_refresh_failed(crate::TsError::Auth(
            "token endpoint returned 429 (17 bytes)".into(),
        ));
        assert!(
            matches!(&why, VendorError::Config(said)
                if said == "token refresh failed: auth: token endpoint returned 429 (17 bytes)"),
            "{why:?}"
        );
    }

    /// A regroup is the account's, so the equity adapter answers it.
    #[tokio::test]
    async fn a_regroup_routes_to_the_equity_adapter() {
        use taji_plugin::vendor::brokerage::{GroupEdit, Regroup};
        use wiremock::matchers::{body_json, method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/brokerage/positiongroups/groups/merge"))
            .and(body_json(
                serde_json::json!({"AccountID": "SIM1234567M", "GroupIDs": ["a", "b"]}),
            ))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"GroupID": "c"})),
            )
            .expect(1)
            .mount(&server)
            .await;
        let tokens = || {
            let mut t =
                crate::auth::TokenStore::new(crate::test_login("tok"), reqwest::Client::new());
            t.seed_for_test(std::time::Duration::from_secs(1200));
            t
        };
        let limits = Arc::new(crate::ratelimit::RateLimits::new());
        let equity = crate::equity_broker::TsEquityBroker::new(
            TS_CALLER,
            crate::Env::Sim,
            tokens(),
            limits.clone(),
            "SIM1234567M",
            "label",
        )
        .unwrap()
        .with_test_base(server.uri());
        let options = crate::options_broker::TsOptionsBroker::new(
            TS_CALLER,
            crate::Env::Sim,
            tokens(),
            limits,
            "SIM1234567M",
        )
        .unwrap();
        let ops = Split {
            equity: Arc::new(equity),
            options: Arc::new(options),
        };
        let req = Regroup {
            account: "label".into(),
            edit: GroupEdit::Merge {
                ids: vec!["a".into(), "b".into()],
            },
        };
        assert_eq!(ops.regroup("t", &req).await.unwrap(), ["c"]);
    }

    #[test]
    fn a_mismatched_ts_host_is_a_pin_error_both_ways() {
        use crate::Env as Ts;
        assert!(matches!(
            assert_ts_env(Env::Live, &[Ts::Live, Ts::Sim]),
            Err(VendorError::LivePin(_))
        ));
        assert!(matches!(
            assert_ts_env(Env::Paper, &[Ts::Sim, Ts::Live]),
            Err(VendorError::PaperPin(_))
        ));
        assert!(assert_ts_env(Env::Live, &[Ts::Live]).is_ok());
        assert!(assert_ts_env(Env::Paper, &[Ts::Sim]).is_ok());
    }
}
