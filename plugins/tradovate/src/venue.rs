//! Tradovate as an order venue: its facts, the host a row trades on, and its arm.

use std::sync::Arc;

use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::traits::VenueReads;
use taji_plugin::vendor::venue::assert_broker_id;
use taji_plugin::vendor::{
    Admission, Bind, BindError, Bound, Env, LinkFacts, LinkMethod, VendorError, VenueArm,
    VenueFacts,
};

use crate::link::{hold, host};
use crate::{
    DEMO_URL, LIVE_URL, Session, TradovateBroker, TradovateReads, WARM_EVERY, accounts,
    tradovate_capabilities, tradovate_protection, wake, ws_url,
};

/// The Tradovate host a row of `env` trades on: demo is the paper env.
#[must_use]
pub const fn base(env: Env) -> &'static str {
    match env {
        Env::Paper => DEMO_URL,
        Env::Live => LIVE_URL,
    }
}

/// Tradovate's facts. Demo and live are two links, so two records.
pub static FACTS: VenueFacts = VenueFacts {
    name: "Tradovate",
    handle: "tradovate",
    records: &[(Env::Paper, "tradovate"), (Env::Live, "tradovate-live")],
    declared: || (vec![tradovate_capabilities()], vec![tradovate_protection()]),
    link: Some(&LINK),
    offer: Some(&crate::offer::VENUE_OFFER),
    unprovided: true,
    ..VenueFacts::NONE
};

/// `name` is the username, read as a value to name the login's penalty hold.
static LINK: LinkFacts = LinkFacts {
    method: LinkMethod::Login,
    typed: &["name", "password", "cid", "sec"],
    reveal: &["name"],
    lapses_s: None,
    callback: false,
    refresh_given: false,
    tier_by_class: false,
    plans: false,
};

/// The Tradovate arm on [`base`]'s host: orders, the book, the money, and
/// the sync socket's wake, on `env`'s login admitted under that env's
/// record; the hub's reference reads ride the session it holds.
pub struct Arm;

#[taji_plugin::async_trait]
impl VenueArm for Arm {
    fn id(&self) -> &'static str {
        crate::ID
    }

    fn facts(&self) -> &'static VenueFacts {
        &FACTS
    }

    fn hosts(&self, env: Env) -> Vec<String> {
        vec![host(base(env))]
    }

    fn admission(&self) -> Admission {
        Admission::Login
    }

    async fn bind(&self, cx: &Cx, row: Bind<'_>) -> Result<Bound, BindError> {
        let (env, base) = (row.env, base(row.env));
        let name =
            (row.login.reveal(crate::NAME)).map_err(|e| VendorError::Config(e.to_string()))?;
        let hold = cx.home().map(|home| hold(&home, base, &name));
        let slot = row.login.id().to_string();
        let session = Session::shared(base, row.login, hold);
        if session.base() != base {
            let msg = format!("tradovate session on {}, not {base}", session.base());
            return Err(match env {
                Env::Paper => VendorError::PaperPin(msg),
                Env::Live => VendorError::LivePin(msg),
            }
            .into());
        }
        let account = accounts(&session)
            .await
            .map_err(|e| VendorError::Config(format!("tradovate: {e}")))?
            .into_iter()
            .find(|a| (row.owns)(&a.name))
            .ok_or_else(|| VendorError::Config(format!("account {} not listed", row.tail)))?;
        let reads =
            Arc::new(TradovateReads::new(session.clone(), account.id)) as Arc<dyn VenueReads>;
        let wake = wake(session.clone(), ws_url(base), account.id);
        let broker = Arc::new(TradovateBroker::new(
            session,
            account,
            row.account.to_string(),
        ));
        assert_broker_id(broker.as_ref(), crate::venue().broker_id())?;
        // The hub reads reference data on the same session, so this warms both.
        cx.keep_arm_warm(&broker, WARM_EVERY, |b| async move { b.warm().await });
        Ok(Bound {
            arm: (broker, reads, Some(wake)),
            login: slot,
        })
    }
}
