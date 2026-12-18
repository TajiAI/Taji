//! The seam between the app and `taji-trading`.
//!
//! One [`TradingModel`] per bound account, commands spawned on the app's tokio
//! handle, and each model's own [`ModelEvent`]s posted back through the kernel
//! user-event channel. Nothing here holds trading state: every verb is the
//! model's, every read comes off a node, and repaint is event-driven — one
//! rebuild per `Changed`, never a poll.

use std::path::PathBuf;
use std::sync::Arc;

use taji_brokerage::Preview;
use taji_brokerage::intent::{Instrument, OrderKind};
use taji_secrets::UnlockedVault;
use taji_trading::config::Carry;
use taji_trading::route::AssetFacts;
use taji_trading::{Account, ModelEvent, SeatGate, TradingError, TradingModel, TradingRoot};
use tokio::runtime::Handle;

use crate::trading::config;

/// `Arc<TradingRoot>` requires `Sync`, and it is: every field is either behind
/// an `Arc`/`RwLock` or plain data. Verified here rather than discovered at a
/// call site. A boot's flight moves what it boots over and what it boots
/// across threads.
const _: fn() = || {
    fn assert_sync<T: Sync + Send>() {}
    fn assert_send<T: Send>() {}
    assert_sync::<TradingRoot>();
    assert_sync::<TradingModel>();
    assert_send::<Prepared>();
    assert_send::<TradingBridge>();
    assert_send::<TradingError>();
    assert_send::<taji_trading::config::Armed>();
};

type Sink = Arc<dyn Fn(ModelEvent) + Send + Sync + 'static>;

/// `(seat, holder, reason)`, as [`taji_trading::TradingConfig::signed_holds`] holds them.
type SignedHold = (String, taji_trading::strategy::Holder, String);

pub struct TradingBridge {
    /// One model per bound account, in row order — what `trading/<id>/…`
    /// answers from.
    pub models: Vec<TradingModel>,
    /// The rows that bound, beside [`Self::models`].
    pub accounts: Vec<Account>,
    /// Every other row, with why it did not come up.
    pub unbound: std::collections::BTreeMap<String, String>,
    /// The root the models sit on. A seat node drives it directly: its
    /// orders go through this root's account handle and its decisions through
    /// this root's journal. Crate-private so the hub is reached only through
    /// [`super::Plane`], which a re-seat moves.
    pub(crate) root: Arc<TradingRoot>,
    /// The two tasks per model this bridge spawned: the settle loop and the
    /// event forwarder. Held because [`TradingModel::run`] takes the model BY
    /// VALUE, so its task owns the model, which owns the root, which owns the
    /// hub and the venue's ONE stream socket — a task left running after a
    /// re-seat keeps the whole previous root alive and every dial the new one
    /// makes answers 406 for the rest of its life.
    pub(crate) tasks: Vec<tokio::task::AbortHandle>,
}

/// Replacing the bridge ends what it started. Nothing here is a graceful
/// hand-off: the root these tasks serve is being dropped with them.
impl Drop for TradingBridge {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

/// What a boot binds over, read on the kernel loop so the boot itself can run
/// anywhere: the rows that found a credential, why each other did not, the
/// gate rows and the signed holds, and the root's config with its hub.
pub struct Prepared {
    pub accounts: Vec<Account>,
    pub unbound: std::collections::BTreeMap<String, String>,
    /// The unbound rows whose record is sealed in the locked vault.
    pub locked: std::collections::BTreeSet<String>,
    pub config: taji_trading::TradingConfig,
}

/// Read every row this device holds a credential for, and seat the hub the
/// root will boot on.
///
/// A row whose vault record is gone — including a vault this session cannot
/// open, which is every boot before the password is typed — is SKIPPED with a
/// log line rather than refusing the boot or being swallowed into sim: the
/// other accounts still trade, and the sim row is always there, so a trader who
/// has not linked a venue yet still has an order path. It lands in
/// [`Prepared::unbound`] with why.
///
/// `carry` is the previous root's hub and arms: a row it carries binds on its
/// arm with no credential read. `None` boots a new hub here over `vendors`,
/// so the wire's reads have one while the accounts connect. `gates` and
/// `signed_holds` are what the strategies registry and the seats say now
/// ([`taji_trading::TradingConfig::seat_gates`], `signed_holds`).
pub fn prepare(
    rows: &[Account],
    tokio: &Handle,
    state_dir: PathBuf,
    vault: Option<Arc<UnlockedVault>>,
    carry: Option<Carry>,
    (gates, signed_holds): (Vec<SeatGate>, Vec<SignedHold>),
    vendors: &taji_trading::hub::Vendors,
) -> Prepared {
    let carried: Vec<String> = carry
        .iter()
        .flat_map(|c| c.accounts().map(str::to_string))
        .collect();
    let mut accounts = Vec::new();
    let mut unbound = std::collections::BTreeMap::new();
    let mut locked = std::collections::BTreeSet::new();
    let vault_locked = crate::entitlements::vault::state_at(&state_dir)
        == crate::entitlements::vault::VaultState::Locked;
    for row in rows {
        let reading = std::time::Instant::now();
        let arm = (row.brokerage.venue()).and_then(|venue| vendors.venue(venue.wire()));
        if carried.contains(&row.id)
            || taji_trading::accounts::bound(row, &state_dir, vault.as_ref(), arm.as_deref())
        {
            log::info!(
                "account {} ({}) bound as {} in {} ms",
                row.alias,
                taji_trading::arm_word(row.arm()),
                row.id,
                reading.elapsed().as_millis()
            );
            accounts.push(row.clone());
        } else if vault_locked && sealed(row, &state_dir) {
            log::warn!(
                "account {} binds nothing: {}",
                row.alias,
                taji_brokerage::VAULT_LOCKED
            );
            unbound.insert(row.id.clone(), taji_brokerage::VAULT_LOCKED.to_string());
            locked.insert(row.id.clone());
        } else {
            log::warn!(
                "account {} holds no {:?} record, so it binds nothing; link it with taji-link",
                row.alias,
                row.record
            );
            unbound.insert(row.id.clone(), "no credential".to_string());
        }
    }
    let mut config = config::for_accounts(&accounts, state_dir, vault);
    config.seat_gates = gates;
    config.signed_holds = signed_holds;
    config.carry = Some(carry.unwrap_or_else(|| {
        let _entered = tokio.enter();
        Carry::hub(taji_trading::hub::Hub::boot_off(
            &config,
            tokio.clone(),
            vendors,
            crate::wire::settings::data_off(&config.state_dir),
        ))
    }));
    Prepared {
        accounts,
        unbound,
        locked,
        config,
    }
}

/// Whether the vault header names `row`'s record. Promptless.
pub(super) fn sealed(row: &Account, state_dir: &std::path::Path) -> bool {
    let taji_trading::Arm::Venue { venue, env } = row.arm() else {
        return false;
    };
    taji_trading::config::key_record(env, venue).is_some_and(|record| {
        taji_secrets::pair::source(state_dir, record, None)
            == Some(taji_secrets::pair::Source::Vault)
    })
}

/// Boot the root over what [`prepare`] read, seat a model over each row it
/// brought up, and start the event forwarders on the current runtime.
///
/// A row the root did not bring up — its arm would not construct, or its boot
/// reconcile could not run — binds nothing either, and lands in
/// [`TradingBridge::unbound`] with the root's reason.
pub async fn boot(
    prepared: Prepared,
    tx: impl Fn(ModelEvent) + Send + Sync + 'static,
) -> Result<TradingBridge, TradingError> {
    let Prepared {
        mut accounts,
        mut unbound,
        config,
        ..
    } = prepared;
    let tokio = Handle::current();
    let root = TradingRoot::boot(&config).await?;
    accounts.retain(|row| root.arm(&row.key()).is_some());
    unbound.extend(root.unbound().clone());

    let tx: Sink = Arc::new(tx);
    let mut tasks = Vec::new();
    let modelling = std::time::Instant::now();
    let models: Vec<TradingModel> = accounts
        .iter()
        .map(|row| {
            let model = TradingModel::boot(&root, &row.key());
            tasks.push(root.supervise(
                format!("{}'s model", row.key()),
                model.clone().run(root.subscribe()),
            ));
            tasks.push(forward(&tokio, model.subscribe(), tx.clone()));
            model
        })
        .collect();
    log::info!(
        "boot stage models in {} ms ({} model(s))",
        modelling.elapsed().as_millis(),
        models.len()
    );
    tasks.push(forward(&tokio, root.exits().subscribe(), tx.clone()));

    if models.is_empty() {
        return Err(TradingError::NoneBound(unbound));
    }
    Ok(TradingBridge {
        tasks,
        models,
        accounts,
        unbound,
        root,
    })
}

/// [`prepare`] then [`boot`] on `rt`, as a flight runs them, Alpaca's source
/// on the discard port ([`super::rig::alpaca_offline`]). With no `carry`, the
/// hub boots on a login table of its own: on the process's one
/// ([`crate::entitlements::vault::egress`]) another test's hub admits or
/// forgets the same credential record mid-boot.
#[cfg(test)]
pub(crate) fn booted(
    rows: &[Account],
    rt: &tokio::runtime::Runtime,
    state_dir: PathBuf,
    vault: Option<Arc<UnlockedVault>>,
    carry: Option<Carry>,
) -> Result<TradingBridge, TradingError> {
    let vendors = crate::wire::fixture::composed().vendors().clone();
    super::rig::alpaca_offline(&vendors);
    let carry = carry.unwrap_or_else(|| {
        let mut config = config::for_accounts(rows, state_dir.clone(), vault.clone());
        config.egress = taji_brokerage::egress::Egress::new();
        let _entered = rt.enter();
        Carry::hub(taji_trading::hub::Hub::boot(
            &config,
            rt.handle().clone(),
            &vendors,
        ))
    });
    rt.block_on(boot(
        prepare(
            rows,
            rt.handle(),
            state_dir,
            vault,
            Some(carry),
            (Vec::new(), Vec::new()),
            &vendors,
        ),
        |_| {},
    ))
}

impl std::fmt::Debug for TradingBridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TradingBridge")
            .field("accounts", &self.accounts)
            .field("unbound", &self.unbound)
            .finish_non_exhaustive()
    }
}

/// One task per model, and one for the held exits: their events on their way
/// to the app's own channel.
fn forward(
    tokio: &Handle,
    mut events: tokio::sync::broadcast::Receiver<ModelEvent>,
    tx: Sink,
) -> tokio::task::AbortHandle {
    tokio
        .spawn(async move {
            loop {
                match events.recv().await {
                    Ok(event) => tx(event),
                    // A lag costs a rebuild, never truth: the app refolds the whole
                    // account from the tree either way.
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                }
            }
        })
        .abort_handle()
}

impl TradingBridge {
    /// The model bound to `account`, or `None` for a handle no row has.
    #[must_use]
    pub fn model_of(&self, account: &str) -> Option<&TradingModel> {
        self.models.iter().find(|model| model.account() == account)
    }

    /// Render the gate's verdict on `model`'s draft WITHOUT submitting it, a
    /// spread's or an option's `preview_order` beside it, and the facts the
    /// row's venue serves on the traded item (the default where it serves
    /// none, which refuses nothing). The answer comes back through `landed`
    /// under `token`, which is what lets a render the ticket has already moved
    /// past be dropped.
    pub fn evaluate_on(
        &self,
        model: &TradingModel,
        tokio: &Handle,
        token: u64,
        landed: impl Fn(
            u64,
            Result<taji_trading::Verdict, String>,
            Option<Result<Preview, String>>,
            AssetFacts,
        ) + Send
        + 'static,
    ) {
        let (Some(intent), Some(draft)) = (model.draft_intent(), model.draft()) else {
            return;
        };
        let model = model.clone();
        tokio.spawn(async move {
            let verdict = model.evaluate(&intent).await.map_err(|e| e.to_string());
            let order = intent.intent();
            let preview = match &order.kind {
                OrderKind::Spread { .. }
                | OrderKind::Order {
                    instrument: Instrument::Option { .. },
                    ..
                } => Some(
                    model
                        .preview_order(order.kind.clone(), None, draft.live)
                        .await
                        .map_err(|e| e.to_string()),
                ),
                OrderKind::Order { .. } => None,
            };
            let asset = match (model.venue_provider(), crate::wire::facts_item(&order.kind)) {
                (Some(provider), Some(item)) => tokio::time::timeout(
                    crate::wire::FACTS_WAIT,
                    model.instrument(provider, order.kind.class(), &item),
                )
                .await
                .ok()
                .flatten()
                .map_or_else(AssetFacts::default, |row| AssetFacts::of(&row)),
                _ => AssetFacts::default(),
            };
            landed(token, verdict, preview, asset);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;
    use taji_brokerage::intent::Side;
    use taji_trading::accounts;
    use taji_trading::{Arm, Brokerage};

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("a tokio runtime")
    }

    /// A machine with no linked Alpaca must still leave the trader an order
    /// path, and must say on the way which row bound nothing — never swallow
    /// the row into sim.
    #[test]
    fn a_row_with_no_credential_is_skipped_and_the_sim_row_still_boots() {
        let logged = crate::logged();

        let dir = tempfile::tempdir().expect("a temp state dir");
        let sim = accounts::ensure_sim(dir.path()).expect("the sim row");
        let paper = accounts::mint(
            dir.path(),
            None,
            Brokerage::of(taji_alpaca::venue()),
            false,
            "PA1",
            "",
            "alpaca",
        )
        .expect("the paper row");
        let rt = runtime();
        let bridge = booted(
            &[sim.clone(), paper],
            &rt,
            dir.path().to_path_buf(),
            None,
            None,
        )
        .expect("an unlinked row is skipped rather than refusing the boot");

        assert_eq!(bridge.accounts, vec![sim.clone()]);
        assert_eq!(bridge.models.len(), 1);
        assert_eq!(bridge.models[0].account(), sim.key());
        assert_eq!(bridge.models[0].arm(), Arm::Sim);
        let lines = logged.lock().unwrap();
        assert!(
            lines.iter().any(|l| l.contains("binds nothing")),
            "the skip must name the row: {lines:?}"
        );
    }

    /// Re-seating the root: `reseat` drops the
    /// bridge and boots another. NOTHING of the old one may still be running —
    /// the old root owns the hub, which owns the venue's ONE stream socket, so
    /// a task still holding it means two sockets in one process and every dial
    /// the new root makes answers 406 for the rest of its life.
    ///
    /// A `Weak` rather than a strong count: the question is whether the root is
    /// GONE, and every owner that can keep it is upstream of this assertion.
    #[test]
    fn a_replaced_bridge_leaves_no_root_behind() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let sim = accounts::ensure_sim(dir.path()).expect("the sim row");
        let rt = runtime();
        let bridge =
            booted(&[sim], &rt, dir.path().to_path_buf(), None, None).expect("the sim arm boots");
        let root = Arc::downgrade(&bridge.root);

        // `reseat`: the bridge goes after its arms were taken by
        // `carry()`, then another boots over them.
        let carry = bridge.root.carry();
        drop(bridge);

        // The tasks are aborted on the runtime, which needs a turn to drop
        // what they held.
        for _ in 0..200 {
            if root.upgrade().is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(
            root.strong_count(),
            0,
            "the replaced root is still owned by something",
        );
        drop(carry);
    }

    /// A re-seat hands the new root the hub the old one held, so the vendor
    /// upstreams outlive the boot, when the hub [`carries`] the rows. Without
    /// one it opens its own.
    ///
    /// [`carries`]: taji_trading::hub::Hub::carries
    #[test]
    fn a_re_seat_carries_the_hub() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let sim = accounts::ensure_sim(dir.path()).expect("the sim row");
        let rt = runtime();
        let first = booted(
            std::slice::from_ref(&sim),
            &rt,
            dir.path().to_path_buf(),
            None,
            None,
        )
        .expect("the sim arm boots");
        let hub = first.root.hub().clone();
        assert!(
            hub.carries(std::slice::from_ref(&sim), dir.path(), None),
            "the rows that booted the hub want what it holds"
        );
        let carry = first.root.carry();
        drop(first);

        let carried = booted(
            std::slice::from_ref(&sim),
            &rt,
            dir.path().to_path_buf(),
            None,
            Some(carry),
        )
        .expect("the sim arm boots");
        assert!(
            Arc::ptr_eq(carried.root.hub(), &hub),
            "the carried hub is the one that was running"
        );
        drop(carried);

        let fresh =
            booted(&[sim], &rt, dir.path().to_path_buf(), None, None).expect("the sim arm boots");
        assert!(
            !Arc::ptr_eq(fresh.root.hub(), &hub),
            "a boot that carries nothing opens its own"
        );
    }

    /// A re-seat while the vault is locked binds every row the previous root
    /// carried, on its hub.
    #[test]
    fn a_carried_arm_binds_without_the_vault() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let sim = accounts::ensure_sim(dir.path()).expect("the sim row");
        let rt = runtime();
        let first = booted(
            std::slice::from_ref(&sim),
            &rt,
            dir.path().to_path_buf(),
            None,
            None,
        )
        .expect("the sim arm boots");
        let accounts = first.accounts.clone();
        let carry = first.root.carry();
        let hub = carry.hub.clone();
        drop(first);

        let second = booted(&[sim], &rt, dir.path().to_path_buf(), None, Some(carry))
            .expect("the carried arm boots");
        assert_eq!(second.accounts, accounts);
        assert!(second.unbound.is_empty(), "{:?}", second.unbound);
        assert!(Arc::ptr_eq(second.root.hub(), &hub));
    }

    /// A drag re-composes the order from the fold's row, so the row has to carry
    /// the TIF the venue admitted — otherwise a GTC order silently comes back as
    /// `Day` at the new price.
    #[test]
    fn a_working_row_carries_the_tif_the_venue_admitted() {
        use taji_brokerage::intent::Tif;

        let dir = tempfile::tempdir().expect("a temp state dir");
        let sim = accounts::ensure_sim(dir.path()).expect("the sim row");
        let rt = runtime();
        let bridge = booted(
            &[sim],
            &rt,
            dir.path().to_path_buf(),
            None,
            Some(Carry::hub(taji_trading::hub::Hub::quiet(
                rt.handle().clone(),
            ))),
        )
        .expect("the sim arm boots");

        let model = bridge.models[0].clone();
        model.mark("AMD", Decimal::new(20_000, 2), taji_types::clock::now());
        let mut draft = taji_trading::Draft::human(
            "equity:AMD".parse().unwrap(),
            // Far below the reference, so it RESTS and the fold shows it
            // working rather than filled.
            Decimal::new(10_000, 2),
            Decimal::new(20_000, 2),
            Side::Buy,
        );
        draft.tif = Tif::Gtc;
        model.stage(draft).expect("the draft seats");
        let intent_id = rt
            .block_on(model.place(false))
            .expect("the sim arm accepted");

        let row = model
            .symbol("AMD")
            .orders
            .into_iter()
            .find(|r| r.intent_id == intent_id)
            .expect("the fold carries the order this test just placed");
        assert_eq!(row.tif, Tif::Gtc, "the drag re-places at this TIF");
    }

    #[test]
    fn prepare_boots_its_hub_on_the_vendors_handle() {
        use taji_brokerage::ProviderId;
        use taji_plugin::Cx;
        use taji_plugin::vendor::{Facts, Make, Plan, Seat, Seated, Source, Unit};
        use taji_trading::hub::{HistoryPlane as _, Vendors, fake::FakeStream};

        static STAND_IN: Facts = Facts {
            id: "bridge-swap-stand-in",
            seat: Seat::Key { anew: false },
            ..Facts::NONE
        };

        struct StandIn;

        #[async_trait::async_trait]
        impl Source for StandIn {
            fn facts(&self) -> &'static Facts {
                &STAND_IN
            }

            fn seat(&self, _: &Cx) -> Option<Seated> {
                Some(Seated {
                    history: None,
                    live: Some(FakeStream::new()),
                    kept: true,
                })
            }

            async fn probe(&self, _: &Cx) -> Option<Plan> {
                None
            }

            async fn read(
                &self,
                _: &Cx,
                _: &Unit,
            ) -> Result<serde_json::Value, taji_plugin::vendor::VendorError> {
                Err(taji_plugin::vendor::VendorError::NoSource(
                    STAND_IN.id.into(),
                ))
            }
        }

        let dir = tempfile::tempdir().expect("a temp state dir");
        let sim = accounts::ensure_sim(dir.path()).expect("the sim row");
        let rt = runtime();
        let vendors = Vendors::default();
        let prepared = prepare(
            &[sim],
            rt.handle(),
            dir.path().to_path_buf(),
            None,
            None,
            (Vec::new(), Vec::new()),
            &vendors,
        );
        let hub = prepared
            .config
            .carry
            .as_ref()
            .expect("prepare seats carry")
            .hub
            .clone();

        let make: Make = Arc::new(|| Arc::new(StandIn));
        assert_eq!(vendors.swap(&[], vec![make]), Ok(()));
        let p = ProviderId::from_wire(STAND_IN.id).expect("registered");
        assert!(hub.linked().contains(&p), "{:?}", hub.linked());
        assert!(hub.seated_stream(p).is_some());

        assert_eq!(vendors.swap(&[STAND_IN.id], Vec::new()), Ok(()));
    }
}
