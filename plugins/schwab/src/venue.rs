//! Schwab as an order venue: its facts, its arm, and the wakes the arm binds
//! through.

use std::sync::Arc;

use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::InstrumentClass;
use taji_plugin::vendor::brokerage::capabilities::ProtectionMatrix;
use taji_plugin::vendor::brokerage::egress::Login;
use taji_plugin::vendor::venue::{Owns, assert_broker_id};
use taji_plugin::vendor::{
    Admission, Bind, BindError, Bound, Env, LinkFacts, LinkMethod, VendorError, VenueArm,
    VenueFacts,
};
use tokio::sync::broadcast;

use crate::stream::SchwabStream;
use crate::{SchwabAccount, SchwabBroker, SchwabClient, SchwabReads, TokenStore};

/// `ACCT_ACTIVITY` as the reconcile pass's wake: each order event and each
/// streamer connect journals nothing, it only wakes. The task ends when the
/// driver drops the receiver or the sign-in dies.
fn wakes(mut heard: broadcast::Receiver<serde_json::Value>) -> broadcast::Receiver<()> {
    let (tx, rx) = broadcast::channel(64);
    tokio::spawn(async move {
        let forward = async {
            loop {
                match heard.recv().await {
                    Ok(event) if event["status"] == "lapsed" => return,
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {
                        let _ = tx.send(());
                    }
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        };
        tokio::select! {
            () = forward => {}
            () = tx.closed() => {}
        }
    });
    rx
}

/// Schwab's facts: one sign-in, live only, for Schwab has no paper.
pub static FACTS: VenueFacts = VenueFacts {
    name: "Schwab",
    handle: "schwab",
    records: &[(Env::Live, "schwab")],
    // Equities and options; no protection is measured, so a held
    // stop's residency is `Unverified`.
    declared: || {
        (
            vec![crate::schwab_capabilities()],
            vec![ProtectionMatrix::default()],
        )
    },
    sign_in_hosts: crate::HOSTS,
    link: Some(&LINK),
    offer: Some(&crate::offer::VENUE_OFFER),
    // Built against wiremock; `sent` only off a dated walk.
    unwalked: &InstrumentClass::ALL,
    ..VenueFacts::NONE
};

static LINK: LinkFacts = LinkFacts {
    lapses_s: Some(604_800),
    callback: true,
    tier_by_class: true,
    ..LinkFacts::of(LinkMethod::Oauth)
};

/// Schwab's arm, live only, on the one sign-in this device stored. A
/// refresh token the venue rotates is sealed into the login and kept by the
/// host's vault, never written here.
pub struct Arm;

#[taji_plugin::async_trait]
impl VenueArm for Arm {
    fn id(&self) -> &'static str {
        crate::ID
    }

    fn facts(&self) -> &'static VenueFacts {
        &FACTS
    }

    async fn bind(&self, cx: &Cx, row: Bind<'_>) -> Result<Bound, BindError> {
        arm(cx, row.login, row.owns, row.tail, crate::API_BASE)
            .await
            .map_err(BindError::from)
    }

    fn admission(&self) -> Admission {
        Admission::OAuth
    }
}

/// The Schwab arm over `login`, the stored sign-in: the account whose number
/// the row's hash names, read off `accountNumbers`, woken by `ACCT_ACTIVITY`
/// on the login's one streamer, every venue call a turn of the login's write
/// slot. It places equities and options (`crate::orders`).
pub async fn arm(
    cx: &Cx,
    login: Login,
    owns: Owns<'_>,
    tail: &str,
    base: &str,
) -> Result<Bound, VendorError> {
    let slot = login.id().to_string();
    let client = SchwabClient::new(base, TokenStore::new(login, base));
    if let Err(e) = crate::source::probe_tier(cx, &client).await {
        log::warn!("schwab: the data tier probe would not answer: {e}");
    }
    let stream = SchwabStream::of(client.clone());
    let account = SchwabAccount::bind(client.clone(), owns)
        .await
        .map_err(bind_error)?
        .ok_or_else(|| VendorError::Config(format!("account {tail} not listed")))?;
    let account = Arc::new(account);
    let ops = Arc::new(SchwabBroker::new(account.clone()));
    assert_broker_id(ops.as_ref(), crate::venue().broker_id())?;
    cx.keep_arm_warm(&ops, crate::http::WARM_EVERY, move |_| {
        let client = client.clone();
        async move { client.warm().await }
    });
    let reads = Arc::new(SchwabReads::new(account));
    let wake = wakes(stream.account_activity());
    Ok(Bound {
        arm: (ops, reads, Some(wake)),
        login: slot,
    })
}

/// A listing that failed at bind, in its words: a sign-in refusal as the
/// crate classes one ([`taji_plugin::vendor::brokerage::BrokerageError::Auth`]) is
/// [`VendorError::SignIn`].
fn bind_error(e: crate::SchwabError) -> VendorError {
    let why = e.to_string();
    match taji_plugin::vendor::brokerage::BrokerageError::from(e) {
        taji_plugin::vendor::brokerage::BrokerageError::Auth(_) => VendorError::SignIn(why),
        _ => VendorError::Config(why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sign-in Schwab refuses at bind (a dead refresh token, a 401) binds
    /// never: only a new sign-in repairs it, no timed retry.
    #[test]
    fn a_refused_sign_in_binds_never() {
        for refused in [
            crate::SchwabError::Relink,
            crate::SchwabError::Auth("token endpoint returned 401".into()),
            crate::SchwabError::Status {
                status: 401,
                detail: "unauthorized".into(),
            },
        ] {
            let words = refused.to_string();
            assert!(
                matches!(BindError::from(bind_error(refused)), BindError::Never(_)),
                "{words} is retried"
            );
        }
        assert!(matches!(
            BindError::from(bind_error(crate::SchwabError::Transport("reset".into()))),
            BindError::Later(_)
        ));
    }

    /// Each streamer connect and each `ACCT_ACTIVITY` event wakes the arm's
    /// reconcile, a lagged burst once; a lapsed subscription ends the wakes.
    #[tokio::test]
    async fn account_activity_wakes_the_reconcile_until_it_lapses() {
        let (tx, rx) = broadcast::channel(8);
        let mut wakes = wakes(rx);
        for event in [
            serde_json::json!({"status": "connected"}),
            serde_json::json!({"service": "ACCT_ACTIVITY", "content": [{"2": "OrderEntryRequest"}]}),
        ] {
            tx.send(event).unwrap();
            tokio::time::timeout(std::time::Duration::from_secs(60), wakes.recv())
                .await
                .expect("woken")
                .expect("a wake");
        }
        tx.send(serde_json::json!({"status": "lapsed", "message": "gone"}))
            .unwrap();
        let ended = tokio::time::timeout(std::time::Duration::from_secs(60), wakes.recv()).await;
        assert!(
            matches!(ended, Ok(Err(broadcast::error::RecvError::Closed))),
            "{ended:?}"
        );
    }
}
