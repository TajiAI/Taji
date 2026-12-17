//! A `TradingState` over a channel wake, and the sim row alone, for the trading tests;
//! [`Trading`], the two as a dependent's tests drive them (`test-support`).

use std::path::Path;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use tokio::runtime::Handle;

use super::{Ground, HANG, TradingState, Trigger, Wake};

/// A state whose wake is a channel, as the kernel's is its event loop.
pub(super) fn waking() -> (TradingState, std::sync::mpsc::Receiver<Wake>) {
    let (tx, rx) = std::sync::mpsc::channel();
    #[cfg(test)]
    let vendors = {
        let vendors = crate::wire::fixture::composed().vendors().clone();
        alpaca_offline(&vendors);
        vendors
    };
    let app = TradingState {
        #[cfg(test)]
        vendors,
        wake: Some(Arc::new(move |wake| {
            let _ = tx.send(wake);
        })),
        ..TradingState::inert()
    };
    (app, rx)
}

/// `vendors` with Alpaca's source on the discard port: a pair still seats a
/// client, and nothing it sends reaches Alpaca.
#[cfg(test)]
pub(super) fn alpaca_offline(vendors: &taji_trading::hub::Vendors) {
    const DISCARD: &str = "http://127.0.0.1:9";
    let make: taji_plugin::vendor::Make =
        Arc::new(|| Arc::new(taji_alpaca::source::Alpaca::on_hosts(|_| DISCARD, DISCARD)));
    vendors
        .swap(&[taji_alpaca::source::FACTS.id], vec![make])
        .expect("Alpaca's source swaps");
}

/// The sim row alone, no vault.
pub(super) fn sim_only(dir: &std::path::Path) -> impl Fn() -> Ground + use<> {
    let sim = taji_trading::accounts::ensure_sim(dir).expect("the sim row");
    let dir = dir.to_path_buf();
    move || Ground {
        rows: vec![sim.clone()],
        state_dir: dir.clone(),
        vault: None,
        read: Duration::ZERO,
    }
}

/// A `TradingState` whose wakes are taken as the kernel loop takes
/// them, each boot over the sim row of a state dir. Derefs (read-only) to the
/// state for its pub reads. A dependent's is over the process's vendors:
/// only this crate's tests get the composed set with Alpaca off its hosts.
pub struct Trading {
    state: TradingState,
    rx: std::sync::mpsc::Receiver<Wake>,
    tokio: Handle,
    /// The last boot's rows; a rebind and every wake read them.
    ground: Option<Box<dyn Fn() -> Ground>>,
    /// The state's own trace of each flight's steps, shared.
    pub flown: Arc<Mutex<Vec<&'static str>>>,
}

impl std::ops::Deref for Trading {
    type Target = TradingState;
    fn deref(&self) -> &TradingState {
        &self.state
    }
}

impl Trading {
    /// A state whose wake is a channel, its flights on `tokio`.
    pub fn under(tokio: &Handle) -> Self {
        let (state, rx) = waking();
        let flown = state.flown.clone();
        Self {
            state,
            rx,
            tokio: tokio.clone(),
            ground: None,
            flown,
        }
    }

    /// The sim row of `state_dir` booted over `hub`, landed.
    pub fn boot(&mut self, state_dir: &Path, hub: Arc<taji_trading::hub::Hub>) {
        let ground = sim_only(state_dir);
        let carry = Some(taji_trading::config::Carry::hub(hub));
        self.state
            .reboot(ground(), &self.tokio, |_| {}, carry, Trigger::Boot);
        self.ground = Some(Box::new(ground));
        self.land();
    }

    /// As an unlock whose hub carries nothing reboots, over the sim row of
    /// `state_dir`; not landed.
    pub fn unlock(&mut self, state_dir: &Path) {
        let ground = sim_only(state_dir);
        drop(self.state.leave(&self.tokio));
        self.state
            .reboot(ground(), &self.tokio, |_| {}, None, Trigger::Unlock);
        self.ground = Some(Box::new(ground));
    }

    /// The root booted again over the arms it holds, as a rebind boots it;
    /// not landed.
    pub fn reseat(&mut self) {
        let ground = self.ground.as_deref().expect("a boot")();
        self.state
            .reseat_over(ground, &self.tokio, |_| {}, Trigger::Rebind);
    }

    /// One wake, if it comes `within`, taken as the loop takes it.
    pub fn wake(&mut self, within: Duration) {
        if let Ok(wake) = self.rx.recv_timeout(within) {
            let ground = self.ground.as_deref().expect("a boot");
            self.state.woke_over(wake, ground, &self.tokio, |_| {});
        }
    }

    /// Every wake until the state settles, taken as the loop takes them.
    pub fn land(&mut self) {
        let ground = self.ground.as_deref().expect("a boot");
        while self.state.settling() {
            let wake = self.rx.recv_timeout(HANG).expect("the flight lands");
            self.state.woke_over(wake, ground, &self.tokio, |_| {});
        }
    }

    /// The seated root, held by nothing here.
    pub fn root(&self) -> Weak<taji_trading::TradingRoot> {
        Arc::downgrade(&self.state.bridge.as_ref().expect("the sim root").root)
    }
}
