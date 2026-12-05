//! IBKR as an order venue: its facts, its arm, and the listing its link and
//! arm read.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use taji_plugin::Cx;
use taji_plugin::vendor::LinkRefusal;
use taji_plugin::vendor::brokerage::egress::Login;
use taji_plugin::vendor::brokerage::traits::VenueReads;
use taji_plugin::vendor::venue::assert_broker_id;
use taji_plugin::vendor::{
    Bind, BindError, Bound, Env, LinkFacts, LinkMethod, VendorError, VenueArm, VenueFacts,
};

/// IBKR's facts. A paper and a live login are two Gateways, so two records.
pub static FACTS: VenueFacts = VenueFacts {
    name: "IBKR",
    handle: "ibkr",
    records: &[(Env::Paper, "ibkr"), (Env::Live, "ibkr-live")],
    declared: || {
        (
            vec![crate::exec::ibkr_capabilities()],
            vec![crate::exec::ibkr_protection()],
        )
    },
    link: Some(&LINK),
    offer: Some(&crate::offer::VENUE_OFFER),
    ..VenueFacts::NONE
};

/// The record's `key` is the Gateway's `host:port` and its `secret` the
/// client id, neither a secret: the arm reads both as values.
static LINK: LinkFacts = LinkFacts {
    reveal: &["key", "secret"],
    tier_by_class: true,
    ..LinkFacts::of(LinkMethod::Gateway)
};

/// IB's paper logins list `DU` accounts and nothing else does: a paper row
/// binds only a `DU` number, a live row never one.
fn env_holds(env: Env, number: &str) -> bool {
    number.starts_with("DU") == (env == Env::Paper)
}

/// The Gateway a link reaches and the accounts its login lists, `(number,
/// lowercased AccountType)`. `typed` is the scripted `host:port` and client
/// id; without it this env's candidates on this machine are tried in turn
/// ([`crate::discover`]), never the other env's. The listing IS the
/// validation, refused `env` when one is not of the env the link named. The
/// connection is the process's one on this client id, which the arm binds
/// through next, so nothing is disconnected.
///
/// # Errors
/// `not_running` when nothing accepts TCP, `unreachable` when the handshake or
/// the listing failed, `client_id` when every id is held (326), `no_accounts`
/// when it listed none, `env` on a paper/live mismatch, `gateway` for a typed
/// address that does not parse.
pub(crate) async fn accounts(
    typed: Option<(&str, &str)>,
    env: Env,
) -> Result<(crate::Gateway, Vec<(String, String)>), LinkRefusal> {
    let mut evict = |g: crate::Gateway| async move {
        crate::evict(&g.host, g.port, g.client_id).await;
    };
    let mut probe = |g| listing(g, env);
    let Some((key, secret)) = typed else {
        let ports = crate::candidates(env == Env::Paper);
        return crate::discover(&ports, probe, evict).await;
    };
    let gateway = crate::Gateway::parse(key, secret).ok_or(LinkRefusal::Gateway)?;
    crate::try_gateway(&gateway, &mut probe, &mut evict)
        .await
        .map(|listed| (gateway, listed))
        .map_err(crate::Miss::word)
}

/// One candidate: whether it listens, its session, and its listing. A miss
/// says whether this call dialled the session.
async fn listing(
    gateway: crate::Gateway,
    env: Env,
) -> Result<Vec<(String, String)>, (crate::Miss, bool)> {
    use crate::{Miss, Tws as _};
    if !crate::listening(&gateway.host, gateway.port).await {
        return Err((Miss::Closed, false));
    }
    let (tws, dialled) = gateway.dial(0).await.map_err(|e| match e {
        crate::IbkrError::ClientIdTaken => (Miss::ClientId, false),
        _ => (Miss::Unreachable, false),
    })?;
    let listed = tws
        .managed_accounts()
        .await
        .map_err(|_| (Miss::Unreachable, dialled))?;
    let kinds = tws
        .account_summary(&["AccountType"])
        .await
        .map(|summary| summary.rows)
        .unwrap_or_default();
    rows(env, listed, |number| {
        kinds
            .iter()
            .find(|row| row.account == number && row.tag == "AccountType")
            .map(|row| row.value.to_lowercase())
            .unwrap_or_default()
    })
    .map_err(|word| (Miss::Refused(word), dialled))
}

fn rows(
    env: Env,
    listed: Vec<String>,
    kind: impl Fn(&str) -> String,
) -> Result<Vec<(String, String)>, LinkRefusal> {
    if listed.is_empty() {
        return Err(LinkRefusal::NoAccounts);
    }
    if !listed.iter().all(|number| env_holds(env, number)) {
        return Err(LinkRefusal::EnvMismatch);
    }
    Ok(listed
        .into_iter()
        .map(|number| {
            let kind = kind(&number);
            (number, kind)
        })
        .collect())
}

/// The Gateway a record's `key` (`host:port`) and `secret` (client id) name.
fn gateway(login: &Login) -> Result<crate::Gateway, VendorError> {
    let value = |field| {
        login
            .reveal(field)
            .map_err(|e| VendorError::Config(e.to_string()))
    };
    crate::Gateway::parse(&value("key")?, &value("secret")?).ok_or_else(|| {
        VendorError::Config("the ibkr record is not host:port and a client id".into())
    })
}

/// The ibkr arm, over the process's one session on the record's client id.
/// A Gateway that is down refuses the bind within the connect timeout, so
/// boot never waits on it. Its login reaches no host: the Gateway is on this
/// machine, outside the egress table.
#[derive(Default)]
pub struct Arm {
    /// Why each bound row's Gateway is not serving right now, off its
    /// connectivity notices; a row absent or `None` is serving.
    down: Mutex<BTreeMap<String, Arc<Mutex<Option<String>>>>>,
}

#[taji_plugin::async_trait]
impl VenueArm for Arm {
    fn id(&self) -> &'static str {
        crate::ID
    }

    fn facts(&self) -> &'static VenueFacts {
        &FACTS
    }

    fn admits(&self, login: &Login) -> bool {
        gateway(login).is_ok()
    }

    async fn bind(&self, cx: &Cx, row: Bind<'_>) -> Result<Bound, BindError> {
        use crate::Tws as _;
        let (env, tail) = (row.env, row.tail);
        let gateway = gateway(&row.login)?;
        let down = |e: crate::IbkrError| VendorError::Config(format!("gateway: {e}"));
        let tws = gateway.session(0).await.map_err(down)?;
        let number = tws
            .managed_accounts()
            .await
            .map_err(down)?
            .into_iter()
            .find(|number| (row.owns)(number))
            .ok_or_else(|| VendorError::Config(format!("account {tail} not listed")))?;
        if !env_holds(env, &number) {
            let msg = format!("ibkr account {tail} is not a {} account", env.wire());
            return Err(match env {
                Env::Paper => VendorError::PaperPin(msg),
                Env::Live => VendorError::LivePin(msg),
            }
            .into());
        }
        let tws: Arc<dyn crate::Tws> = tws;
        let broker = crate::IbkrBroker::start(tws.clone(), number.clone())
            .await
            .map_err(down)?;
        self.down
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(row.account.to_string(), broker.gateway_reason());
        let reads = Arc::new(crate::IbkrReads::new(tws, number)) as Arc<dyn VenueReads>;
        let wake = broker.wakes();
        let ops = Arc::new(broker);
        assert_broker_id(ops.as_ref(), crate::venue().broker_id())?;
        cx.keep_arm_warm(
            &ops,
            crate::tws::WARM_EVERY,
            |b| async move { b.warm().await },
        );
        Ok(Bound {
            arm: (ops, reads, Some(wake)),
            login: format!("ibkr\n{}:{}", gateway.host, gateway.port),
        })
    }

    /// Why `account`'s Gateway is down this moment (`gateway: connectivity to
    /// IB lost (1100)`).
    fn reason(&self, account: &str) -> Option<String> {
        let held = self
            .down
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(account)
            .cloned()?;
        held.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A paper link takes only `DU` accounts and a live one none of them, so
    /// the paper form cannot mint a row on a funded login.
    #[test]
    fn an_ibkr_listing_of_the_other_env_mints_nothing() {
        let kind = |_: &str| "individual".to_string();
        let paper = || vec!["DU1234567".to_string()];
        assert_eq!(
            rows(Env::Paper, paper(), kind),
            Ok(vec![("DU1234567".to_string(), "individual".to_string())])
        );
        assert_eq!(
            rows(Env::Live, paper(), kind),
            Err(LinkRefusal::EnvMismatch)
        );
        assert_eq!(
            rows(Env::Paper, vec!["U7654321".into()], kind),
            Err(LinkRefusal::EnvMismatch)
        );
        assert_eq!(
            rows(Env::Paper, vec!["DU1".into(), "U2".into()], kind),
            Err(LinkRefusal::EnvMismatch)
        );
        assert_eq!(
            rows(Env::Paper, Vec::new(), kind),
            Err(LinkRefusal::NoAccounts)
        );
    }
}
