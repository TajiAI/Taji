//! The execution arms, and the interlocks that decide whether the root may bind
//! one at all.
//!
//! # One endpoint per environment, pinned twice
//!
//! The discipline: ONE const per `(venue, env)` endpoint, no base-url parameter, no
//! override path of any kind, and the assertion applied twice — once to the
//! literal before any credential is read, and again to the CONSTRUCTED client's
//! own `base_url()`, because the const and the client agreeing is the property.
//! Checking only the const would assert the input rather than the thing that
//! will be used.
//!
//! A funded account is reached by one user act: linking the live key (Taji's
//! window or `taji link <venue>-live`) seals it under the `<venue>-live` vault
//! record and writes the live account row.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use stadium::sim::{Marks, SimBroker};
#[cfg(test)]
use taji_alpaca::PAPER_TRADING_URL;
#[cfg(test)]
use taji_alpaca::exec::AlpacaEquityBroker;
#[cfg(test)]
use taji_alpaca::exec::http::AlpacaHttpClient;
#[cfg(test)]
use taji_alpaca::venue::HTTP_TIMEOUT_SECS;
use taji_brokerage::OrderCoverage;
use taji_brokerage::capabilities::{AssetCapability, ProtectionMatrix, RestingProtective, Tri};
use taji_brokerage::queue::Masked;
use taji_brokerage::traits::ExecutionOps;
use taji_brokerage::{DataProduct, InstrumentClass, ProviderId};
use taji_brokerage::{Queued, WriteSlot};
#[cfg(test)]
use taji_plugin::vendor::LinkMethod;
use taji_plugin::vendor::venue::assert_broker_id;
use taji_plugin::vendor::{Auth, VendorError};
use taji_types::Venue;

use crate::config::Env;
use crate::error::TradingError;
use crate::hub::plugin::{Admission, Bind, BindError, Bound};
use crate::model::Exec;

pub use taji_plugin::vendor::BoundArm;

/// What the BOUND adapter declares, read once at boot through `ExecutionOps`
/// and never probed (overriding IS the declaration). Taji keeps no
/// second copy of it — an arm is whatever its own adapter says, so widening a
/// venue's answer takes an edit in the adapter, not here.
#[derive(Debug, Clone, Default)]
pub(crate) struct Declared {
    pub(crate) protection: ProtectionMatrix,
    /// The equity cell, which the `capability` node shows.
    pub(crate) capabilities: AssetCapability,
    /// The classes the adapter trades (`CapabilityMatrix::traded`).
    pub(crate) classes: Vec<InstrumentClass>,
    /// `ExecutionOps::supports_replace`, in [`InstrumentClass::ORDERABLE`]'s order.
    class_replace: [Tri; 5],
    /// What the adapter sends per class, in [`InstrumentClass::ORDERABLE`]'s order.
    class_orders: [OrderCoverage; 5],
}

impl Declared {
    pub(crate) fn of(ops: &dyn ExecutionOps) -> Self {
        let matrix = ops.capabilities();
        Self {
            protection: ops.protection(),
            classes: matrix.traded(),
            capabilities: matrix.get(InstrumentClass::Equity).clone(),
            class_replace: InstrumentClass::ORDERABLE.map(|class| ops.supports_replace(class)),
            class_orders: InstrumentClass::ORDERABLE.map(|class| matrix.get(class).orders.clone()),
        }
    }

    /// The orders the adapter sends for `class`; none for a class that routes no order.
    pub(crate) fn orders(&self, class: InstrumentClass) -> OrderCoverage {
        InstrumentClass::ORDERABLE
            .iter()
            .position(|c| *c == class)
            .map_or_else(OrderCoverage::default, |at| self.class_orders[at].clone())
    }

    /// `ExecutionOps::supports_replace` for `class`; `No` for a class that
    /// routes no order.
    pub(crate) fn replaces_class(&self, class: InstrumentClass) -> Tri {
        InstrumentClass::ORDERABLE
            .iter()
            .position(|c| *c == class)
            .map_or(Tri::No, |at| self.class_replace[at])
    }

    /// Does the venue re-price a working order of `exec`'s shape on `class`
    /// in place; an index or forex, which routes no order, does not.
    ///
    /// `supports_replace` carries no exec axis, so whether a standalone
    /// protective RESTS is what separates a stop from a limit: where none
    /// rests, no working stop exists for a PATCH to reach, and the drag's
    /// cancel + place is the only route.
    pub(crate) fn replace(&self, class: InstrumentClass, exec: Exec) -> Tri {
        let Some(at) = InstrumentClass::ORDERABLE.iter().position(|c| *c == class) else {
            return Tri::No;
        };
        let stop_rests = matches!(
            self.protection.get(class).resting_protective,
            RestingProtective::Yes | RestingProtective::Scoped(_)
        );
        match exec {
            Exec::Lmt => self.class_replace[at],
            Exec::Stp if stop_rests => self.class_replace[at],
            // A working stop-limit is re-placed nowhere (`TradingModel::reprice`).
            _ => Tri::No,
        }
    }
}

/// The broker-map key the sim arm binds under. Stadium reserves this word: boot
/// guards elsewhere key on `broker_id() != "sim"` to decide what is live.
pub(crate) const SIM_BROKER_NAME: &str = "sim";

/// The sim arm: in-process, no network at all.
///
/// Returns the concrete `Arc` alongside the coerced one, and they are the SAME
/// allocation on purpose — `boot::fold_and_reconcile` compares the two pointers
/// and refuses a root that reseeds one `SimBroker` while trading another.
///
/// The wall clock is what makes it a BOOK: the sim keys an `Moc`/`Moo` to the
/// auction the submit instant joins, and a clockless one refuses every auction
/// order (`stadium::sim`, "requires an injected Clock"). `marks` are what its
/// resting orders fill off: the hub's store in production; `None` is a test's
/// sim with no prices: a Market fills at its `ref_price`, a resting order never
/// fills. `book` is the file it keeps its book in across a relaunch; `None`
/// keeps it in memory.
pub(crate) fn sim_arm(
    marks: Option<Arc<dyn Marks>>,
    book: Option<std::path::PathBuf>,
) -> Result<(Arc<SimBroker>, Arc<dyn ExecutionOps>), TradingError> {
    sim_arm_on(stadium::clock::Clock::Wall, marks, book)
}

/// [`sim_arm`] on `clock`.
pub(crate) fn sim_arm_on(
    clock: stadium::clock::Clock,
    marks: Option<Arc<dyn Marks>>,
    book: Option<std::path::PathBuf>,
) -> Result<(Arc<SimBroker>, Arc<dyn ExecutionOps>), TradingError> {
    let sim = match marks {
        Some(m) => SimBroker::with_marks(clock, m),
        None => SimBroker::with_clock(clock),
    };
    let sim = Arc::new(match book {
        Some(path) => sim.with_book(path),
        None => sim,
    });
    let ops = sim.clone() as Arc<dyn ExecutionOps>;
    assert_broker_id(ops.as_ref(), SIM_BROKER_NAME)?;
    Ok((sim, ops))
}

/// The arm a `(venue, env)` pair names: the venue's registered arm, its row's
/// login admitted as the arm says. A venue no arm registers refuses `NoSource`
/// before its envs are read; one that declares no record for `env` refuses a
/// `Never`.
///
/// `account` is the row's id, which every intent and journal row carries;
/// `hash` is the row's hash of the venue's own account number under `vault`'s
/// key, which the venue's listing is matched against here
/// ([`crate::accounts::owns`]) — the number itself was never written down, so
/// binding reads it back. `tail` is the row's last four, for the refusal a
/// human reads.
///
/// Every arm is queued here, once, on its login's write slot: an arm cannot
/// forget the guard or apply it twice.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn venue_arm(
    hub: &crate::hub::Hub,
    venue: Venue,
    env: Env,
    state_dir: &std::path::Path,
    vault: Option<&Arc<taji_secrets::UnlockedVault>>,
    account: &str,
    hash: &str,
    tail: &str,
) -> Result<BoundArm, BindError> {
    let arm = hub.venue(venue)?;
    if crate::config::key_record(env, venue).is_none() {
        return Err(BindError::Never(VendorError::Config(format!(
            "{} has no {}",
            venue.wire(),
            env.wire()
        ))));
    }
    let login = match arm.admission() {
        Admission::Pair => hub.admit_pair(venue, env, account, state_dir, vault)?,
        Admission::OAuth => hub.admit_oauth(venue, Some(env), account, state_dir, vault)?,
        Admission::Login => hub.admit_login(venue, env, state_dir, vault)?,
    };
    let owns = |number: &str| crate::accounts::owns(vault.map(Arc::as_ref), hash, number);
    let row = Bind {
        env,
        account,
        owns: &owns,
        tail,
        login,
    };
    let bound = arm.bind(&hub.cx_of(venue.wire()), row).await;
    // A row that binds nothing holds no login of its own, so its record goes
    // now rather than naming the login until exit; a typed login is its env's,
    // shared by its rows, and stays.
    if bound.is_err() {
        hub.egress().forget(venue.wire(), account);
    }
    Ok(queued(bound?))
}

/// Each in-tree venue's auth; a row leaves with its vendor's `M.<id>`.
pub(crate) fn auths() -> Vec<Arc<dyn Auth>> {
    vec![
        #[cfg(test)]
        Arc::new(taji_alpaca::link::Auth),
        #[cfg(test)]
        Arc::new(taji_ibkr::link::Auth),
        #[cfg(test)]
        Arc::new(taji_robinhood::link::Auth::default()),
        #[cfg(test)]
        Arc::new(taji_tradovate::link::Auth::default()),
        #[cfg(test)]
        Arc::new(taji_tradestation::link::Auth),
        #[cfg(test)]
        Arc::new(taji_schwab::link::Auth::default()),
    ]
}

/// One login's rate scopes: `login` names it without a secret (a key's last
/// four, a Gateway's `host:port/client_id`), `process` for a scope every login
/// in the process shares.
#[derive(Debug, Clone)]
pub struct LoginLimits {
    pub provider: ProviderId,
    pub login: String,
    pub limits: Vec<taji_brokerage::queue::Spend>,
}

/// Every login's rate scopes each source holds (`Source::rate_limits`), but
/// none of a provider whose data is off; one `process` row with none for a
/// provider `hub` links that lists no login; each extended by its streams'
/// symbol slots as caps and its seated stream's spend.
#[must_use]
pub fn rate_limits(hub: Option<&crate::hub::Hub>) -> Vec<LoginLimits> {
    use taji_brokerage::queue::Spend;
    let Some(hub) = hub else {
        return Vec::new();
    };
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let linked = hub.linked();
    let off = hub.off();
    let mut all = Vec::new();
    for (provider, _) in crate::hub::plugin::seats() {
        if off.contains(&provider) {
            continue;
        }
        let mut rows: Vec<LoginLimits> = (hub.rate_limits(provider).into_iter())
            .map(|(login, limits)| LoginLimits {
                provider,
                login,
                limits,
            })
            .collect();
        if rows.is_empty() && linked.contains(&provider) {
            rows.push(LoginLimits {
                provider,
                login: "process".to_string(),
                limits: Vec::new(),
            });
        }
        let slots = hub.slots(provider);
        for row in &mut rows {
            row.limits
                .extend(slots.iter().map(|&(product, class, used, cap)| Spend {
                    draws: product_draws(product),
                    ..Spend::cap(
                        match class {
                            Some(class) => format!("{}_{}_streams", class.wire(), product.wire()),
                            None => format!("{}_streams", product.wire()),
                        },
                        count(used),
                        count(cap),
                    )
                }));
        }
        if let Some((login, spend)) = hub.stream_spend(provider) {
            match rows.iter_mut().find(|row| row.login == login) {
                Some(row) => row.limits.push(spend),
                None => rows.push(LoginLimits {
                    provider,
                    login,
                    limits: vec![spend],
                }),
            }
        }
        all.extend(rows);
    }
    all.sort_by(|a, b| (a.provider.wire(), &a.login).cmp(&(b.provider.wire(), &b.login)));
    all
}

/// What a stream slot of `product` serves.
fn product_draws(product: DataProduct) -> &'static [&'static str] {
    match product {
        DataProduct::Bars => &["bars"],
        DataProduct::Quotes => &["quotes"],
        _ => &["depth"],
    }
}

/// One write slot per venue login: two accounts on one login share it.
static WRITE_SLOTS: Mutex<BTreeMap<String, Arc<WriteSlot>>> = Mutex::new(BTreeMap::new());

fn write_slot(login: &str) -> Arc<WriteSlot> {
    WRITE_SLOTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .entry(login.to_string())
        .or_default()
        .clone()
}

/// `bound`'s arm, its every write holding its login's write slot, and no error naming a full account number.
fn queued(bound: Bound) -> BoundArm {
    let (ops, reads, wake) = bound.arm;
    (
        Arc::new(Queued::new(ops, write_slot(&bound.login))),
        Arc::new(Masked(reads)),
        wake,
    )
}

/// Each venue's adapter over a throwaway credential, so its DECLARATION can be
/// read. Nothing here reaches a venue: `protection`, `capabilities` and
/// `supports_replace` are pure (declared, never probed), and no method
/// that sends is called. They live beside the real arms because this is the file
/// that knows how each adapter is constructed.
#[cfg(test)]
pub(crate) fn declaration_only_alpaca() -> Arc<dyn ExecutionOps> {
    let http = AlpacaHttpClient::new(
        PAPER_TRADING_URL.to_string(),
        taji_brokerage::egress::harness::fixed("alpaca", &["key"], &[]).1,
        HTTP_TIMEOUT_SECS,
        Arc::default(),
    )
    .expect("the client builds");
    Arc::new(AlpacaEquityBroker::new(http, "PA-TEST".to_string()))
}

#[cfg(test)]
mod tests {
    use taji_brokerage::egress::Login;
    use taji_plugin::vendor::VenueFacts;

    use super::*;
    use crate::creds;
    use crate::hub::plugin::{Cx, VenueArm};

    /// A venue that declares a link is one a link can be proved on: its auth
    /// is registered, and an `Oauth` venue declares its sign-in.
    #[test]
    fn every_venue_that_links_registers_its_auth() {
        let auths = auths();
        for arm in crate::hub::Vendors::builtin().seat().1 {
            let (id, facts) = (arm.id(), arm.facts());
            let Some(link) = facts.link else { continue };
            let auth = (auths.iter().find(|a| a.id() == id))
                .unwrap_or_else(|| panic!("{id} declares a link and registers no auth"));
            if matches!(link.method, LinkMethod::Oauth) {
                assert!(auth.sign_in().is_some(), "{id} declares no sign-in");
            }
        }
    }

    /// The test sign-in, its refresh token `refresh`, sealed in a vault in `dir`.
    fn schwab_sealed(dir: &std::path::Path, refresh: &str) -> Arc<taji_secrets::UnlockedVault> {
        let id = taji_secrets::ProviderId::new(taji_schwab::venue().wire()).unwrap();
        let pass = Arc::new(
            taji_secrets::VaultHandle::open(dir)
                .and_then(|h| h.unlock(&taji_secrets::SecretBytes::new(b"a-test-vault".to_vec())))
                .unwrap(),
        );
        let now = taji_types::clock::now().as_second();
        assert!(taji_secrets::oauth::store(
            Some(&pass),
            &id,
            &taji_secrets::oauth::OAuthRecord {
                env: "live".to_string(),
                client_id: "test-key".to_string(),
                client_secret: "test-secret".to_string(),
                refresh_token: refresh.to_string(),
                access_token: String::new(),
                expires_at_unix: now + 1800,
                account: String::new(),
                redirect_uri: "https://127.0.0.1:8182".to_string(),
                issued_at_unix: now,
            }
        ));
        pass
    }

    /// A hub over Schwab's source at `server`, whose token endpoint mints.
    async fn schwab_hub(server: &wiremock::MockServer) -> Arc<crate::hub::Hub> {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, ResponseTemplate};
        Mock::given(method("POST"))
            .and(path(taji_schwab::auth::TOKEN_PATH))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "test-access", "expires_in": 1800,
            })))
            .mount(server)
            .await;
        crate::hub::Hub::sourced(
            Vec::new(),
            vec![Arc::new(taji_schwab::source::Schwab::at(&server.uri()))],
            tokio::runtime::Handle::current(),
            crate::hub::store::Store::temp(),
        )
    }

    /// The arm for the account `number`, on the login `hub` admits for its row
    /// off the vault in `dir`, at `server`.
    async fn schwab_bound(
        hub: &crate::hub::Hub,
        (dir, pass): (&std::path::Path, &Arc<taji_secrets::UnlockedVault>),
        number: &str,
        server: &wiremock::MockServer,
    ) -> Result<Bound, TradingError> {
        let hash = crate::accounts::hash_number(Some(pass), number);
        let owns = |n: &str| crate::accounts::owns(Some(pass), &hash, n);
        let tail = &number[number.len() - 4..];
        let row = format!("schwab_live_{tail}");
        let login =
            hub.admit_oauth(taji_schwab::venue(), Some(Env::Live), &row, dir, Some(pass))?;
        Ok(taji_schwab::venue::arm(
            &hub.cx(taji_schwab::provider()),
            login,
            &owns,
            tail,
            &server.uri(),
        )
        .await?)
    }

    /// Row ids, as `<state_dir>/accounts/<id>.json` mints them.
    const PAPER_ROW: &str = "alpaca_paper_0000";
    const LIVE_ROW: &str = "alpaca_paper_xxxx";

    /// A Tradovate vendor on the loopback: the sign-in mints a token, or
    /// answers a `denied` login's `errorText` as the venue does, in a 200; the
    /// account list holds one account.
    async fn tradovate_vendor(denied: bool) -> wiremock::MockServer {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        let signed = serde_json::json!({
            "accessToken": "at-test", "expirationTime": "2099-01-01T00:00:00Z",
            "userId": 1234567, "name": "name-test",
        });
        Mock::given(method("POST"))
            .and(path("/v1/auth/accesstokenrequest"))
            .respond_with(ResponseTemplate::new(200).set_body_json(if denied {
                serde_json::json!({"errorText": "Incorrect username or password"})
            } else {
                signed
            }))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/account/list"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"id": 1234567, "name": "acct-test", "accountType": "Customer", "active": true},
            ])))
            .mount(&server)
            .await;
        server
    }

    /// A typed login checked as `ceremony::link` checks one: kept under the
    /// check record in `egress` until the [`Checked`](crate::hub::Checked)
    /// drops, then listed at `base`.
    async fn tradovate_check(
        egress: &taji_brokerage::egress::Egress,
        env: Env,
        base: &str,
        record: &str,
        home: &std::path::Path,
    ) -> Result<(Vec<(String, String)>, crate::hub::Checked), taji_tradovate::link::Refusal> {
        let fields = creds::login_fields(taji_tradovate::venue(), env, record).ok_or(
            taji_tradovate::link::Refusal::Word(taji_plugin::vendor::LinkRefusal::Record),
        )?;
        let fields: Vec<(&str, &str)> = (fields.iter())
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        let hosts = [creds::url_host(base)];
        let (login, checked) = creds::kept_check(
            egress,
            taji_tradovate::venue(),
            &fields,
            &hosts,
            taji_tradovate::venue::FACTS.link.expect("a link").reveal,
        );
        Ok((
            taji_tradovate::link::accounts(&login, base, home).await?,
            checked,
        ))
    }

    /// A typed Tradovate login's record.
    fn typed_login(name: &str, password: &str) -> String {
        let typed = [
            ("name", name),
            ("password", password),
            ("cid", "cid-test"),
            ("sec", "sec-test"),
        ];
        creds::login_record(&typed, None)
    }

    fn sign_ins(requests: &[wiremock::Request]) -> usize {
        (requests.iter())
            .filter(|r| r.url.path() == "/v1/auth/accesstokenrequest")
            .count()
    }

    /// A link's check and the bind after it are one sign-in: the commit
    /// admits the checked login under the env's record, so the bind's
    /// admission, off the vault, finds the token the check minted.
    #[tokio::test]
    async fn a_link_and_the_bind_after_it_sign_in_once() {
        let server = tradovate_vendor(false).await;
        let base = format!("{}/v1", server.uri());
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(
            taji_secrets::VaultHandle::open(dir.path())
                .and_then(|h| h.unlock(&taji_secrets::SecretBytes::from_slice(b"a vault password")))
                .unwrap(),
        );
        let egress = taji_brokerage::egress::Egress::new();
        let record = typed_login("name-test", "pw-test-once");
        let (listed, checked) = tradovate_check(&egress, Env::Paper, &base, &record, dir.path())
            .await
            .expect("listed");
        assert_eq!(listed, [("acct-test".to_string(), "customer".to_string())]);

        let checking = (egress.login(taji_tradovate::venue().wire(), creds::CHECKING))
            .expect("the check's login")
            .id()
            .clone();
        // The commit, as `store_venue_login` runs it, then the check's end.
        let name = crate::config::key_record(Env::Paper, taji_tradovate::venue()).unwrap();
        let id = taji_secrets::ProviderId::new(name).unwrap();
        vault
            .store(
                &id,
                &taji_secrets::SecretBytes::from_slice(record.as_bytes()),
            )
            .unwrap();
        let hosts = [creds::url_host(taji_tradovate::venue::base(Env::Paper))];
        creds::admit_login_link(
            &egress,
            taji_tradovate::venue(),
            Env::Paper,
            &record,
            &hosts,
        );
        drop(checked);

        let login = creds::admit_login(
            &egress,
            taji_tradovate::venue(),
            Env::Paper,
            dir.path(),
            Some(&vault),
            &hosts,
        )
        .expect("the bind's admission");
        assert_eq!(login.id(), &checking, "the bind is another login");
        let session = taji_tradovate::Session::shared(&base, login, None);
        taji_tradovate::accounts(&session)
            .await
            .expect("listed on the check's token");
        let requests = server.received_requests().await.unwrap();
        assert_eq!(sign_ins(&requests), 1, "the bind signed in again");
    }

    /// A check refused at the sign-in leaves nothing behind: no session in
    /// the rate limits, and the seated login of the same name still under its
    /// record, its session still the one held.
    #[tokio::test]
    async fn a_failed_tradovate_check_shadows_nothing() {
        let (good, bad) = (tradovate_vendor(false).await, tradovate_vendor(true).await);
        let dir = tempfile::tempdir().unwrap();
        let egress = taji_brokerage::egress::Egress::new();
        let name = crate::config::key_record(Env::Paper, taji_tradovate::venue()).unwrap();
        let seated = typed_login("name-test-qzxw", "pw-test-seated");
        let base = format!("{}/v1", good.uri());
        creds::admit_login_link(
            &egress,
            taji_tradovate::venue(),
            Env::Paper,
            &seated,
            &[creds::url_host(&base)],
        );
        let login = egress
            .login(taji_tradovate::venue().wire(), name)
            .expect("seated");
        let held = taji_tradovate::Session::shared(&base, login, None);
        taji_tradovate::accounts(&held).await.expect("seated");

        let typo = typed_login("name-test-qzxw", "pw-test-typo");
        let base = format!("{}/v1", bad.uri());
        let checked = tradovate_check(&egress, Env::Paper, &base, &typo, dir.path()).await;
        assert!(
            matches!(checked, Err(taji_tradovate::link::Refusal::Denied(_))),
            "{checked:?}"
        );

        let label = held.login().label().to_string();
        let rows = (taji_tradovate::rate_limits().into_iter())
            .filter(|(at, _)| *at == label)
            .count();
        assert_eq!(rows, 1, "the failed check's session is still listed");
        assert!(
            egress
                .login(taji_tradovate::venue().wire(), creds::CHECKING)
                .is_none()
        );
        let sealed = egress
            .login(taji_tradovate::venue().wire(), name)
            .expect("the seated record");
        assert_eq!(sealed.id(), held.login().id());
        let of = taji_tradovate::Session::of(&sealed).expect("held");
        assert!(Arc::ptr_eq(&of, &held));
    }

    /// A live agentic row binds on its login's one session: the grant, the
    /// handshake and the account listing, at a loopback fake.
    #[tokio::test]
    async fn a_live_agentic_row_binds() {
        use serde_json::json;
        use taji_robinhood::mcp::{CLIENT_ID, McpSession, REFRESH_TOKEN};
        let up = taji_brokerage::egress::harness::Upstream::start().await;
        let rpc = |result: serde_json::Value| {
            json!({"jsonrpc": "2.0", "id": 1, "result": result}).to_string()
        };
        let grant = json!({"access_token": "access-1", "expires_in": 3600, "token_type": "Bearer"});
        up.answer(200, &grant.to_string()).await;
        up.answer(200, &rpc(json!({"protocolVersion": "2025-06-18"})))
            .await;
        up.answer(200, "").await;
        let listed = json!({"structuredContent": {"data": {"accounts": [{
            "account_number": "RA-TEST", "type": "cash", "agentic_allowed": true,
        }]}}});
        up.answer(200, &rpc(listed)).await;
        let hub = crate::hub::Hub::new(Vec::new(), tokio::runtime::Handle::current());
        let (_, login) = taji_brokerage::egress::harness::fixed(
            taji_robinhood::venue().wire(),
            &[CLIENT_ID, REFRESH_TOKEN],
            &[(CLIENT_ID, "client-1"), (REFRESH_TOKEN, "refresh-1")],
        );
        let session = McpSession::new(login.clone())
            .at_endpoint(&up.http())
            .listed();
        let row = Bind {
            env: Env::Live,
            account: "robinhood_live_test",
            owns: &|number| number == "RA-TEST",
            tail: "TEST",
            login,
        };
        let bound = taji_robinhood::venue::Arm
            .bind(&hub.cx(taji_robinhood::provider()), row)
            .await
            .expect("a live row binds");
        assert_eq!(&bound.login, &session.login().id().to_string());
    }

    #[tokio::test]
    async fn the_agentic_venue_has_no_paper_arm() {
        let dir = tempfile::tempdir().unwrap();
        let hub = crate::hub::Hub::new(Vec::new(), tokio::runtime::Handle::current());
        let refused = venue_arm(
            &hub,
            taji_robinhood::venue(),
            Env::Paper,
            dir.path(),
            None,
            PAPER_ROW,
            "hash",
            "0000",
        )
        .await
        .err()
        .expect("paper is refused before any network");
        assert!(
            matches!(&refused, BindError::Never(VendorError::Config(why)) if why == "robinhood-agentic has no paper"),
            "{refused:?}"
        );
    }

    /// Without an `alpaca-live` record the live arm refuses before any network
    /// call — and a `.env` beside it, which serves paper, never serves live.
    #[tokio::test]
    async fn the_live_arm_refuses_without_a_stored_credential() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(".env"),
            "ALPACA_API_KEY=fake-key\nALPACA_API_SECRET=fake-secret\n",
        )
        .unwrap();
        let (hub, binds) = crate::hub::tests::counted_alpaca_hub();
        assert!(matches!(
            venue_arm(
                &hub,
                taji_alpaca::venue(),
                Env::Live,
                dir.path(),
                None,
                LIVE_ROW,
                "a-hash",
                "8765",
            )
            .await,
            Err(BindError::Later(VendorError::NoStoredCredentials))
        ));
        assert_eq!(binds(), 0, "bind never called");
    }

    /// Without a `tradestation` sign-in the live arm refuses before any
    /// network call.
    #[tokio::test]
    async fn the_live_ts_arm_refuses_without_a_stored_credential() {
        let dir = tempfile::tempdir().unwrap();
        let hub = crate::hub::Hub::new(Vec::new(), tokio::runtime::Handle::current());
        assert!(matches!(
            venue_arm(
                &hub,
                taji_tradestation::venue(),
                Env::Live,
                dir.path(),
                None,
                LIVE_ROW,
                "a-hash",
                "8765",
            )
            .await,
            Err(BindError::Later(VendorError::NoStoredCredentials))
        ));
    }

    /// The paper arm's whole construction path is reachable and refuses BEFORE
    /// any network call when the machine holds no credential — the fail-closed
    /// direction, and the reason a hermetic build can link this arm at all.
    #[tokio::test]
    async fn the_paper_arm_refuses_without_a_stored_credential() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, binds) = crate::hub::tests::counted_alpaca_hub();
        assert!(matches!(
            venue_arm(
                &hub,
                taji_alpaca::venue(),
                Env::Paper,
                dir.path(),
                None,
                PAPER_ROW,
                "a-hash",
                "TEST",
            )
            .await,
            Err(BindError::Later(VendorError::NoStoredCredentials))
        ));
        assert_eq!(binds(), 0, "bind never called");
    }

    /// Alpaca binds through the arm the hub registered, refusing before any
    /// network call with no credential, and live never on `.env`'s paper pair.
    #[tokio::test]
    async fn alpaca_binds_through_its_registered_arm() {
        let hub = crate::hub::Hub::new(Vec::new(), tokio::runtime::Handle::current());
        let empty = tempfile::tempdir().unwrap();
        assert!(matches!(
            venue_arm(
                &hub,
                taji_alpaca::venue(),
                Env::Paper,
                empty.path(),
                None,
                PAPER_ROW,
                "a-hash",
                "TEST"
            )
            .await,
            Err(BindError::Later(VendorError::NoStoredCredentials))
        ));
        let paper = tempfile::tempdir().unwrap();
        std::fs::write(
            paper.path().join(".env"),
            "ALPACA_API_KEY=fake-key\nALPACA_API_SECRET=fake-secret\n",
        )
        .unwrap();
        assert!(matches!(
            venue_arm(
                &hub,
                taji_alpaca::venue(),
                Env::Live,
                paper.path(),
                None,
                LIVE_ROW,
                "a-hash",
                "8765"
            )
            .await,
            Err(BindError::Later(VendorError::NoStoredCredentials))
        ));
    }

    /// An arm of a registered venue, its id and facts the test's: counts its
    /// binds and hands back the arm it holds.
    struct Handing(
        &'static str,
        &'static VenueFacts,
        std::sync::atomic::AtomicUsize,
        Mutex<Option<BoundArm>>,
    );

    impl Handing {
        fn new(id: &'static str, facts: &'static VenueFacts) -> Arc<Self> {
            Arc::new(Self(id, facts, Default::default(), Mutex::default()))
        }

        fn binds(&self) -> usize {
            self.2.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    #[async_trait::async_trait]
    impl VenueArm for Handing {
        fn id(&self) -> &'static str {
            self.0
        }
        async fn bind(&self, _: &Cx, _: Bind<'_>) -> Result<Bound, BindError> {
            self.2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let arm = (self.3.lock().unwrap().take()).expect("one bind");
            Ok(Bound {
                arm,
                login: format!("{}-login", self.0),
            })
        }
        fn facts(&self) -> &'static VenueFacts {
            self.1
        }
    }

    /// A hub booted over `arm` alone, its vault in `dir` sealing a pair under
    /// `arm`'s id.
    fn handing_hub(
        dir: &std::path::Path,
        arm: Arc<Handing>,
    ) -> (Arc<crate::hub::Hub>, Arc<taji_secrets::UnlockedVault>) {
        let pass = Arc::new(
            taji_secrets::VaultHandle::open(dir)
                .and_then(|h| h.unlock(&taji_secrets::SecretBytes::new(b"a-test-vault".to_vec())))
                .unwrap(),
        );
        assert!(taji_secrets::pair::store(
            Some(&pass),
            arm.0,
            "a-key",
            "not-a-secret"
        ));
        let config = crate::config::TradingConfig {
            state_dir: dir.to_path_buf(),
            vault: Some(pass.clone()),
            egress: taji_brokerage::egress::Egress::new(),
            accounts: Vec::new(),
            reconcile_cadence: std::time::Duration::from_secs(1),
            seat_gates: Vec::new(),
            signed_holds: Vec::new(),
            carry: None,
        };
        let vendors = crate::hub::Vendors::of(Vec::new(), vec![arm]);
        let hub = crate::hub::Hub::boot(&config, tokio::runtime::Handle::current(), &vendors);
        (hub, pass)
    }

    /// A venue known by registration alone binds through its arm: one bind,
    /// queued once on its login's write slot.
    #[tokio::test]
    async fn a_registered_venue_binds_through_its_arm_once() {
        static KEYED: VenueFacts = VenueFacts {
            name: "Keyed",
            handle: "keyed",
            records: &[(Env::Paper, "keyed")],
            ..VenueFacts::NONE
        };
        let dir = tempfile::tempdir().unwrap();
        let arm = Handing::new("keyed", &KEYED);
        let (hub, pass) = handing_hub(dir.path(), arm.clone());
        // The plugin's other half: the provider of its word.
        ProviderId::register("keyed").unwrap();
        let venue = Venue::from_wire("keyed").expect("registered with its arm");
        *arm.3.lock().unwrap() = Some(crate::config::Armed::sim(&hub).0);
        let row = crate::accounts::mint(
            dir.path(),
            None,
            crate::Brokerage::of(venue),
            false,
            "KEYEDEXAMPLE",
            "",
            "keyed",
        )
        .unwrap();
        assert_eq!(row.id, "keyed_paper_mple");
        let bound = venue_arm(
            &hub,
            venue,
            Env::Paper,
            dir.path(),
            Some(&pass),
            &row.id,
            &row.hash,
            &row.tail,
        )
        .await;
        let _armed = bound.unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(arm.binds(), 1);
        // The slot table's, the queued arm's and this one.
        assert_eq!(Arc::strong_count(&write_slot("keyed-login")), 3);
    }

    /// A registered venue with no provider of its word binds on a [`Cx`] of
    /// its own.
    #[tokio::test]
    async fn a_venue_with_no_provider_binds() {
        static UNSOURCED: VenueFacts = VenueFacts {
            name: "Unsourced",
            handle: "unsourced",
            records: &[(Env::Paper, "unsourced")],
            ..VenueFacts::NONE
        };
        let dir = tempfile::tempdir().unwrap();
        let arm = Handing::new("unsourced", &UNSOURCED);
        let (hub, pass) = handing_hub(dir.path(), arm.clone());
        *arm.3.lock().unwrap() = Some(crate::config::Armed::sim(&hub).0);
        let venue = Venue::from_wire("unsourced").expect("registered with its arm");
        assert_eq!(crate::venues::provider(venue), None);
        let bound = venue_arm(
            &hub,
            venue,
            Env::Paper,
            dir.path(),
            Some(&pass),
            "a-row",
            "a-hash",
            "TEST",
        )
        .await;
        let _armed = bound.unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(arm.binds(), 1);
    }

    /// An ibkr row's pair is admitted toward no host, its Gateway's address
    /// and client id revealed to the arm as values.
    #[tokio::test]
    async fn an_ibkr_login_reaches_no_host_and_reveals_its_gateway() {
        let dir = tempfile::tempdir().unwrap();
        let pass = Arc::new(
            taji_secrets::VaultHandle::open(dir.path())
                .and_then(|h| h.unlock(&taji_secrets::SecretBytes::new(b"a-test-vault".to_vec())))
                .unwrap(),
        );
        assert!(taji_secrets::pair::store(
            Some(&pass),
            "ibkr",
            "127.0.0.1:4002",
            "7"
        ));
        let hub = crate::hub::Hub::new(Vec::new(), tokio::runtime::Handle::current());
        let login = (hub.admit_pair(
            taji_ibkr::venue(),
            Env::Paper,
            "a-row",
            dir.path(),
            Some(&pass),
        ))
        .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(login.reveal("key").unwrap().as_str(), "127.0.0.1:4002");
        assert_eq!(login.reveal("secret").unwrap().as_str(), "7");
        assert!(login.reveal("env").is_err());
        assert_eq!(taji_ibkr::venue::Arm::default().reason("a-row"), None);
    }

    /// An arm whose id is a provider's word that is no venue is refused unless
    /// its plugin registers that source; a refused plugin's arm ids, here one
    /// refused for its handle, never resolve as venues.
    #[test]
    fn a_refused_arm_names_no_venue() {
        static PLAIN: VenueFacts = VenueFacts {
            name: "Plain",
            handle: "plain",
            ..VenueFacts::NONE
        };
        static BAD_HANDLE: VenueFacts = VenueFacts {
            name: "Orphan",
            handle: "Not-A-Handle",
            ..VenueFacts::NONE
        };
        let provider = (crate::hub::seats().into_iter())
            .map(|(p, _)| p.wire())
            .find(|id| crate::venues::provider_only(id))
            .expect("a provider that is no venue");
        let refused = crate::hub::Vendors::default().add(
            Vec::new(),
            vec![Handing::new(provider, &PLAIN)],
            Vec::new(),
        );
        assert_eq!(
            refused,
            Err(format!(
                "venue {provider}: {provider} is a data provider's word"
            ))
        );
        assert_eq!(Venue::from_wire(provider), None);

        let refused = crate::hub::Vendors::default().add(
            Vec::new(),
            vec![Handing::new("orphan", &BAD_HANDLE)],
            Vec::new(),
        );
        assert!(refused.is_err());
        assert_eq!(Venue::from_wire("orphan"), None);
    }

    /// The arm holds both names: Taji's label is what the root addresses every
    /// call with, and the venue's own id — sealed by the sign-in, and the only
    /// word `brokerage/accounts/{}/…` accepts — is what the request routes on.
    /// `TsEquityBroker` exposes no accessor and a call for the label would
    /// reach the venue, so the assertion rides `check_account` through
    /// `ExecutionOps` on a FOREIGN label: the refusal names the label this arm
    /// answers for, and it refuses before any request leaves the process. That
    /// the URL then carries the venue id is
    /// `taji_tradestation::equity_broker`'s own test.
    #[tokio::test]
    async fn the_tradestation_arm_takes_the_label_and_routes_on_the_venue_id() {
        let cx = crate::hub::Hub::new(Vec::new(), tokio::runtime::Handle::current())
            .cx_of("tradestation");
        let dir = tempfile::tempdir().unwrap();
        let id = taji_secrets::ProviderId::new(taji_tradestation::venue().wire()).unwrap();
        let pass = Arc::new(
            taji_secrets::VaultHandle::open(dir.path())
                .and_then(|h| h.unlock(&taji_secrets::SecretBytes::new(b"a-test-vault".to_vec())))
                .unwrap(),
        );
        assert!(taji_secrets::oauth::store(
            Some(&pass),
            &id,
            &taji_secrets::oauth::OAuthRecord {
                env: "paper".to_string(),
                client_id: "declaration-only".to_string(),
                client_secret: "declaration-only".to_string(),
                refresh_token: "declaration-only".to_string(),
                access_token: String::new(),
                expires_at_unix: 0,
                account: "SIM1234567M".to_string(),
                redirect_uri: String::new(),
                issued_at_unix: 0,
            }
        ));
        let record =
            taji_secrets::oauth::read(dir.path(), &id, Some(&pass)).expect("the record reads back");
        let egress = taji_brokerage::egress::Egress::new();
        let login = creds::admit_oauth(&egress, "tradestation", PAPER_ROW, &record, &[]);

        let (ops, _reads, _) = taji_tradestation::venue::arm(
            &cx,
            login,
            Env::Paper,
            PAPER_ROW,
            "SIM1234567M",
            "margin",
            None,
        )
        .expect("the arm builds")
        .arm;
        let err = ops
            .positions("token", LIVE_ROW)
            .await
            .expect_err("a label this arm was not built for is not answered")
            .to_string();
        assert!(
            err.contains(PAPER_ROW),
            "the arm answers for something other than the label the root passed: {err}"
        );
    }

    /// A venue's refusal that names the account, by number and by the hash its
    /// path carries, reaches the kernel with the last four of each.
    #[tokio::test]
    async fn a_bound_arms_error_names_an_account_by_its_last_four() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/trader/v1/accounts/accountNumbers"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"accountNumber": "55501234", "hashValue": "HASHOFTHEACCOUNT"},
            ])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(403)
                    .set_body_string("account 55501234 at /accounts/HASHOFTHEACCOUNT is closed"),
            )
            .with_priority(9)
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let pass = schwab_sealed(dir.path(), "named-refresh");
        let hub = schwab_hub(&server).await;
        let bound = schwab_bound(&hub, (dir.path(), &pass), "55501234", &server)
            .await
            .expect("the arm binds");
        let (ops, reads, _) = queued(bound);
        for e in [
            ops.positions("t", "schwab_live_1234").await.map(|_| ()),
            ops.order_status("t", "1").await.map(|_| ()),
            reads.money("schwab_live_1234").await.map(|_| ()),
        ] {
            let e = e.expect_err("the venue refuses").to_string();
            assert!(
                e.contains("account ****1234 at /accounts/****OUNT is closed"),
                "{e}"
            );
        }
    }

    /// Two Schwab rows off one sign-in hold its one write slot (wiremock,
    /// never the vendor).
    #[tokio::test]
    async fn two_schwab_rows_on_one_sign_in_share_its_write_slot() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/trader/v1/accounts/accountNumbers"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"accountNumber": "00001234", "hashValue": "HASH-A"},
                {"accountNumber": "00005678", "hashValue": "HASH-B"},
            ])))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let pass = schwab_sealed(dir.path(), "queue-refresh");
        let hub = schwab_hub(&server).await;
        let mut arms = Vec::new();
        let mut logins = Vec::new();
        for number in ["00001234", "00005678"] {
            let bound = schwab_bound(&hub, (dir.path(), &pass), number, &server)
                .await
                .expect("the arm binds");
            logins.push(bound.login.clone());
            arms.push(queued(bound).0);
        }
        assert_eq!(logins[0], logins[1], "one sign-in, one login");
        let slot = write_slot(&logins[0]);
        // The map's, each arm's, and this one.
        assert_eq!(Arc::strong_count(&slot), 2 + arms.len());
    }

    /// The hub's client and the arm off one sign-in draw on one budget set:
    /// a 429 on the hub's quote holds the market budget, and the arm's tier
    /// probe at bind is refused unsent (wiremock, never the vendor).
    #[tokio::test]
    async fn the_arm_and_the_hub_share_one_budget_set_per_login() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/trader/v1/accounts/accountNumbers"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"accountNumber": "00001234", "hashValue": "HASH-A"},
            ])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/quotes"))
            .respond_with(ResponseTemplate::new(429))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path(taji_schwab::auth::TOKEN_PATH))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "test-access", "expires_in": 1800,
            })))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let pass = schwab_sealed(dir.path(), "budget-refresh");
        let row = crate::accounts::mint(
            dir.path(),
            None,
            crate::Brokerage::of(taji_schwab::venue()),
            true,
            "00001234",
            "",
            "schwab",
        )
        .expect("the row");
        let config = crate::config::TradingConfig {
            state_dir: dir.path().to_path_buf(),
            vault: Some(pass.clone()),
            egress: taji_brokerage::egress::Egress::new(),
            accounts: vec![crate::config::AccountConfig {
                account: row.id.clone(),
                arm: row.arm(),
                hash: String::new(),
                tail: String::new(),
            }],
            reconcile_cadence: std::time::Duration::from_secs(1),
            seat_gates: Vec::new(),
            signed_holds: Vec::new(),
            carry: None,
        };
        let schwab = Arc::new(taji_schwab::source::Schwab::at(&server.uri()));
        let seats: Vec<Arc<dyn crate::hub::plugin::Source>> = vec![schwab.clone()];
        let seated = crate::hub::Hub::boot(
            &config,
            tokio::runtime::Handle::current(),
            &crate::hub::Vendors::of(seats, vec![Arc::new(taji_schwab::venue::Arm)]),
        );
        let (hub, _) = schwab
            .seated(&seated.cx(taji_schwab::provider()))
            .expect("seated");
        assert!(matches!(
            hub.get("/marketdata/v1/quotes", &[]).await,
            Err(taji_schwab::SchwabError::RateLimited(_))
        ));
        schwab_bound(&seated, (dir.path(), &pass), "00001234", &server)
            .await
            .expect("the arm binds");
        let login = (seated.egress().login("schwab", &row.id)).expect("the row's login");
        assert!(Arc::ptr_eq(
            hub.limits(),
            &taji_schwab::auth::limits(&login)
        ));
        let record = taji_secrets::oauth::read(
            dir.path(),
            &taji_secrets::ProviderId::new("schwab").unwrap(),
            Some(&pass),
        )
        .expect("sealed");
        let other = taji_secrets::oauth::OAuthRecord {
            refresh_token: "another-refresh".to_string(),
            ..record
        };
        let other = creds::admit_oauth(seated.egress(), "schwab", "other", &other, &[]);
        assert!(!Arc::ptr_eq(
            hub.limits(),
            &taji_schwab::auth::limits(&other)
        ));
    }

    /// A sealed Schwab sign-in binds the row whose hash names a listed
    /// account (wiremock, never the vendor), reads its positions, cancels by
    /// DELETE and refuses an exercise with nothing sent; a hash nothing lists
    /// is refused naming the row's tail.
    #[tokio::test]
    async fn the_schwab_arm_binds_the_listed_account_and_cancels_by_delete() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/trader/v1/accounts/accountNumbers"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"accountNumber": "00001234", "hashValue": "HASH-A"},
            ])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/trader/v1/accounts/HASH-A"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "securitiesAccount": {"type": "CASH", "positions": [], "currentBalances": {
                    "liquidationValue": 12.34, "cashAvailableForTrading": 12.34}},
            })))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let pass = schwab_sealed(dir.path(), "test-refresh");
        let hub = schwab_hub(&server).await;
        let at = (dir.path(), &pass);
        let (ops, reads, wake) = schwab_bound(&hub, at, "00001234", &server)
            .await
            .expect("the arm binds")
            .arm;
        assert!(wake.is_some());
        assert_eq!(ops.broker_id(), "schwab");
        assert!(
            ops.positions("", "schwab_live_0000")
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(reads.money("").await.unwrap().equity, "12.34");
        Mock::given(method("DELETE"))
            .and(path("/trader/v1/accounts/HASH-A/orders/1"))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&server)
            .await;
        ops.cancel_order("", "1").await.expect("cancelled");
        let caps = ops.capabilities();
        assert!(caps.equity.trade && caps.option.trade && !caps.future.trade);
        let before = server.received_requests().await.unwrap().len();
        let refused = ops
            .exercise(
                "",
                &taji_brokerage::ExerciseRequest {
                    account: "schwab_live_0000".into(),
                    contract: "AAPL  251219C00200000".into(),
                    qty: None,
                    action: taji_brokerage::ExerciseAction::Exercise,
                    force: false,
                },
            )
            .await
            .unwrap_err();
        assert!(
            refused.to_string().contains("does not send an exercise"),
            "{refused}"
        );
        assert_eq!(server.received_requests().await.unwrap().len(), before);
        let Err(err) = schwab_bound(&hub, at, "00009999", &server).await else {
            panic!("an unlisted account bound");
        };
        assert_eq!(err.to_string(), "config: account 9999 not listed");
        let Err(err) = venue_arm(
            &hub,
            taji_schwab::venue(),
            Env::Paper,
            dir.path(),
            Some(&pass),
            "x",
            "a-hash",
            "0000",
        )
        .await
        else {
            panic!("a paper schwab row bound");
        };
        assert!(matches!(err, BindError::Never(_)), "{err:?}");
        let err = err.error();
        assert!(err.to_string().contains("schwab has no paper"), "{err}");
    }

    /// A `futures` account's arm is `TsFuturesBroker`: it declares that
    /// adapter's futures, and it is scoped to the row's LABEL, not the venue
    /// number — a foreign label is refused before any request, naming the label
    /// the arm answers for. (The own label's call would mint a token against the
    /// venue's sign-in host; that it then reads the number's URL is
    /// `futures_broker`'s `positions_answers_the_label_and_reads_the_venue_account`.)
    #[tokio::test]
    async fn a_futures_account_arms_the_futures_adapter() {
        let cx = crate::hub::Hub::new(Vec::new(), tokio::runtime::Handle::current())
            .cx_of("tradestation");
        let (ops, _reads, _) = taji_tradestation::venue::arm(
            &cx,
            declared_login(),
            Env::Paper,
            PAPER_ROW,
            "SIM1234567F",
            "futures",
            None,
        )
        .expect("the arm builds")
        .arm;
        assert_eq!(
            serde_json::to_value(ops.capabilities()).unwrap(),
            serde_json::to_value(taji_tradestation::futures_broker::ts_futures_capabilities())
                .unwrap()
        );
        let err = ops
            .positions("token", LIVE_ROW)
            .await
            .expect_err("a label this arm was not built for is not answered")
            .to_string();
        assert!(
            err.contains(&format!("{PAPER_ROW:?}")) && !err.contains("SIM1234567F"),
            "the arm is scoped to the row label, not the venue number: {err}"
        );
    }

    /// TradeStation keeps futures in their own accounts: a `margin` or `cash`
    /// row declares no future and no future option, and its `classes` say so.
    #[tokio::test]
    async fn a_margin_account_trades_no_future() {
        let cx = crate::hub::Hub::new(Vec::new(), tokio::runtime::Handle::current())
            .cx_of("tradestation");
        for kind in ["margin", "cash"] {
            let (ops, _reads, _) = taji_tradestation::venue::arm(
                &cx,
                declared_login(),
                Env::Paper,
                PAPER_ROW,
                "1234567",
                kind,
                None,
            )
            .expect("the arm builds")
            .arm;
            let classes = Declared::of(ops.as_ref()).classes;
            assert_eq!(
                classes,
                [InstrumentClass::Equity, InstrumentClass::Option],
                "{kind}"
            );
        }
    }

    fn ts_record() -> taji_secrets::oauth::OAuthRecord {
        taji_secrets::oauth::OAuthRecord {
            env: "paper".to_string(),
            client_id: "declaration-only".to_string(),
            client_secret: "declaration-only".to_string(),
            refresh_token: "declaration-only".to_string(),
            access_token: String::new(),
            expires_at_unix: 0,
            account: "1234567".to_string(),
            redirect_uri: String::new(),
            issued_at_unix: 0,
        }
    }

    fn declared_login() -> Login {
        taji_tradestation::venue::ts_holding(&[])
    }

    /// Two rows off one sign-in are one login, and the arms `taji_tradestation::venue::arm`
    /// builds for them share its write slot; another sign-in's arm has its own.
    /// The logins are granted no host, so nothing the arms start leaves the process.
    #[tokio::test]
    async fn two_accounts_on_one_login_share_its_write_slot() {
        let cx = crate::hub::Hub::new(Vec::new(), tokio::runtime::Handle::current())
            .cx_of("tradestation");
        let egress = taji_brokerage::egress::Egress::new();
        let other = taji_secrets::oauth::OAuthRecord {
            refresh_token: "another-sign-in".to_string(),
            ..ts_record()
        };
        let arm = |row: &str, number: &str, record: &taji_secrets::oauth::OAuthRecord| {
            let login = creds::admit_oauth(&egress, "tradestation", row, record, &[]);
            let id = login.id().to_string();
            let bound =
                taji_tradestation::venue::arm(&cx, login, Env::Paper, row, number, "margin", None)
                    .expect("the arm builds");
            (id, write_slot(&bound.login))
        };
        let (id, one) = arm(PAPER_ROW, "1234567", &ts_record());
        assert!(Arc::ptr_eq(&one, &write_slot(&id)), "keyed on the login id");
        let (_, two) = arm(LIVE_ROW, "7654321", &ts_record());
        assert!(Arc::ptr_eq(&one, &two), "one login, one slot");
        let (_, another) = arm("ts_paper_other", "1234567", &other);
        assert!(!Arc::ptr_eq(&one, &another), "another login, its own slot");
    }

    #[tokio::test]
    async fn a_bound_arm_writes_through_its_logins_slot_once() {
        let login = "a-bound-arm\nits-own-login";
        let hub = crate::hub::Hub::new(Vec::new(), tokio::runtime::Handle::current());
        let _arm = queued(Bound {
            arm: crate::config::Armed::sim(&hub).0,
            login: login.to_string(),
        });
        // The map's, the arm's, and this one.
        assert_eq!(Arc::strong_count(&write_slot(login)), 3);
    }

    /// Only a pin is a refusal no retry binds; the paperless arms say so themselves.
    #[test]
    fn a_pin_never_binds_and_any_other_refusal_may() {
        let never = |e| matches!(BindError::from(e), BindError::Never(_));
        assert!(never(TradingError::PaperPin("live".into())));
        assert!(never(TradingError::LivePin("paper".into())));
        assert!(!never(TradingError::Config("down".into())));
        assert!(!never(TradingError::NoStoredCredentials));
    }

    /// Every arm off one sign-in holds that sign-in's one set of budgets.
    #[tokio::test]
    async fn two_accounts_on_one_sign_in_share_its_budgets() {
        let cx = crate::hub::Hub::new(Vec::new(), tokio::runtime::Handle::current())
            .cx_of("tradestation");
        let egress = taji_brokerage::egress::Egress::new();
        let record = taji_secrets::oauth::OAuthRecord {
            refresh_token: "two-accounts-share-budgets".to_string(),
            ..ts_record()
        };
        let login = |row| creds::admit_oauth(&egress, "tradestation", row, &record, &[]);
        let (first, second) = (login(PAPER_ROW), login(LIVE_ROW));
        let limits = taji_tradestation::auth::limits(&first);
        let held = || Arc::strong_count(&limits);
        let before = held();
        let one = taji_tradestation::venue::arm(
            &cx,
            first,
            Env::Paper,
            PAPER_ROW,
            "1234567",
            "margin",
            None,
        )
        .unwrap()
        .arm;
        let by_one = held() - before;
        let two = taji_tradestation::venue::arm(
            &cx,
            second,
            Env::Paper,
            LIVE_ROW,
            "7654321",
            "margin",
            None,
        )
        .unwrap()
        .arm;
        assert!(
            by_one > 0,
            "the first arm holds none of the sign-in's budgets"
        );
        assert_eq!(
            held() - before,
            2 * by_one,
            "the second arm holds the same set as the first"
        );
        drop((one, two));
    }

    /// Each Alpaca login once by its key's last four, the declarations' never;
    /// with a hub, each TradeStation login a client drew on once by its client
    /// id's last four; a per-process set once as `process`, and only where the
    /// hub links it.
    #[tokio::test]
    async fn rate_limits_lists_each_login_once() {
        use taji_tradestation::auth::{CLIENT_ID, CLIENT_SECRET, REFRESH_TOKEN};
        let pair = [("key", "PKRATE00000000"), ("secret", "s")];
        let login = taji_brokerage::egress::harness::fixed("alpaca", &["key"], &pair).1;
        let limits = taji_alpaca::ratelimit::limits(&login);
        limits
            .admit(
                taji_brokerage::queue::Kind::Read,
                taji_alpaca::ratelimit::Scope::Data,
            )
            .unwrap();
        let _ = declaration_only_alpaca();
        let decl_pair = [("key", "declaration-only"), ("secret", "s")];
        let _decl = AlpacaEquityBroker::new(
            AlpacaHttpClient::new(
                PAPER_TRADING_URL.to_string(),
                taji_brokerage::egress::harness::fixed("alpaca", &["key"], &decl_pair).1,
                HTTP_TIMEOUT_SECS,
                Arc::default(),
            )
            .expect("the client builds"),
            "PA-TEST".to_string(),
        );
        let sign_in = [
            (CLIENT_ID, "CID-LISTONCE"),
            (CLIENT_SECRET, "CS-TEST"),
            (REFRESH_TOKEN, "RT-TEST"),
        ];
        let identity = [CLIENT_ID, REFRESH_TOKEN];
        let ts = taji_brokerage::egress::harness::fixed("tradestation", &identity, &sign_in).1;
        let _drawn = taji_tradestation::auth::limits(&ts);
        let all = rate_limits(None);
        assert!(
            !all.iter()
                .any(|row| row.provider == taji_databento::provider())
        );

        let hub = crate::hub::Hub::quiet_delayed_beside(
            tokio::runtime::Handle::current(),
            &[taji_databento::provider()],
        );
        let all = rate_limits(Some(&hub));
        let alpaca: Vec<_> = (all.iter())
            .filter(|row| row.provider == taji_alpaca::provider())
            .collect();
        assert!(alpaca.iter().all(|row| !row.login.is_empty()));
        assert!(alpaca.iter().all(|row| row.login != "ONLY"));
        let mine: Vec<_> = alpaca.iter().filter(|row| row.login == "0000").collect();
        assert_eq!(mine.len(), 1);
        let scopes: Vec<_> = (mine[0].limits.iter())
            .map(|s| (s.name.as_str(), s.used))
            .collect();
        assert_eq!(scopes, [("trading", 0), ("clock", 0), ("data", 1)]);
        // A label no other test's client id ends in: the budgets are per process.
        let drawn = (all.iter())
            .filter(|row| row.provider == taji_tradestation::provider() && row.login == "ONCE");
        assert_eq!(drawn.count(), 1, "one login, one row");
        let databento: Vec<_> = (all.iter())
            .filter(|row| row.provider == taji_databento::provider())
            .collect();
        assert_eq!(databento.len(), 1, "a per-process set is one row");
        assert_eq!(databento[0].login, "process");
        assert_eq!(databento[0].limits.len(), 6);
    }

    /// Two accounts on one Alpaca key draw one set of budgets; another key
    /// its own.
    #[test]
    fn two_alpaca_accounts_on_one_key_share_its_budgets() {
        let egress = taji_brokerage::egress::Egress::new();
        let limits = |row, key| {
            let login = creds::admit_pair(&egress, "alpaca", row, Env::Paper, key, "s", &[], &[]);
            taji_alpaca::ratelimit::limits(&login)
        };
        let one = limits("alpaca_paper_test_1", "key-shared");
        assert!(Arc::ptr_eq(
            &one,
            &limits("alpaca_paper_test_2", "key-shared")
        ));
        assert!(!Arc::ptr_eq(
            &one,
            &limits("alpaca_paper_test_3", "key-other")
        ));
    }

    /// Every adapter an arm constructs is on its row's host: `taji_tradestation::venue::arm`
    /// refuses through `assert_ts_env` when any constructor ignores `ts_env`.
    #[tokio::test]
    async fn ts_env_pins_both_directions() {
        let cx = crate::hub::Hub::new(Vec::new(), tokio::runtime::Handle::current())
            .cx_of("tradestation");
        for env in [Env::Paper, Env::Live] {
            for kind in ["margin", "futures"] {
                if let Err(e) = taji_tradestation::venue::arm(
                    &cx,
                    declared_login(),
                    env,
                    PAPER_ROW,
                    "1234567",
                    kind,
                    None,
                ) {
                    panic!("{env:?} {kind} arm: {e}");
                }
            }
        }
        assert!(
            taji_tradestation::venue::ts_accounts_url(Env::Live)
                .starts_with("https://api.tradestation.com/")
        );
        assert!(
            taji_tradestation::venue::ts_accounts_url(Env::Paper)
                .starts_with("https://sim-api.tradestation.com/")
        );
    }

    #[tokio::test]
    async fn a_tradestation_kind_outside_the_allow_list_is_not_armed() {
        let cx = crate::hub::Hub::new(Vec::new(), tokio::runtime::Handle::current())
            .cx_of("tradestation");
        assert!(matches!(
            taji_tradestation::venue::arm(&cx, declared_login(), Env::Live, PAPER_ROW, "1234567", "dvp", None),
            Err(VendorError::Config(m)) if m == "tradestation dvp accounts are not armed"
        ));
    }

    #[test]
    fn the_sim_arm_binds_under_the_name_stadium_reserves() {
        let (sim, ops) = sim_arm(None, None).expect("sim arm constructs");
        assert_eq!(ops.broker_id(), SIM_BROKER_NAME);
        assert_eq!(
            Arc::as_ptr(&sim) as *const u8,
            Arc::as_ptr(&ops) as *const u8,
            "the reseed handle and the traded handle must be one allocation"
        );
    }
}

/// Which one call the double refuses. `Replace` and `NotInPlace` are
/// `ReplaceOutcome::NotReplaceable`, the refusal the drag's cancel + place
/// fallback may follow; `ReplaceRefused` is the venue refusing the new terms;
/// `Place` is the venue refusing the POST itself, which is what an Alpaca 403
/// on an entry slice is.
#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refuses {
    /// Nothing refused: a [`Refusing::gated`] double's gate alone.
    Nothing,
    Place,
    /// The POST of a protective group alone: a venue that holds none.
    Group,
    /// The PATCH refused for the order's state, as Alpaca refuses one
    /// `accepted` outside regular hours.
    Replace,
    /// The PATCH refused for its new terms, in these words.
    ReplaceRefused(&'static str),
    /// The PATCH, unsent: a venue that cannot move this shape.
    UnsentReplace,
    /// [`Self::UnsentReplace`] for the PATCH naming this price alone.
    UnsentReplaceAt(rust_decimal::Decimal),
    /// Every PATCH answered `NotInPlace`: a venue that cannot move the order
    /// or its leg in place, before or after the fill.
    NotInPlace,
    /// [`Self::NotInPlace`], and an OCO's POST naming this price refused.
    NotInPlaceAndPairAt(rust_decimal::Decimal),
    /// Nothing refused; the venue's order words lack `oco` in every class.
    NoOco,
    /// The venue declares an option market order, which the sim under it still
    /// refuses.
    OptionMarket,
    /// The PATCH lost on the network: the venue's outcome is unknown
    /// (`Unresolved`).
    LostReplace,
    /// The PATCH naming this price alone; every other moves.
    ReplaceAt(rust_decimal::Decimal),
    /// The PATCH, and any POST naming this price: Alpaca refusing a stop
    /// above the market by its price, both ways.
    ReplaceAndPlaceAt(rust_decimal::Decimal),
    /// A plain market order: a close the venue answers 403.
    Market,
    /// A plain market sell: a long's close the venue answers 403, while a
    /// market buy fills.
    MarketSell,
    /// A plain market order whose connection failed before it was written.
    UnsentMarket,
    /// A plain market order whose POST is ambiguous: the venue took it, but
    /// the adapter cannot say so (`AckedUnconfirmed`). No read confirms it;
    /// the refresh pass finds it.
    UnconfirmedMarket,
    /// A plain market order answered `AckedUnconfirmed` that the venue never
    /// took: reconcile finds no row to adopt.
    LostMarket,
    /// [`Self::LostMarket`] for a plain market sell alone: a market buy fills.
    LostMarketSell,
    /// A plain market order whose POST answers `Auth`, which the stadium
    /// passes on as a brokerage error: the venue may hold it.
    AuthMarket,
    /// [`Self::AuthMarket`] for a plain market sell alone: a market buy fills.
    AuthMarketSell,
    /// A plain market sell the venue takes, then rejects on its first read;
    /// a market buy fills.
    RejectedMarketSell,
    /// [`Self::MarketSell`], and every protective group POST after the first
    /// refused: a venue that took a pair once and will not again. Needs
    /// [`Refusing::gated`], whose record counts the POSTs.
    MarketSellReseat,
    /// Nothing refused; every POST the sim takes at once, its answer held at
    /// the gate until the test opens it.
    SlowPlace,
    /// The PATCH refused as `Replace`, and every cancel fills the order before
    /// it answers: the venue's cancel-vs-fill race, so the outcome is `FilledInstead`.
    FillOnCancel,
    /// The PATCH refused as `Replace`, and a group's cancel lands just after
    /// its entry fills, taking the exits the fill minted (Tradovate's
    /// `interrupt`): `FilledInstead`, the legs cancelled.
    FillOnCancelTakingExits,
    /// Every PATCH answered `NotInPlace`, and a group's cancel lands just after
    /// its take fills.
    NotInPlaceTakeFillsOnCancel,
    /// The PATCH refused as `Replace`, and every cancel POST fails on the
    /// network: the outcome is `Unresolved`.
    CancelUnresolved,
    /// Nothing refused; every cancel POST is held at the gate until the test
    /// opens it.
    HeldCancel,
    /// The PATCH refused as `Replace`, and every POST held at the gate until
    /// the test opens it.
    HeldPlace,
    /// [`Self::HeldPlace`], and a POST naming this price refused once through.
    HeldPlaceAt(rust_decimal::Decimal),
    /// [`Self::HeldPlace`], and a POST naming this price taken by the venue
    /// but answered ambiguously (`AckedUnconfirmed`).
    UnconfirmedPlaceAt(rust_decimal::Decimal),
    /// The PATCH refused as `Replace`, and a POST naming this price taken by
    /// the venue, then lost on the network (`Network`), never held.
    LostPlaceAt(rust_decimal::Decimal),
    /// The PATCH refused as `Replace`, a POST naming the first price refused,
    /// and a POST naming the second after it taken, then lost on the network.
    /// Needs [`Refusing::gated`], whose record orders the POSTs.
    RefusedThenLostAt(rust_decimal::Decimal, rust_decimal::Decimal),
    /// Every protective group's POST taken by the venue but answered
    /// ambiguously (`AckedUnconfirmed`), and every group's cancel POST failing
    /// on the network (`Unresolved`).
    UnconfirmedGroup,
    /// Nothing refused; every cancel POST fails on the network: the outcome
    /// is `Unresolved`.
    LostCancel,
    /// Nothing refused; a cancel POST is taken and the venue lists the order
    /// `pending_cancel`, as Alpaca does, until the gate's `cancels_land` is
    /// set: the next listing then lists it cancelled.
    PendingCancel,
    /// Nothing refused; an order cancelled had this much filled on its own
    /// leg (an OCO's take) as the cancel landed, which its cancelled status
    /// reports.
    PartialCancel(rust_decimal::Decimal),
    /// Nothing refused; a cumulative venue (one execution under the order id,
    /// its quantity the order's filled so far) lists each order working with
    /// the first quantity filled and, once cancelled, the second.
    CumulativeCancel(rust_decimal::Decimal, rust_decimal::Decimal),
    /// Nothing refused; the venue declares no native pair (Robinhood's
    /// declaration), so every leg over held shares is Taji's to hold.
    NoPairs,
    /// Nothing refused; the venue declares this protection in every class,
    /// and, given them, fills as [`Self::CumulativeCancel`] would.
    Declares(
        taji_brokerage::capabilities::ProtectionCapability,
        Option<(rust_decimal::Decimal, rust_decimal::Decimal)>,
    ),
    /// Nothing refused; a PATCH modifies in place under the same id, as
    /// Tradovate and IBKR do.
    InPlace,
    /// [`Self::InPlace`], and a cancel the venue carries out answers
    /// `TooLate` (Tradovate demo, 2026-10-06).
    InPlaceTooLate,
    /// Every order Taji sends for a held level (`OrderSource::Exit`), 403.
    Exit,
    /// Every order Taji sends for a held level answered `AckedUnconfirmed`,
    /// never taken.
    LostExit,
    /// The sim's matrix at an equity `bracket_depth` of `depth`, and a group
    /// POST naming `refuse_at` refused; nothing else.
    Pairs {
        depth: u8,
        refuse_at: Option<rust_decimal::Decimal>,
    },
}

#[cfg(test)]
impl Refuses {
    /// How the venue fills: [`Self::Declares`]'s fills as their own variant.
    fn fills(self) -> Self {
        match self {
            Self::Declares(_, Some((working, ended))) => Self::CumulativeCancel(working, ended),
            other => other,
        }
    }
}

/// [`Refuses::PartialCancel`]'s or [`Refuses::CumulativeCancel`]'s fill, on
/// the own leg of an order the venue reports cancelled (or, cumulative,
/// working): the instrument and the signed quantity it moved. A cumulative
/// venue's order filled whole reports its fill under the order id too.
#[cfg(test)]
fn filled_at_cancel(
    refuses: Refuses,
    snap: &mut taji_brokerage::execution::OrderSnapshot,
) -> Option<(String, rust_decimal::Decimal)> {
    let refuses = refuses.fills();
    if matches!(refuses, Refuses::CumulativeCancel(..)) && snap.state == "filled" {
        for leg in snap.legs.iter_mut().filter(|leg| leg.order_id.is_none()) {
            let quantity = leg.executions.iter().map(|e| e.quantity).sum();
            if let Some(mut whole) = leg.executions.pop() {
                whole.quantity = quantity;
                whole.execution_id = Some(snap.order_id.clone());
                leg.executions = vec![whole];
            }
        }
        return None;
    }
    let cancelled = snap.state == "canceled";
    let (qty, execution_id) = match refuses {
        Refuses::PartialCancel(qty) if cancelled => (qty, format!("{}-partial", snap.order_id)),
        Refuses::CumulativeCancel(working, ended) if cancelled || snap.cancelable => (
            if cancelled { ended } else { working },
            snap.order_id.clone(),
        ),
        _ => return None,
    };
    let price = snap.asked.as_ref().and_then(|a| a.limit);
    let mut own = snap.legs.iter_mut().filter(|leg| leg.order_id.is_none());
    let (Some(leg), None) = (own.next(), own.next()) else {
        return None;
    };
    if !leg.executions.is_empty() {
        return None;
    }
    leg.executions.push(taji_brokerage::execution::Execution {
        price: leg.price.or(price).unwrap_or_default(),
        quantity: qty,
        timestamp: "2026-07-06T14:31:00Z".into(),
        execution_id: Some(execution_id),
        fee: None,
        fee_in_kind: None,
        corrects: None,
    });
    let signed = match leg.side {
        taji_brokerage::intent::Side::Buy => qty,
        taji_brokerage::intent::Side::Sell => -qty,
    };
    Some((leg.instrument_id.clone(), signed))
}

/// Every stop and limit price `kind` names, a group's legs included.
#[cfg(test)]
fn prices_of(kind: &taji_brokerage::intent::OrderKind) -> Vec<rust_decimal::Decimal> {
    use taji_brokerage::intent;
    let exec = |e: &intent::Exec| match *e {
        intent::Exec::Limit(p) | intent::Exec::Stop(p) => vec![p],
        intent::Exec::StopLimit { stop, limit } => vec![stop, limit],
        _ => Vec::new(),
    };
    kind.entry()
        .map(exec)
        .unwrap_or_default()
        .into_iter()
        .chain(
            kind.tranches()
                .iter()
                .flat_map(|t| [t.take, Some(t.stop.price), t.stop.limit])
                .flatten(),
        )
        .collect()
}

/// The sim arm with exactly one call refused.
///
/// A double rather than a knob because `SimBroker` exposes none: its
/// `replace_order` answers `Unsupported`/`OrderRejected` and `stadium`'s actor
/// mints `NotReplaceable` only from `BrokerageError::NotInPlace`, and its
/// `place_order` accepts every plain equity limit. Everything else forwards, so
/// the path under test is exercised over the same broker every other test uses.
#[cfg(test)]
pub(crate) struct Refusing(Arc<SimBroker>, Refuses, Option<Arc<Gate>>);

/// A PATCH held at the double until the test opens it, each one recorded as
/// it arrives.
#[cfg(test)]
pub(crate) struct Gate {
    pub(crate) open: tokio::sync::Semaphore,
    pub(crate) patches: std::sync::Mutex<Vec<(String, taji_brokerage::amend::ReplaceRequest)>>,
    /// Every POST's kind as it reaches the double, refused or not.
    pub(crate) sent: std::sync::Mutex<Vec<taji_brokerage::intent::OrderKind>>,
    /// Held for write, every listing waits: no refresh pass seats until the
    /// test lets go.
    pub(crate) passes: tokio::sync::RwLock<()>,
    /// Set, every listing fails: no pass reads the venue.
    pub(crate) reads_fail: std::sync::atomic::AtomicBool,
    /// Set, every cancel is answered 429: the venue takes none.
    pub(crate) cancels_limited: std::sync::atomic::AtomicBool,
    /// [`Refuses::PendingCancel`]'s orders the venue is cancelling.
    pub(crate) pending_cancels: std::sync::Mutex<Vec<String>>,
    /// Set, [`Refuses::PendingCancel`]'s pending cancels land.
    pub(crate) cancels_land: std::sync::atomic::AtomicBool,
    /// Set, the next place is answered this error, the venue taking it when `true`.
    pub(crate) next_place: std::sync::Mutex<Option<(bool, taji_brokerage::error::BrokerageError)>>,
    /// Set, a place panics, which ends the account's order task.
    pub(crate) dies: std::sync::atomic::AtomicBool,
}

#[cfg(test)]
impl Refusing {
    /// [`Self::arm`] with every PATCH held at the gate.
    pub(crate) fn gated(refuses: Refuses) -> (Arc<Gate>, Arc<dyn ExecutionOps>) {
        let (_, gate, ops) = Self::gated_over(refuses);
        (gate, ops)
    }

    /// [`Self::gated`] and the sim under it, which lists past the gate.
    pub(crate) fn gated_over(
        refuses: Refuses,
    ) -> (Arc<SimBroker>, Arc<Gate>, Arc<dyn ExecutionOps>) {
        let sim = Arc::new(SimBroker::with_clock(stadium::clock::Clock::Wall));
        let (gate, ops) = Self::gated_on(sim.clone(), refuses);
        (sim, gate, ops)
    }

    /// [`Self::gated`] over `sim`.
    pub(crate) fn gated_on(
        sim: Arc<SimBroker>,
        refuses: Refuses,
    ) -> (Arc<Gate>, Arc<dyn ExecutionOps>) {
        let gate = Arc::new(Gate {
            open: tokio::sync::Semaphore::new(0),
            patches: std::sync::Mutex::default(),
            sent: std::sync::Mutex::default(),
            passes: tokio::sync::RwLock::default(),
            reads_fail: std::sync::atomic::AtomicBool::default(),
            cancels_limited: std::sync::atomic::AtomicBool::default(),
            pending_cancels: std::sync::Mutex::default(),
            cancels_land: std::sync::atomic::AtomicBool::default(),
            next_place: std::sync::Mutex::default(),
            dies: std::sync::atomic::AtomicBool::default(),
        });
        (gate.clone(), Arc::new(Self(sim, refuses, Some(gate))))
    }

    /// The `(concrete, coerced)` pair `sim_arm` returns, with the refusal in
    /// place. The two are deliberately DIFFERENT allocations here — nothing
    /// reseeds this broker, so the pointer equality `fold_and_reconcile` checks
    /// is not in play.
    pub(crate) fn arm(refuses: Refuses) -> (Arc<SimBroker>, Arc<dyn ExecutionOps>) {
        // The clock is what lets the sim rest a stop or a group at all.
        let sim = Arc::new(SimBroker::with_clock(stadium::clock::Clock::Wall));
        (sim.clone(), Arc::new(Self(sim, refuses, None)))
    }

    fn reads_fail(&self) -> bool {
        self.2
            .as_ref()
            .is_some_and(|gate| gate.reads_fail.load(std::sync::atomic::Ordering::SeqCst))
    }

    fn cancels_limited(&self) -> bool {
        (self.2.as_ref()).is_some_and(|gate| {
            gate.cancels_limited
                .load(std::sync::atomic::Ordering::SeqCst)
        })
    }
}

#[cfg(test)]
impl ExecutionOps for Refusing {
    fn broker_id(&self) -> &'static str {
        self.0.broker_id()
    }

    fn capabilities(&self) -> taji_brokerage::capabilities::CapabilityMatrix {
        let mut matrix = self.0.capabilities();
        if self.1 == Refuses::NoOco {
            for cell in [
                &mut matrix.equity,
                &mut matrix.option,
                &mut matrix.future,
                &mut matrix.crypto,
                &mut matrix.future_option,
            ] {
                cell.orders
                    .kinds
                    .retain(|kind| *kind != taji_brokerage::intent::OrderWord::Oco);
            }
        }
        if self.1 == Refuses::OptionMarket {
            (matrix.option.orders.kinds).push(taji_brokerage::intent::OrderWord::Market);
        }
        matrix
    }

    fn protection(&self) -> taji_brokerage::capabilities::ProtectionMatrix {
        if let Refuses::Declares(cap, _) = self.1 {
            return taji_brokerage::capabilities::ProtectionMatrix {
                equity: cap,
                option: cap,
                future: cap,
                crypto: cap,
                future_option: cap,
            };
        }
        if let Refuses::Pairs { depth, .. } = self.1 {
            let mut matrix = self.0.protection();
            matrix.equity.bracket_depth = Some(depth);
            return matrix;
        }
        if self.1 != Refuses::NoPairs {
            return self.0.protection();
        }
        let none = taji_brokerage::capabilities::ProtectionCapability {
            native_bracket: taji_brokerage::capabilities::NativeBracket::None,
            bracket_depth: None,
            oco: false,
            ..Default::default()
        };
        taji_brokerage::capabilities::ProtectionMatrix {
            equity: none,
            option: none,
            future: none,
            crypto: none,
            future_option: none,
        }
    }

    fn expected_ref(&self, intent: &taji_brokerage::intent::OrderIntent) -> Option<String> {
        self.0.expected_ref(intent)
    }

    fn lists_every_placed_ref(&self) -> bool {
        self.0.lists_every_placed_ref()
    }

    fn place_order<'a>(
        &'a self,
        token: &str,
        intent: &taji_brokerage::intent::OrderIntent,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<
                        taji_brokerage::execution::OrderSnapshot,
                        taji_brokerage::error::BrokerageError,
                    >,
                > + Send
                + 'a,
        >,
    > {
        if let Some(gate) = &self.2 {
            gate.sent.lock().unwrap().push(intent.kind.clone());
            assert!(
                !gate.dies.load(std::sync::atomic::Ordering::SeqCst),
                "the venue call dies"
            );
            if let Some((taken, err)) = gate.next_place.lock().unwrap().take() {
                let placed = taken.then(|| self.0.place_order(token, intent));
                return Box::pin(async move {
                    if let Some(placed) = placed {
                        placed.await?;
                    }
                    Err(err)
                });
            }
        }
        let group = !intent.kind.tranches().is_empty();
        let priced = match self.1 {
            Refuses::ReplaceAndPlaceAt(px)
            | Refuses::HeldPlaceAt(px)
            | Refuses::UnconfirmedPlaceAt(px)
            | Refuses::RefusedThenLostAt(px, _) => prices_of(&intent.kind).contains(&px),
            Refuses::Pairs {
                refuse_at: Some(px),
                ..
            } => group && prices_of(&intent.kind).contains(&px),
            Refuses::NotInPlaceAndPairAt(px) => {
                group && intent.kind.entry().is_none() && prices_of(&intent.kind).contains(&px)
            }
            _ => false,
        };
        let lost = match self.1 {
            Refuses::LostPlaceAt(px) => prices_of(&intent.kind).contains(&px),
            Refuses::RefusedThenLostAt(refused, px) => {
                prices_of(&intent.kind).contains(&px)
                    && self.2.as_ref().is_some_and(|gate| {
                        (gate.sent.lock().unwrap().iter())
                            .any(|kind| prices_of(kind).contains(&refused))
                    })
            }
            _ => false,
        };
        if lost {
            let placed = self.0.place_order(token, intent);
            return Box::pin(async move {
                let acked = placed.await?;
                Err(taji_brokerage::error::BrokerageError::Network(format!(
                    "OrderID {} lost after the request left",
                    acked.order_id
                )))
            });
        }
        let market = intent.kind.tranches().is_empty()
            && intent.kind.entry() == Some(&taji_brokerage::intent::Exec::Market);
        if self.1 == Refuses::SlowPlace
            && let Some(gate) = self.2.clone()
        {
            let placed = self.0.place_order(token, intent);
            return Box::pin(async move {
                let acked = placed.await;
                gate.open
                    .acquire()
                    .await
                    .expect("the gate stays open")
                    .forget();
                acked
            });
        }
        if matches!(
            self.1,
            Refuses::HeldPlace | Refuses::HeldPlaceAt(_) | Refuses::UnconfirmedPlaceAt(_)
        ) && let Some(gate) = self.2.clone()
        {
            let unconfirmed = priced && matches!(self.1, Refuses::UnconfirmedPlaceAt(_));
            let placed = (!priced || unconfirmed).then(|| self.0.place_order(token, intent));
            return Box::pin(async move {
                gate.open
                    .acquire()
                    .await
                    .expect("the gate stays open")
                    .forget();
                let Some(placed) = placed else {
                    return Err(taji_brokerage::error::BrokerageError::OrderRejected(
                        "the double refuses the POST and creates nothing".into(),
                    ));
                };
                let acked = placed.await?;
                if unconfirmed {
                    return Err(taji_brokerage::error::BrokerageError::AckedUnconfirmed(
                        format!("the venue took OrderID {} unconfirmed", acked.order_id),
                    ));
                }
                Ok(acked)
            });
        }
        if (self.1 == Refuses::UnconfirmedMarket && market)
            || (self.1 == Refuses::UnconfirmedGroup && group)
        {
            let placed = self.0.place_order(token, intent);
            return Box::pin(async move {
                let acked = placed.await?;
                Err(taji_brokerage::error::BrokerageError::AckedUnconfirmed(
                    format!(
                        "the venue took OrderID {} but its answer was ambiguous",
                        acked.order_id
                    ),
                ))
            });
        }
        if self.1 == Refuses::LostMarket && market {
            return Box::pin(async {
                Err(taji_brokerage::error::BrokerageError::AckedUnconfirmed(
                    "timed out after the request left".into(),
                ))
            });
        }
        if self.1 == Refuses::UnsentMarket && market {
            return Box::pin(async {
                Err(taji_brokerage::error::BrokerageError::NotSent(
                    "connection refused".into(),
                ))
            });
        }
        let exit = matches!(intent.source, taji_brokerage::intent::OrderSource::Exit(_));
        if self.1 == Refuses::LostExit && exit {
            return Box::pin(async {
                Err(taji_brokerage::error::BrokerageError::AckedUnconfirmed(
                    "timed out after the request left".into(),
                ))
            });
        }
        let sell = matches!(
            intent.kind,
            taji_brokerage::intent::OrderKind::Order {
                side: taji_brokerage::intent::Side::Sell,
                ..
            }
        );
        if self.1 == Refuses::LostMarketSell && market && sell {
            return Box::pin(async {
                Err(taji_brokerage::error::BrokerageError::AckedUnconfirmed(
                    "timed out after the request left".into(),
                ))
            });
        }
        if (self.1 == Refuses::AuthMarket && market)
            || (self.1 == Refuses::AuthMarketSell && market && sell)
        {
            return Box::pin(async {
                Err(taji_brokerage::error::BrokerageError::Auth(
                    "token revoked".into(),
                ))
            });
        }
        if self.1 == Refuses::RejectedMarketSell
            && market
            && sell
            && let Some(ref_id) = self.0.expected_ref(intent)
        {
            self.0
                .script(&ref_id, stadium::sim::Script::RejectDelayed(1));
        }
        if (self.1 == Refuses::Market && market)
            || (matches!(self.1, Refuses::MarketSell | Refuses::MarketSellReseat) && market && sell)
            || (self.1 == Refuses::Exit && exit)
        {
            return Box::pin(async {
                Err(taji_brokerage::error::BrokerageError::Refused {
                    status: 403,
                    body: "the double refuses the POST and creates nothing".into(),
                })
            });
        }
        let reseat = self.1 == Refuses::MarketSellReseat
            && group
            && self.2.as_ref().is_some_and(|gate| {
                let sent = gate.sent.lock().unwrap();
                sent.iter()
                    .filter(|kind| !kind.tranches().is_empty())
                    .count()
                    > 1
            });
        if priced || reseat || self.1 == Refuses::Place || (self.1 == Refuses::Group && group) {
            return Box::pin(async {
                Err(taji_brokerage::error::BrokerageError::OrderRejected(
                    "the double refuses the POST and creates nothing".into(),
                ))
            });
        }
        self.0.place_order(token, intent)
    }

    fn order_status<'a>(
        &'a self,
        token: &str,
        order_id: &str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<
                        taji_brokerage::execution::OrderSnapshot,
                        taji_brokerage::error::BrokerageError,
                    >,
                > + Send
                + 'a,
        >,
    > {
        let status = self.0.order_status(token, order_id);
        let refuses = self.1;
        Box::pin(async move {
            let mut snap = status.await?;
            let _ = filled_at_cancel(refuses, &mut snap);
            Ok(snap)
        })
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
                        Vec<taji_brokerage::execution::OrderSnapshot>,
                        taji_brokerage::error::BrokerageError,
                    >,
                > + Send
                + 'a,
        >,
    > {
        let (token, account) = (token.to_string(), account.to_string());
        let gate = self.2.clone();
        Box::pin(async move {
            let _pass = match &gate {
                Some(gate) => Some(gate.passes.read().await),
                None => None,
            };
            if self.reads_fail() {
                return Err(taji_brokerage::error::BrokerageError::Network(
                    "the double's listing failed".into(),
                ));
            }
            let mut pending = Vec::new();
            if let Some(gate) = gate.as_ref().filter(|_| self.1 == Refuses::PendingCancel) {
                pending = std::mem::take(&mut *gate.pending_cancels.lock().unwrap());
                if gate.cancels_land.load(std::sync::atomic::Ordering::SeqCst) {
                    for order_id in std::mem::take(&mut pending) {
                        self.0.cancel_order(&token, &order_id).await?;
                    }
                }
                gate.pending_cancels.lock().unwrap().clone_from(&pending);
            }
            let mut listed = self.0.orders_since(&token, &account, since).await?;
            for snap in &mut listed {
                let _ = filled_at_cancel(self.1, snap);
                if pending.contains(&snap.order_id) {
                    snap.state = "pending_cancel".into();
                }
            }
            Ok(listed)
        })
    }

    fn positions<'a>(
        &'a self,
        token: &str,
        account: &str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<
                        Vec<taji_brokerage::execution::InstrumentPosition>,
                        taji_brokerage::error::BrokerageError,
                    >,
                > + Send
                + 'a,
        >,
    > {
        if self.reads_fail() {
            return Box::pin(async {
                Err(taji_brokerage::error::BrokerageError::Network(
                    "the double's listing failed".into(),
                ))
            });
        }
        let held = self.0.positions(token, account);
        if !matches!(
            self.1.fills(),
            Refuses::PartialCancel(_) | Refuses::CumulativeCancel(..)
        ) {
            return held;
        }
        // The venue's book moves by the fill it reports at a cancel.
        let listed = self
            .0
            .orders_since(token, account, jiff::Timestamp::UNIX_EPOCH);
        Box::pin(async move {
            let mut held = held.await?;
            for mut snap in listed.await? {
                let Some((instrument, signed)) = filled_at_cancel(self.1, &mut snap) else {
                    continue;
                };
                match held.iter_mut().find(|p| p.instrument_id == instrument) {
                    Some(row) => row.side_quantity += signed,
                    None => held.push(taji_brokerage::execution::InstrumentPosition {
                        instrument_id: instrument,
                        side_quantity: signed,
                        avg_entry_price: None,
                        current_price: None,
                    }),
                }
            }
            held.retain(|p| !p.side_quantity.is_zero());
            Ok(held)
        })
    }

    fn cancel_order<'a>(
        &'a self,
        token: &str,
        order_id: &str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<(), taji_brokerage::error::BrokerageError>>
                + Send
                + 'a,
        >,
    > {
        if self.cancels_limited() {
            return Box::pin(async {
                Err(taji_brokerage::error::BrokerageError::RateLimited {
                    retry_after_ms: 30_000,
                })
            });
        }
        match self.1 {
            Refuses::FillOnCancel => {
                let (token, order_id) = (token.to_string(), order_id.to_string());
                Box::pin(async move {
                    let snap = self.0.order_status(&token, &order_id).await?;
                    if let Some(ref_id) = snap.ref_id {
                        self.0
                            .script(&ref_id, stadium::sim::Script::FillAfterPolls(0));
                    }
                    Ok(())
                })
            }
            Refuses::FillOnCancelTakingExits | Refuses::NotInPlaceTakeFillsOnCancel => {
                let (token, order_id) = (token.to_string(), order_id.to_string());
                Box::pin(async move {
                    let member = match self.1 {
                        Refuses::FillOnCancelTakingExits => Some(order_id.clone()),
                        _ => (self
                            .0
                            .order_status(&token, &order_id)
                            .await?
                            .legs
                            .into_iter())
                        .find(|leg| leg.role == Some(taji_brokerage::execution::LegRole::Take))
                        .and_then(|leg| leg.order_id),
                    };
                    if let Some(member) = member {
                        let snap = self.0.order_status(&token, &member).await?;
                        if let Some(ref_id) = snap.ref_id {
                            self.0
                                .script(&ref_id, stadium::sim::Script::FillAfterPolls(0));
                        }
                        // Read once, the fill is served: a cancel no longer beats it.
                        self.0.order_status(&token, &member).await?;
                    }
                    self.0.cancel_order(&token, &order_id).await
                })
            }
            Refuses::UnconfirmedGroup => {
                let (token, order_id) = (token.to_string(), order_id.to_string());
                Box::pin(async move {
                    let snap = self.0.order_status(&token, &order_id).await?;
                    if snap.legs.iter().any(|leg| leg.role.is_some()) {
                        return Err(taji_brokerage::error::BrokerageError::Network(
                            "the double's cancel POST failed".into(),
                        ));
                    }
                    self.0.cancel_order(&token, &order_id).await
                })
            }
            Refuses::CancelUnresolved | Refuses::LostCancel => Box::pin(async {
                Err(taji_brokerage::error::BrokerageError::Network(
                    "the double's cancel POST failed".into(),
                ))
            }),
            Refuses::PendingCancel => {
                if let Some(gate) = &self.2 {
                    gate.pending_cancels
                        .lock()
                        .unwrap()
                        .push(order_id.to_string());
                }
                Box::pin(async { Ok(()) })
            }
            Refuses::HeldCancel => {
                let (cancelled, gate) = (self.0.cancel_order(token, order_id), self.2.clone());
                Box::pin(async move {
                    if let Some(gate) = gate {
                        gate.open
                            .acquire()
                            .await
                            .expect("the gate stays open")
                            .forget();
                    }
                    cancelled.await
                })
            }
            Refuses::InPlaceTooLate => {
                let cancelled = self.0.cancel_order(token, order_id);
                Box::pin(async move {
                    cancelled.await?;
                    Err(taji_brokerage::error::BrokerageError::OrderRejected(
                        "TooLate".into(),
                    ))
                })
            }
            _ => self.0.cancel_order(token, order_id),
        }
    }

    fn supports_replace(
        &self,
        class: taji_brokerage::InstrumentClass,
    ) -> taji_brokerage::capabilities::Tri {
        self.0.supports_replace(class)
    }

    fn replace_order<'a>(
        &'a self,
        token: &str,
        order_id: &str,
        req: &taji_brokerage::amend::ReplaceRequest,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<
                        taji_brokerage::amend::ReplaceAck,
                        taji_brokerage::error::BrokerageError,
                    >,
                > + Send
                + 'a,
        >,
    > {
        let (token, order_id, req) = (token.to_string(), order_id.to_string(), req.clone());
        Box::pin(async move {
            if let Some(gate) = &self.2 {
                gate.patches
                    .lock()
                    .unwrap()
                    .push((order_id.clone(), req.clone()));
                gate.open
                    .acquire()
                    .await
                    .expect("the gate stays open")
                    .forget();
            }
            let priced = |px| [req.limit_price, req.stop_price].contains(&Some(px));
            if matches!(
                self.1,
                Refuses::Replace
                    | Refuses::HeldPlace
                    | Refuses::HeldPlaceAt(_)
                    | Refuses::UnconfirmedPlaceAt(_)
                    | Refuses::LostPlaceAt(_)
                    | Refuses::RefusedThenLostAt(..)
                    | Refuses::ReplaceAndPlaceAt(_)
                    | Refuses::FillOnCancel
                    | Refuses::FillOnCancelTakingExits
                    | Refuses::CancelUnresolved
            ) || matches!(self.1, Refuses::ReplaceAt(px) if priced(px))
            {
                return Err(taji_brokerage::error::BrokerageError::NotInPlace(
                    "the double cannot replace the order in its state".into(),
                ));
            }
            if let Refuses::ReplaceRefused(body) = self.1 {
                return Err(taji_brokerage::error::BrokerageError::Refused {
                    status: 422,
                    body: body.into(),
                });
            }
            if self.1 == Refuses::LostReplace {
                return Err(taji_brokerage::error::BrokerageError::Network(
                    "the double's PATCH failed".into(),
                ));
            }
            if matches!(
                self.1,
                Refuses::NotInPlace
                    | Refuses::NotInPlaceAndPairAt(_)
                    | Refuses::NotInPlaceTakeFillsOnCancel
            ) {
                return Err(taji_brokerage::error::BrokerageError::NotInPlace(
                    "the double cannot move this in place".into(),
                ));
            }
            if self.1 == Refuses::UnsentReplace
                || matches!(self.1, Refuses::UnsentReplaceAt(px) if priced(px))
            {
                return Err(taji_brokerage::error::BrokerageError::unsent(
                    "the double",
                    "this leg",
                ));
            }
            if matches!(self.1, Refuses::InPlace | Refuses::InPlaceTooLate) {
                let now = self.0.order_status(&token, &order_id).await?;
                return Ok(taji_brokerage::amend::ReplaceAck {
                    replaced_order_id: order_id.clone(),
                    new_order_id: order_id,
                    new_ref: now.ref_id,
                    state: "working".into(),
                });
            }
            self.0.replace_order(&token, &order_id, &req).await
        })
    }
}
