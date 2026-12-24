//! The hub's side of the source contract (`taji_plugin::vendor`): every
//! source's facts ([`admit`]ted) and the lookups over them, the hub as each
//! source's [`Host`] ([`Door`]), and the venue arm's seam.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, LazyLock, PoisonError, RwLock, RwLockReadGuard, Weak};
use std::time::Duration;

use serde_json::Value;
use taji_brokerage::chain::ChainRow;
use taji_brokerage::data_request::{Access, ProviderCap};
use taji_brokerage::egress::Login;
use taji_brokerage::{DataProduct, InstrumentClass, Lane, ProviderId};
pub use taji_plugin::Cx;
pub use taji_plugin::vendor::{
    Admission, Auth, Bind, BindError, BookScope, Bound, DownState, Facts, Make, OptionState, Plan,
    Row, Seat, Seated, Source, SourceOption, VenueArm,
};
use taji_plugin::vendor::{BarsParse, Buyer, Gate, Host, VendorError, Warm, WorkerAsk};
#[cfg(test)]
pub use taji_plugin::vendor::{Rows, Words};
use taji_python::Worker;

use super::products::{self, Span, Unit};
use super::store::holdings::Sets;
use super::store::{ProductKey, Store};
use super::{Hub, TickEvent, TickTx, assets, gate, grants, ties};
use crate::config::Env;
use crate::error::TradingError;
use taji_plugin::vendor::holdings as vendor_holdings;
use taji_plugin::vendor::offer::Offer;
use taji_types::Venue;

/// Each source's facts, one table for the process: in this crate's own tests
/// seeded with the moved plugins' (dev-dependencies), each id registered;
/// empty otherwise.
static ADMITTED: LazyLock<RwLock<Vec<&'static Facts>>> = LazyLock::new(|| {
    let seed: Vec<&'static Facts> = vec![
        #[cfg(test)]
        &taji_massive::source::FACTS,
        #[cfg(test)]
        &taji_ibkr::source::FACTS,
        #[cfg(test)]
        &taji_alpaca::source::FACTS,
        #[cfg(test)]
        &taji_fred::source::FACTS,
        #[cfg(test)]
        &taji_databento::source::FACTS,
        #[cfg(test)]
        &taji_tradestation::source::FACTS,
        #[cfg(test)]
        &taji_tradovate::source::FACTS,
        #[cfg(test)]
        &taji_edgar::source::FACTS,
        #[cfg(test)]
        &taji_yahoo::source::FACTS,
        #[cfg(test)]
        &taji_kraken::source::FACTS,
        #[cfg(test)]
        &taji_schwab::source::FACTS,
        #[cfg(test)]
        &taji_robinhood::source::FACTS,
    ];
    for facts in &seed {
        ProviderId::register(facts.id).expect("a provider id");
    }
    RwLock::new(seed)
});

/// Registers every id this crate's tests seed both tables with, as boot
/// registers each plugin's: a test reading one by its word first calls this.
#[cfg(test)]
pub(crate) fn seeded() {
    LazyLock::force(&ADMITTED);
    crate::venues::seeded();
}

fn admitted() -> RwLockReadGuard<'static, Vec<&'static Facts>> {
    ADMITTED.read().unwrap_or_else(PoisonError::into_inner)
}

/// `facts` join the process's table together or not at all; the same facts
/// again add nothing.
///
/// # Errors
/// Other facts under one id, held or among `facts`.
pub fn admit(facts: &[&'static Facts]) -> Result<(), String> {
    swap(&[], facts)
}

/// [`admit`]'s refusal with no write.
///
/// # Errors
/// As [`admit`].
pub(crate) fn admissible(facts: &[&'static Facts]) -> Result<(), String> {
    swapped(&admitted(), &[], facts).map(drop)
}

/// Retracts the facts of `out` and admits `facts` under one write lock, as
/// [`admit`] does. `Err` leaves the table as it was.
///
/// # Errors
/// Other facts under one id, held after `out` leaves or among `facts`.
pub(crate) fn swap(out: &[&str], facts: &[&'static Facts]) -> Result<(), String> {
    let mut admitted = ADMITTED.write().unwrap_or_else(PoisonError::into_inner);
    *admitted = swapped(&admitted, out, facts)?;
    Ok(())
}

/// `admitted` without `out` and with `facts`, or the first refusal.
fn swapped(
    admitted: &[&'static Facts],
    out: &[&str],
    facts: &[&'static Facts],
) -> Result<Vec<&'static Facts>, String> {
    let mut kept: Vec<&'static Facts> = (admitted.iter().copied())
        .filter(|held| !out.contains(&held.id))
        .collect();
    let mut fresh: Vec<&'static Facts> = Vec::new();
    for one in facts {
        // The gate's bulk lanes hold half; the 64 ceiling is a process manifest's alone (Databento's 100 is its vendor's).
        if one.permits < 2 {
            return Err(format!("source {}: permits 2 or more", one.id));
        }
        match (kept.iter().chain(fresh.iter())).find(|held| held.id == one.id) {
            Some(held) if std::ptr::eq(*held, *one) => {}
            Some(_) => return Err(format!("{} is another source's id", one.id)),
            None => fresh.push(one),
        }
    }
    kept.extend(fresh);
    Ok(kept)
}

/// The facts of `p`'s source; `None` for a provider no source declares.
pub(crate) fn facts(p: ProviderId) -> Option<&'static Facts> {
    let id = p.wire();
    admitted().iter().copied().find(|facts| facts.id == id)
}

/// `p`'s bars row ([`Facts::bars_cap`]); `None` for a provider whose source
/// declares none, or that no source declares.
#[must_use]
pub fn bars_cap(p: ProviderId) -> Option<&'static ProviderCap> {
    facts(p)?.bars_cap
}

/// How many symbols of `class` `p` streams `product` of at once: its
/// [`Facts::class_capacity`] row, else its [`Facts::capacity`] one; `None` uncapped.
#[must_use]
pub fn capacity(p: ProviderId, class: InstrumentClass, product: DataProduct) -> Option<usize> {
    let facts = facts(p)?;
    (facts.class_capacity.iter())
        .find(|(c, q, _)| *c == class && *q == product)
        .map(|(_, _, n)| *n)
        .or_else(|| {
            (facts.capacity.iter())
                .find(|(q, _)| *q == product)
                .map(|(_, n)| *n)
        })
}

/// What `p`'s vendor offers ([`Facts::offer`]); `None` for a provider whose source declares none.
#[must_use]
pub fn offer(p: ProviderId) -> Option<&'static Offer> {
    facts(p)?.offer
}

/// The book scope `p`'s source states for `class` ([`Facts::book`]); `None`
/// where none is stated or no source declares `p`.
#[must_use]
pub fn book_scope(p: ProviderId, class: InstrumentClass) -> Option<BookScope> {
    facts(p)?
        .book
        .iter()
        .find(|(c, _)| *c == class)
        .map(|(_, scope)| *scope)
}

/// What `p`'s source is seated on ([`Facts::seat`]); `None` for a provider no source declares.
#[must_use]
pub fn seat(p: ProviderId) -> Option<Seat> {
    facts(p).map(|f| f.seat)
}

/// Every option an admitted source declares ([`Facts::options`]), with its provider.
#[must_use]
pub fn declared_options() -> Vec<(ProviderId, &'static SourceOption)> {
    (admitted().iter())
        .filter_map(|facts| Some((ProviderId::from_wire(facts.id)?, facts.options)))
        .flat_map(|(p, options)| options.iter().map(move |option| (p, option)))
        .collect()
}

/// `p`'s options ([`Facts::options`]); none for a provider no source declares.
#[must_use]
pub fn options(p: ProviderId) -> &'static [SourceOption] {
    facts(p).map_or(&[], |f| f.options)
}

/// Every provider with a source and what it is seated on, in table order.
#[must_use]
pub fn seats() -> Vec<(ProviderId, Seat)> {
    (admitted().iter())
        .filter_map(|facts| Some((ProviderId::from_wire(facts.id)?, facts.seat)))
        .collect()
}

/// Every provider with a bars row, in the build's table order (`Ties::table`); one it does not name after, by id.
#[must_use]
pub fn capped() -> Vec<(ProviderId, &'static ProviderCap)> {
    let mut capped: Vec<_> = (admitted().iter())
        .filter_map(|facts| Some((ProviderId::from_wire(facts.id)?, facts.bars_cap?)))
        .collect();
    capped.sort_by_key(|(p, _)| (ties::build().table(p.wire()), p.wire()));
    capped
}

/// `cargo test` shares this table across threads: a test whose facts' `bars_cap` lists a class holds the write side until they are out, one reading all of [`capped`] the read side.
#[cfg(test)]
pub(crate) static TABLE: tokio::sync::RwLock<()> = tokio::sync::RwLock::const_new(());

/// The release lag `p`'s source declares for `product`'s rows.
pub(crate) fn lag(p: ProviderId, product: DataProduct) -> Option<i64> {
    (facts(p)?.available.iter())
        .find(|(declared, _)| *declared == product)
        .map(|(_, lag)| *lag)
}

/// Whether `p`'s source serves `class`'s live `product` as a conflated
/// sample of the tape ([`Facts::sampled`]); `false` for a provider no source
/// declares.
#[must_use]
pub fn sampled(p: ProviderId, class: InstrumentClass, product: DataProduct) -> bool {
    facts(p).is_some_and(|facts| facts.sampled.contains(&(class, product)))
}

/// Whether `feed`, a feed word a row names, serves late, whichever source
/// declares it ([`Facts::delayed_feeds`]).
pub(crate) fn delayed_feed(feed: &str) -> bool {
    (admitted().iter()).any(|facts| facts.delayed_feeds.contains(&feed))
}

/// The bars parser of the source whose bars format is `format`.
pub(crate) fn bars(format: &str) -> Option<BarsParse> {
    (admitted().iter())
        .find_map(|facts| facts.bars.filter(|(word, _)| *word == format))
        .map(|(_, parse)| parse)
}

impl Hub {
    /// `p`'s [`Cx`].
    pub(crate) fn cx(&self, p: ProviderId) -> Cx {
        self.cx_of(p.wire())
    }

    /// The [`Cx`] of `id`, a provider's or a venue's that is none.
    pub(crate) fn cx_of(&self, id: &'static str) -> Cx {
        let host: Weak<dyn Host> = Arc::downgrade(&self.door) as Weak<Door>;
        Cx::hub(host, self.runtime.clone(), id)
    }

    /// `p`'s registered source.
    ///
    /// # Errors
    /// `NoSource` where none is registered for it.
    pub(crate) fn plugin(&self, p: ProviderId) -> Result<Arc<dyn Source>, TradingError> {
        (self
            .sources
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .iter())
        .find(|source| source.facts().id == p.wire())
        .cloned()
        .ok_or_else(|| TradingError::NoSource(format!("{} is not registered", p.wire())))
    }

    /// The registered sources as they stand now: a seat or unseat after this
    /// leaves the answer as it was.
    pub(crate) fn sources(&self) -> Vec<Arc<dyn Source>> {
        self.sources
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// `venue`'s registered arm.
    ///
    /// # Errors
    /// `NoSource` where none is registered for it.
    pub(crate) fn venue(&self, venue: Venue) -> Result<&Arc<dyn VenueArm>, TradingError> {
        (self.venues.iter())
            .find(|arm| arm.id() == venue.wire())
            .ok_or_else(|| TradingError::NoSource(format!("{} is not registered", venue.wire())))
    }
}

/// Plugin `id`'s own directory under `state_dir`, as [`Cx::home`] answers it.
#[must_use]
pub fn home(state_dir: &std::path::Path, id: &str) -> PathBuf {
    state_dir.join("plugins").join(id)
}

/// What makes a provider's Python worker: the kernel's, one confined process
/// an id; why not where it has no Python.
pub type Workers = Arc<dyn Fn(&str, WorkerAsk) -> Result<Worker, String> + Send + Sync>;

/// The hub as its sources' [`Host`]. Its own type, private to the crate:
/// a `Host` answers on any id it is handed, so no holder of a [`Hub`] reaches
/// one provider's doors through another's.
pub(crate) struct Door(pub(crate) Weak<Hub>);

impl Door {
    fn hub(&self) -> Option<Arc<Hub>> {
        self.0.upgrade()
    }
}

impl Host for Door {
    fn gate(&self, id: &str) -> Result<Arc<Gate>, VendorError> {
        let hub =
            (self.hub()).ok_or_else(|| VendorError::NoSource(format!("{id}: the hub is gone")))?;
        let p = ProviderId::from_wire(id)
            .ok_or_else(|| VendorError::NoSource(format!("{id} is not registered")))?;
        Ok(hub.gate(p)?)
    }

    fn access(
        &self,
        id: &str,
        class: InstrumentClass,
        product: Option<DataProduct>,
    ) -> Option<Access> {
        (self.hub()?.grants()).access(ProviderId::from_wire(id)?, class, product)
    }

    fn seat_grants(&self, id: &str, plan: Plan) {
        if let (Some(hub), Some(p)) = (self.hub(), ProviderId::from_wire(id)) {
            hub.seat_grants(p, plan);
        }
    }

    fn forget_grants(&self, id: &str) {
        if let (Some(hub), Some(p)) = (self.hub(), ProviderId::from_wire(id)) {
            hub.forget_grants(p);
        }
    }

    fn why_not(
        &self,
        id: &str,
        class: InstrumentClass,
        product: DataProduct,
        span: Span,
    ) -> Option<String> {
        let (hub, p) = (self.hub()?, ProviderId::from_wire(id)?);
        let held = super::lock(&hub.grants);
        grants::why_not(&held, p, class, product, span, false)
    }

    fn lapse(&self, id: &str, why: &str) {
        if let (Some(hub), Some(p)) = (self.hub(), ProviderId::from_wire(id)) {
            hub.lapse(p, why);
        }
    }

    /// [`Hub::on_moved`]'s hook told under `open`'s lock, as a re-dial's is.
    fn moved(&self, _id: &str) {
        if let Some(hub) = self.hub() {
            let _open = super::lock(&hub.open);
            hub.moved();
        }
    }

    /// On the hub's runtime, each warm a bulk call through `id`'s gate, never
    /// the live permit.
    fn keep_warm(&self, id: &str, every: Duration, warm: Warm) {
        if cfg!(test) {
            return;
        }
        let (Some(hub), Some(provider)) = (self.hub(), ProviderId::from_wire(id)) else {
            return;
        };
        let held = self.0.clone();
        let timer = taji_plugin::vendor::warm_while(
            &hub.runtime,
            every,
            Box::new(move || {
                let (hub, warm) = (held.clone(), warm()?);
                Some(Box::pin(async move {
                    let Some(hub) = hub.upgrade() else { return };
                    let Ok(gate) = hub.gate(provider) else { return };
                    let gated = gate.call(async {
                        warm.await;
                        Ok(())
                    });
                    let _ = gate::within(Lane::Bulk, gated).await;
                }))
            }),
        );
        hub.warming(provider, timer);
    }

    fn login(&self, id: &str, env: Option<Env>) -> Option<Login> {
        let hub = self.hub()?;
        let record = match env {
            None => id,
            Some(env) => crate::config::key_record(env, Venue::from_wire(id)?)?,
        };
        hub.egress().login(id, record)
    }

    fn stored(&self, id: &str) -> Result<(), VendorError> {
        let hub = (self.hub()).ok_or(VendorError::NoStoredCredentials)?;
        let p = ProviderId::from_wire(id).ok_or(VendorError::NoStoredCredentials)?;
        Ok(hub.data_key(p, &hub.records()).map(drop)?)
    }

    fn wall(&self, _id: &str) -> i64 {
        self.hub()
            .map_or_else(|| taji_types::clock::now().as_second(), |hub| hub.wall())
    }

    /// Files why not ([`Hub::unseated`]) where no worker is made.
    fn worker(&self, id: &str, ask: WorkerAsk) -> Option<Worker> {
        let hub = self.hub()?;
        let made = hub.workers.as_ref()?(id, ask);
        if let Some(p) = ProviderId::from_wire(id) {
            hub.unseat(p, made.as_ref().err().cloned());
        }
        made.ok()
    }

    fn home(&self, id: &str) -> Option<PathBuf> {
        let hub = self.hub()?;
        (!hub.state_dir.as_os_str().is_empty()).then(|| home(&hub.state_dir, id))
    }

    fn range(&self, id: &str, key: &ProductKey) -> Option<(i64, i64)> {
        let held = self.hub()?.store.range(&own(id, key)?)?;
        Some((held.from_utc, held.to_utc))
    }

    fn load(
        &self,
        id: &str,
        key: &ProductKey,
        from: i64,
        to: i64,
    ) -> Result<Vec<(i64, String)>, String> {
        let (hub, key) = self.door(id, key)?;
        // Its writes queue: a row it pushed and streamed must be read.
        hub.store.settled()?;
        hub.store.load(&key, from, to)
    }

    fn write(
        &self,
        id: &str,
        key: &ProductKey,
        rows: &[(i64, String)],
        span: (i64, i64),
        fetched_at_utc: i64,
    ) -> Result<(), String> {
        self.stored(id, key, rows, |store, key| {
            store.write(key, rows, span, fetched_at_utc)
        })
    }

    fn extend(
        &self,
        id: &str,
        key: &ProductKey,
        rows: &[(i64, String)],
        span: (i64, i64),
        fetched_at_utc: i64,
    ) -> Result<(), String> {
        self.stored(id, key, rows, |store, key| {
            store.extend_rows(key, rows, span, fetched_at_utc)
        })
    }

    fn newest(&self, id: &str, ask: &Unit, at: i64) -> Option<(i64, Value)> {
        let p = ProviderId::from_wire(id)?;
        self.hub()?.store.newest(&products::key(ask, p), at)
    }

    fn newest_each(&self, id: &str, ask: &Unit) -> Vec<Value> {
        match (self.hub(), ProviderId::from_wire(id)) {
            (Some(hub), Some(p)) => hub.store.newest_each(&products::key(ask, p)),
            _ => Vec::new(),
        }
    }

    fn reusable(&self, id: &str, product: DataProduct, fetched: i64, now: i64) -> bool {
        ProviderId::from_wire(id).is_some_and(|p| products::reusable(p, product, fetched, now))
    }

    fn rows_holding(
        &self,
        id: &str,
        product: DataProduct,
        needles: &[String],
    ) -> Result<Vec<String>, String> {
        let hub = self.hub().ok_or_else(|| gone(id))?;
        let p = ProviderId::from_wire(id).ok_or_else(|| unregistered(id))?;
        super::store::plain_rows_holding(&hub.store.root, product, p, needles)
    }

    fn listed_symbols(
        &self,
        id: &str,
        cusips: HashSet<String>,
    ) -> Result<HashMap<String, String>, String> {
        let hub = self.hub().ok_or_else(|| gone(id))?;
        super::listings::symbols_by_cusip(&hub.store, cusips)
    }

    fn listed_sectors(
        &self,
        id: &str,
        symbols: HashSet<String>,
    ) -> Result<HashMap<String, String>, String> {
        let hub = self.hub().ok_or_else(|| gone(id))?;
        super::listings::sectors(&hub.store, symbols)
    }

    fn listed_cusip(&self, id: &str, symbol: &str) -> Result<Option<String>, String> {
        let hub = self.hub().ok_or_else(|| gone(id))?;
        super::listings::cusip_of(&hub.store, symbol)
    }

    fn listed(&self, class: InstrumentClass, search: &str, limit: usize) -> Vec<Value> {
        self.hub().map_or_else(Vec::new, |hub| {
            super::listings::found(&hub.store, class, search, limit)
        })
    }

    fn chain_frame(&self, id: &str, row: ChainRow, ts: i64) -> Option<TickEvent> {
        super::stream::chain_frame(ProviderId::from_wire(id)?, row, ts)
    }

    fn sets(
        &self,
        id: &str,
        buyer: Option<&Buyer>,
    ) -> Result<Box<dyn vendor_holdings::Sets>, VendorError> {
        let hub = (self.hub()).ok_or_else(|| VendorError::NoSource(gone(id)))?;
        Ok(Box::new(Sets::of(&hub.store.buying(buyer))))
    }

    /// Off `<state dir>/sources/<id>.json`.
    fn tier(&self, id: &str) -> Option<String> {
        let hub = self.hub()?;
        let path = hub.state_dir.join("sources").join(format!("{id}.json"));
        let marker: Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
        marker["tier"].as_str().map(str::to_owned)
    }

    fn roster_read_at(&self, id: &str) -> Result<Option<i64>, VendorError> {
        let (hub, p) = self.roster(id)?;
        assets::fetched(&hub.store, p).map_err(VendorError::Config)
    }

    fn roster_row(
        &self,
        id: &str,
        pulled: Option<&[Value]>,
        symbol: &str,
    ) -> Result<Option<Value>, VendorError> {
        let (hub, p) = self.roster(id)?;
        assets::row(&hub.store, p, pulled, symbol).map_err(VendorError::Config)
    }

    fn roster_found(
        &self,
        id: &str,
        pulled: Option<&[Value]>,
        search: &str,
        limit: usize,
    ) -> Result<Vec<Value>, VendorError> {
        let (hub, p) = self.roster(id)?;
        assets::found(&hub.store, p, pulled, search, limit).map_err(VendorError::Config)
    }

    fn roster_tradable(
        &self,
        id: &str,
        pulled: Option<&[Value]>,
    ) -> Result<Vec<Value>, VendorError> {
        let (hub, p) = self.roster(id)?;
        assets::tradable(&hub.store, p, pulled).map_err(VendorError::Config)
    }

    fn serve<'a>(
        &'a self,
        id: &'a str,
        ask: &'a Unit,
    ) -> Pin<Box<dyn Future<Output = Result<Value, VendorError>> + Send + 'a>> {
        Box::pin(async move {
            let (hub, p) = self.roster(id)?;
            Ok(hub.serve_product(p, ask, &hub.store).await?)
        })
    }

    fn composed<'a>(
        &'a self,
        id: &'a str,
        legs: Vec<taji_brokerage::intent::Leg>,
        tx: TickTx,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async move {
            let Some(provider) = ProviderId::from_wire(id) else {
                return;
            };
            // Its own statement: a temporary `Arc<Hub>` would live across the await.
            let hub = self.hub().as_ref().map_or_else(Weak::new, Arc::downgrade);
            super::stream::composed(hub, legs, provider, tx).await;
        })
    }

    fn instrument_facts<'a>(
        &'a self,
        id: &'a str,
        instrument: &'a taji_brokerage::intent::Instrument,
    ) -> Pin<Box<dyn Future<Output = taji_brokerage::facts::Facts> + Send + 'a>> {
        Box::pin(async move {
            match (self.hub(), ProviderId::from_wire(id)) {
                (Some(hub), Some(p)) => super::read::facts(&*hub, instrument, Some(p)).await,
                _ => products::stated(Some(instrument), Default::default()),
            }
        })
    }
}

impl Door {
    /// The hub and `key` as `id`'s own series, whatever provider it names.
    fn door(&self, id: &str, key: &ProductKey) -> Result<(Arc<Hub>, ProductKey), String> {
        let hub = self.hub().ok_or_else(|| gone(id))?;
        Ok((hub, own(id, key).ok_or_else(|| unregistered(id))?))
    }

    /// `rows` stored under `key` as `id`'s own series by `put`, then the
    /// provider's own rows trimmed to [`OWN_BYTES`].
    fn stored(
        &self,
        id: &str,
        key: &ProductKey,
        rows: &[(i64, String)],
        put: impl FnOnce(&Store, &ProductKey) -> Result<(), String>,
    ) -> Result<(), String> {
        let (hub, key) = self.door(id, key)?;
        put(&hub.store, &key)?;
        if key.product.own().is_some() {
            let bytes = rows.iter().map(|(_, row)| row.len()).sum::<usize>();
            let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
            hub.store.trim_after(key.provider, bytes, OWN_BYTES)?;
        }
        Ok(())
    }

    /// The hub and `id`'s provider, for the roster and serve doors.
    fn roster(&self, id: &str) -> Result<(Arc<Hub>, ProviderId), VendorError> {
        let hub = self.hub().ok_or_else(|| VendorError::NoSource(gone(id)))?;
        let p = ProviderId::from_wire(id).ok_or_else(|| VendorError::NoSource(unregistered(id)))?;
        Ok((hub, p))
    }
}

/// What a plugin's own products may hold in the store, oldest rows dropped
/// past it.
const OWN_BYTES: u64 = 2 << 30;

fn gone(id: &str) -> String {
    format!("{id}: the hub is gone")
}

fn unregistered(id: &str) -> String {
    format!("{id} is not registered")
}

/// `key` as provider `id`'s own: whatever provider it names, the store
/// series it reaches is this one's; `None` for an id not registered.
fn own(id: &str, key: &ProductKey) -> Option<ProductKey> {
    Some(ProductKey {
        provider: ProviderId::from_wire(id)?,
        ..key.clone()
    })
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashMap, HashSet};
    use std::future::Future;
    use std::path::PathBuf;
    use std::sync::{Arc, Weak};
    use std::time::Duration;

    use serde_json::Value;
    use taji_brokerage::ProviderId;
    use taji_brokerage::chain::ChainRow;
    use taji_brokerage::data_request::CostClass;
    use taji_brokerage::egress::Login;
    use taji_plugin::vendor::{Buyer, Gate, VendorError, Warm, WorkerAsk};
    use taji_python::Worker;

    use taji_plugin::vendor::{Candidate, LinkFacts, LinkMethod, LinkVerdict, VenueFacts};

    use super::{
        Access, DataProduct, Env, Facts, InstrumentClass, Plan, ProductKey, Source, Span,
        TickEvent, TickTx, Unit, admit, vendor_holdings,
    };
    use crate::hub::Vendors;

    /// The window asks a live chain its shown strikes, and the hub skips a
    /// provider that does not take a word asked: every live chain takes all four.
    #[test]
    fn every_live_option_chain_takes_the_chain_words() {
        use super::{DataProduct, InstrumentClass, Span};
        let live = (InstrumentClass::Option, DataProduct::Chains, Span::Live);
        let (builtin, _) = Vendors::builtin().seat();
        let chains: Vec<_> = (builtin.iter().map(|source| source.facts()))
            .filter(|facts| facts.reads.contains(&live))
            .collect();
        assert!(chains.len() >= 2, "TradeStation and IBKR stream chains");
        for facts in chains {
            for word in ["expiry", "right", "strike_min", "strike_max"] {
                assert!(
                    (facts.words).contains(&(DataProduct::Chains, Span::Live, word)),
                    "{} streams option chains but does not take {word}",
                    facts.id
                );
            }
        }
    }

    #[test]
    fn every_source_is_named_by_its_provider_id() {
        let vendors = Vendors::builtin();
        let (builtin, venues) = vendors.seat();
        let ids: BTreeSet<&str> = builtin.iter().map(|source| source.facts().id).collect();
        assert_eq!(ids.len(), builtin.len(), "two sources share an id");
        for (source, (made, _)) in builtin.iter().zip(&vendors.held().makers) {
            let id = source.facts().id;
            assert_eq!(id, *made, "a maker filed under another id");
            let p = ProviderId::from_wire(id).expect("a provider's word");
            assert_eq!(id, p.wire());
            assert!(super::facts(p).is_some_and(|held| std::ptr::eq(held, source.facts())));
        }
        let ids: BTreeSet<&str> = venues.iter().map(|arm| arm.id()).collect();
        assert_eq!(ids.len(), venues.len(), "two arms share an id");
        for id in ids {
            let venue = taji_types::Venue::from_wire(id).expect("a venue's word");
            assert_eq!(id, venue.wire());
        }
    }

    /// A venue's provider declares `Seat::Venue`, and nothing else does.
    #[test]
    fn a_venues_provider_declares_a_venue_seat() {
        crate::hub::plugin::seeded();
        let seats = super::seats();
        assert!(!seats.is_empty(), "no plugin's facts composed");
        for (p, seat) in seats {
            assert_eq!(
                seat == super::Seat::Venue,
                crate::hub::venue_provider(p),
                "{}",
                p.wire()
            );
        }
    }

    /// An in-tree source's `metered` and its bars row's cost say one thing.
    #[test]
    fn an_inverted_sources_metered_is_its_providers_cost() {
        for source in Vendors::builtin().seat().0 {
            let facts = source.facts();
            let cap = facts
                .bars_cap
                .unwrap_or_else(|| panic!("{} has no row", facts.id));
            assert_eq!(
                facts.metered,
                cap.cost == CostClass::Metered,
                "{}",
                facts.id
            );
        }
    }

    /// The contract hands a source no handle on the kernel's [`super::Host`]:
    /// one that held it could ask on any provider's id.
    #[test]
    fn the_contract_hands_out_no_host() {
        let contract = include_str!("../../../taji-plugin/src/vendor/mod.rs");
        assert!(!contract.contains("pub fn host"), "Cx::host is public");
    }

    /// Records each door it is asked at, and on which provider id.
    #[derive(Default)]
    struct Asked(std::sync::Mutex<Vec<(&'static str, String)>>);

    impl Asked {
        fn on(&self, door: &'static str, id: &str) {
            (self.0.lock().expect("the asks")).push((door, id.to_string()));
        }
    }

    /// Each of a [`super::Host`]'s doors, recording its id and answering what
    /// follows the `=`.
    macro_rules! doors {
        ($($door:ident($($arg:ty),*) $(-> $out:ty)? = $answer:expr;)*) => {
            $(fn $door(&self, id: &str, $(_: $arg),*) $(-> $out)? {
                self.on(stringify!($door), id);
                $answer
            })*
        };
    }

    type Answer<'a, T> = std::pin::Pin<Box<dyn Future<Output = T> + Send + 'a>>;
    type Held = Result<Vec<(i64, String)>, String>;
    type Named = Result<HashMap<String, String>, String>;

    impl super::Host for Asked {
        doors! {
            gate() -> Result<Arc<Gate>, VendorError> = Err(VendorError::NoSource("gate".into()));
            access(InstrumentClass, Option<DataProduct>) -> Option<Access> = None;
            seat_grants(Plan) = ();
            forget_grants() = ();
            why_not(InstrumentClass, DataProduct, Span) -> Option<String> = None;
            lapse(&str) = ();
            moved() = ();
            keep_warm(Duration, Warm) = ();
            login(Option<Env>) -> Option<Login> = None;
            stored() -> Result<(), VendorError> = Ok(());
            wall() -> i64 = 0;
            worker(WorkerAsk) -> Option<Worker> = None;
            home() -> Option<PathBuf> = None;
            range(&ProductKey) -> Option<(i64, i64)> = None;
            load(&ProductKey, i64, i64) -> Held = Ok(Vec::new());
            write(&ProductKey, &[(i64, String)], (i64, i64), i64) -> Result<(), String> = Ok(());
            extend(&ProductKey, &[(i64, String)], (i64, i64), i64) -> Result<(), String> = Ok(());
            newest(&Unit, i64) -> Option<(i64, Value)> = None;
            newest_each(&Unit) -> Vec<Value> = Vec::new();
            reusable(DataProduct, i64, i64) -> bool = false;
            rows_holding(DataProduct, &[String]) -> Result<Vec<String>, String> = Ok(Vec::new());
            listed_symbols(HashSet<String>) -> Named = Ok(HashMap::new());
            listed_sectors(HashSet<String>) -> Named = Ok(HashMap::new());
            listed_cusip(&str) -> Result<Option<String>, String> = Ok(None);
            chain_frame(ChainRow, i64) -> Option<TickEvent> = None;
            sets(Option<&Buyer>) -> Result<Box<dyn vendor_holdings::Sets>, VendorError>
                = Err(VendorError::NoSource("sets".into()));
            tier() -> Option<String> = None;
            roster_read_at() -> Result<Option<i64>, VendorError> = Ok(None);
            roster_row(Option<&[Value]>, &str) -> Result<Option<Value>, VendorError> = Ok(None);
            roster_found(Option<&[Value]>, &str, usize) -> Result<Vec<Value>, VendorError>
                = Ok(Vec::new());
            roster_tradable(Option<&[Value]>) -> Result<Vec<Value>, VendorError> = Ok(Vec::new());
        }

        fn serve<'a>(&'a self, id: &'a str, _: &'a Unit) -> Answer<'a, Result<Value, VendorError>> {
            self.on("serve", id);
            Box::pin(async { Ok(Value::Null) })
        }

        fn composed<'a>(
            &'a self,
            id: &'a str,
            _: Vec<taji_brokerage::intent::Leg>,
            _: TickTx,
        ) -> Answer<'a, ()> {
            self.on("composed", id);
            Box::pin(async {})
        }

        fn instrument_facts<'a>(
            &'a self,
            id: &'a str,
            _: &'a taji_brokerage::Instrument,
        ) -> Answer<'a, taji_brokerage::facts::Facts> {
            self.on("instrument_facts", id);
            Box::pin(async { Default::default() })
        }
    }

    /// Every door a `Cx` opens asks its host on its own provider's id alone.
    #[tokio::test]
    async fn a_cx_asks_on_its_own_id_alone() {
        let host = Arc::new(Asked::default());
        let weak: Weak<dyn super::Host> = Arc::downgrade(&host) as _;
        let cx = super::Cx::hub(weak, tokio::runtime::Handle::current(), "alpaca");
        let spy: taji_brokerage::Subject = "equity:SPY".parse().expect("a symbol");
        // Another provider's series: the door still asks on its own id.
        let key =
            ProductKey::tape(ProviderId::SYNTHETIC, DataProduct::Trades, &spy).expect("a key");
        let ask = Unit {
            product: DataProduct::News,
            class: InstrumentClass::Equity,
            asked: Some(spy),
            from: None,
            to: None,
            limit: None,
            words: Default::default(),
            refresh: false,
        };
        let option = "AAPL261016C00190000";
        let row = ChainRow::listing("AAPL", option).expect("a contract");
        let contract = taji_brokerage::Instrument::of_symbol(option).expect("a contract");
        let _ = cx.call(async { Ok(()) }).await;
        let _ = cx.access(InstrumentClass::Equity, None);
        cx.seat_grants(Plan::new());
        cx.forget_grants();
        let _ = cx.why_not(InstrumentClass::Equity, DataProduct::Bars, Span::Now);
        cx.lapse("why");
        cx.moved();
        cx.keep_warm(&host, Duration::from_secs(60), |_| async {});
        let _ = cx.login(None);
        let _ = cx.login(Some(Env::Paper));
        cx.stored().expect("stored");
        let _ = cx.wall();
        let _ = cx.worker(WorkerAsk {
            hosts: &[],
            env: Vec::new(),
        });
        let _ = cx.home();
        let _ = cx.range(&key);
        cx.load(&key, 0, 1).expect("loaded");
        cx.write(&key, &[], (0, 1), 1).expect("written");
        cx.extend(&key, &[], (0, 1), 1).expect("extended");
        let _ = cx.newest(&ask, 1);
        let _ = cx.newest_each(&ask);
        let _ = cx.reusable(DataProduct::News, 0, 1);
        cx.rows_holding(DataProduct::News, &[]).expect("rows");
        cx.listed_symbols(HashSet::new()).expect("symbols");
        cx.listed_sectors(HashSet::new()).expect("sectors");
        cx.listed_cusip("SPY").expect("a CUSIP");
        let _ = cx.chain_frame(row, 1);
        let _ = cx.sets();
        let _ = cx.tier();
        cx.roster_read_at().expect("read");
        cx.roster_row(None, "SPY").expect("a row");
        cx.roster_found(None, "SPY", 1).expect("rows");
        cx.roster_tradable(None).expect("rows");
        cx.serve(&ask).await.expect("served");
        cx.composed(Vec::new(), super::super::tick_channel(1).0)
            .await;
        let _ = cx.instrument_facts(&contract).await;
        let asked = host.0.lock().expect("the asks").clone();
        let doors = [
            "gate",
            "access",
            "seat_grants",
            "forget_grants",
            "why_not",
            "lapse",
            "moved",
            "keep_warm",
            "login",
            "login",
            "stored",
            "wall",
            "worker",
            "home",
            "range",
            "load",
            "write",
            "extend",
            "newest",
            "newest_each",
            "reusable",
            "rows_holding",
            "listed_symbols",
            "listed_sectors",
            "listed_cusip",
            "chain_frame",
            "sets",
            "tier",
            "roster_read_at",
            "roster_row",
            "roster_found",
            "roster_tradable",
            "serve",
            "composed",
            "instrument_facts",
        ];
        assert_eq!(asked, doors.map(|door| (door, "alpaca".to_string())));
    }

    /// A source of no provider, as an outside plugin might declare.
    struct Nowhere;

    static NOWHERE: Facts = Facts {
        id: "nowhere",
        ..Facts::NONE
    };

    #[async_trait::async_trait]
    impl Source for Nowhere {
        fn facts(&self) -> &'static Facts {
            &NOWHERE
        }

        fn seat(&self, _: &super::Cx) -> Option<super::Seated> {
            None
        }

        async fn probe(&self, _: &super::Cx) -> Option<super::Plan> {
            None
        }

        async fn read(
            &self,
            _: &super::Cx,
            _: &super::Unit,
        ) -> Result<serde_json::Value, VendorError> {
            Err(VendorError::NoSource("nowhere".into()))
        }
    }

    /// A compiled-in source's `permits` is held to a process source's floor of
    /// 2: the gate's bulk lanes hold half, so one leaves them none.
    #[test]
    fn permits_under_2_are_refused() {
        static ONE: Facts = Facts {
            id: "toy-permits-1",
            permits: 1,
            ..Facts::NONE
        };
        assert_eq!(
            admit(&[&ONE]),
            Err("source toy-permits-1: permits 2 or more".to_string())
        );
    }

    #[test]
    fn a_second_source_of_one_id_is_refused() {
        let mut vendors = Vendors::builtin();
        let held = vendors.held().makers.len();
        let fred = || std::sync::Arc::new(taji_fred::source::Fred::default()) as _;
        assert_eq!(
            vendors.add(vec![std::sync::Arc::new(fred)], Vec::new(), Vec::new()),
            Err("source fred: registered twice".to_string())
        );
        assert_eq!(vendors.held().makers.len(), held);
    }

    /// `Hub::venue` takes the first arm of an id: a second would bind with
    /// the first's login.
    #[test]
    fn a_second_arm_of_one_id_is_refused() {
        let mut vendors = Vendors::default();
        assert_eq!(
            vendors.add(
                Vec::new(),
                vec![std::sync::Arc::new(taji_alpaca::venue::Arm)],
                Vec::new()
            ),
            Ok(())
        );
        assert_eq!(
            vendors.add(
                Vec::new(),
                vec![std::sync::Arc::new(taji_tradestation::venue::Arm)],
                Vec::new()
            ),
            Ok(())
        );
        assert_eq!(
            vendors.add(
                Vec::new(),
                vec![std::sync::Arc::new(taji_alpaca::venue::Arm)],
                Vec::new()
            ),
            Err("venue alpaca: registered twice".to_string())
        );
        let ids: Vec<_> = vendors.seat().1.iter().map(|arm| arm.id()).collect();
        assert_eq!(ids, ["alpaca", "tradestation"]);
    }

    /// An arm of `id` on `facts` that binds nothing.
    struct Linking(&'static str, &'static VenueFacts);

    #[async_trait::async_trait]
    impl super::VenueArm for Linking {
        fn id(&self) -> &'static str {
            self.0
        }
        async fn bind(
            &self,
            _: &super::Cx,
            _: super::Bind<'_>,
        ) -> Result<super::Bound, super::BindError> {
            Err(super::TradingError::NoStoredCredentials.into())
        }
        fn facts(&self) -> &'static VenueFacts {
            self.1
        }
    }

    /// An auth of `id` that refuses every candidate.
    struct Refusing(&'static str);

    #[async_trait::async_trait]
    impl super::Auth for Refusing {
        fn id(&self) -> &'static str {
            self.0
        }
        fn hosts(&self, _: crate::Env) -> Vec<String> {
            Vec::new()
        }
        async fn check(&self, _: Candidate<'_>) -> LinkVerdict {
            LinkVerdict::Refused(taji_plugin::vendor::LinkRefusal::Method)
        }
    }

    static KEY_LINK: LinkFacts = LinkFacts::of(LinkMethod::Key);

    /// A venue whose facts declare no link has no use for an auth, and an
    /// id that is no venue's has none to declare one.
    #[test]
    fn an_auth_whose_venue_declares_no_link_is_refused() {
        static PLAIN: VenueFacts = VenueFacts {
            name: "No Link",
            handle: "nolink",
            records: &[(crate::Env::Paper, "nolink")],
            ..VenueFacts::NONE
        };
        let mut vendors = Vendors::default();
        let arm = || vec![std::sync::Arc::new(Linking("nolink", &PLAIN)) as _];
        let auth = || vec![std::sync::Arc::new(Refusing("nolink")) as _];
        assert_eq!(
            vendors.add(Vec::new(), arm(), auth()),
            Err("auth nolink: its venue declares no link".to_string())
        );
        assert_eq!(
            vendors.add(
                Vec::new(),
                Vec::new(),
                vec![std::sync::Arc::new(Refusing("nowhere-venue"))]
            ),
            Err("auth nowhere-venue: its venue declares no link".to_string())
        );
        assert!(
            vendors.seat().1.is_empty(),
            "the refused arm is not registered"
        );
        assert_eq!(vendors.add(Vec::new(), arm(), Vec::new()), Ok(()));
    }

    /// A plugin venue that declares a link and registers no auth could never
    /// link: it is refused whole.
    #[test]
    fn a_declared_link_with_no_auth_is_refused() {
        static TOY: VenueFacts = VenueFacts {
            name: "Toy",
            handle: "toy",
            records: &[(crate::Env::Paper, "toy")],
            link: Some(&KEY_LINK),
            ..VenueFacts::NONE
        };
        let mut vendors = Vendors::default();
        let arm = || vec![std::sync::Arc::new(Linking("toy", &TOY)) as _];
        assert_eq!(
            vendors.add(Vec::new(), arm(), Vec::new()),
            Err("venue toy: declares a link and registers no auth".to_string())
        );
        assert!(vendors.seat().1.is_empty());
        assert_eq!(
            vendors.add(
                Vec::new(),
                arm(),
                vec![std::sync::Arc::new(Refusing("toy"))]
            ),
            Ok(())
        );
        assert!(vendors.auth("toy").is_some());
    }

    /// The link verbs take the first auth of an id: a second is refused.
    #[test]
    fn a_second_auth_of_one_id_is_refused() {
        static SECOND: VenueFacts = VenueFacts {
            name: "Second",
            handle: "second",
            records: &[(crate::Env::Paper, "second")],
            link: Some(&KEY_LINK),
            ..VenueFacts::NONE
        };
        let mut vendors = Vendors::default();
        let auth = || std::sync::Arc::new(Refusing("second")) as _;
        assert_eq!(
            vendors.add(
                Vec::new(),
                vec![std::sync::Arc::new(Linking("second", &SECOND))],
                vec![auth(), auth()]
            ),
            Err("auth second: registered twice".to_string())
        );
        assert!(vendors.auth("second").is_none());
    }

    #[test]
    fn a_non_variant_id_is_registered() {
        let mut vendors = Vendors::default();
        assert_eq!(
            vendors.add(
                vec![std::sync::Arc::new(|| std::sync::Arc::new(Nowhere) as _)],
                Vec::new(),
                Vec::new()
            ),
            Ok(())
        );
        let p = ProviderId::from_wire("nowhere").expect("registered");
        assert!(std::ptr::eq(super::facts(p).expect("admitted"), &NOWHERE));
    }

    struct ToyX;

    fn toy_rows(product: super::DataProduct, raw: &serde_json::Value, _seen: i64) -> super::Rows {
        use taji_brokerage::reference;
        if product != super::DataProduct::IndexDaily {
            return super::Rows::None;
        }
        let row = |row: &serde_json::Value| {
            serde_json::from_value::<reference::index_daily::Row>(row.clone()).ok()
        };
        super::Rows::IndexDaily(
            raw["rows"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(row)
                .collect(),
        )
    }

    static TOY_X: Facts = Facts {
        id: "toy-x",
        reads: &[(
            super::InstrumentClass::Index,
            super::DataProduct::IndexDaily,
            super::Span::History,
        )],
        permits: 2,
        rows: toy_rows,
        ..Facts::NONE
    };

    #[async_trait::async_trait]
    impl Source for ToyX {
        fn facts(&self) -> &'static Facts {
            &TOY_X
        }

        fn seat(&self, _: &super::Cx) -> Option<super::Seated> {
            Some(super::Seated {
                history: None,
                live: None,
                kept: true,
            })
        }

        async fn probe(&self, _: &super::Cx) -> Option<super::Plan> {
            None
        }

        async fn read(
            &self,
            _: &super::Cx,
            _: &super::Unit,
        ) -> Result<serde_json::Value, VendorError> {
            Ok(serde_json::json!({
                "rows": [
                    {
                        "symbol": "$TOY",
                        "ts_utc": 1_704_153_600_i64,
                        "open": "10.0",
                        "high": "12.0",
                        "low": "9.5",
                        "close": "11.0",
                        "knowable_utc": 1_704_153_600_i64,
                    },
                    {
                        "symbol": "$TOY",
                        "ts_utc": 1_704_240_000_i64,
                        "open": "11.0",
                        "high": "13.0",
                        "low": "10.5",
                        "close": "12.5",
                        "knowable_utc": 1_704_240_000_i64,
                    },
                ]
            }))
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_registered_source_serves_a_pinned_read() {
        use arrow::array::AsArray;
        use arrow::datatypes::Int64Type;
        use taji_brokerage::{Get, Policy, Source as AnswerSource, Subject};

        let mut vendors = Vendors::default();
        vendors
            .add(
                vec![std::sync::Arc::new(|| std::sync::Arc::new(ToyX) as _)],
                Vec::new(),
                Vec::new(),
            )
            .expect("registered");
        let toy = ProviderId::from_wire("toy-x").expect("toy-x");
        let store = crate::hub::store::Store::temp();
        let hub = super::Hub::sourced(
            vec![(
                taji_alpaca::provider(),
                crate::hub::fake::FakeStream::new() as _,
            )],
            vec![std::sync::Arc::new(ToyX)],
            tokio::runtime::Handle::current(),
            store.clone(),
        );
        hub.reseat(toy);
        assert!(hub.gate(toy).is_ok());
        assert_eq!(hub.linked(), vec![taji_alpaca::provider(), toy]);
        assert_eq!(hub.linked().last(), Some(&toy));

        let asked: Subject = "index:$TOY".parse().expect("an index");
        let g = Get {
            from: Some(1_704_153_600),
            provider: Some(toy),
            ..Get::new(super::DataProduct::IndexDaily, vec![asked], 1_704_326_400)
        };
        let policy = Policy {
            provider: Some(toy),
            ..Policy::default()
        };
        let answer = crate::hub::fake::reference_answer(&hub, &g, &policy, 1_704_412_800)
            .await
            .expect("answered");
        let [part] = answer.parts.as_slice() else {
            panic!("one part: {answer:?}");
        };
        assert_eq!(part.provider, Some(toy));
        assert_eq!(part.source, AnswerSource::Vendor);
        let stamps = part
            .rows
            .batch()
            .expect("rows")
            .column_by_name("ts_utc")
            .expect("ts_utc")
            .as_primitive::<Int64Type>()
            .values()
            .to_vec();
        assert_eq!(stamps, vec![1_704_153_600, 1_704_240_000]);
    }

    /// A source seated on no key, declaring `.0`.
    struct Keyless(&'static Facts);

    #[async_trait::async_trait]
    impl Source for Keyless {
        fn facts(&self) -> &'static Facts {
            self.0
        }

        fn seat(&self, _: &super::Cx) -> Option<super::Seated> {
            Some(super::Seated {
                history: None,
                live: None,
                kept: true,
            })
        }

        async fn probe(&self, _: &super::Cx) -> Option<super::Plan> {
            None
        }

        async fn read(
            &self,
            _: &super::Cx,
            _: &super::Unit,
        ) -> Result<serde_json::Value, VendorError> {
            Ok(serde_json::Value::Null)
        }
    }

    static TIE_A: Facts = Facts {
        id: "tie-a",
        permits: 2,
        ..Facts::NONE
    };
    static TIE_B: Facts = Facts {
        id: "tie-b",
        permits: 2,
        ..Facts::NONE
    };

    /// Two sources the build does not name follow every one it does, by id,
    /// whichever registered or linked first.
    #[tokio::test(flavor = "multi_thread")]
    async fn unnamed_sources_order_by_id() {
        crate::hub::plugin::seeded();
        let b = ProviderId::register(TIE_B.id).expect("tie-b");
        let a = ProviderId::register(TIE_A.id).expect("tie-a");
        let named = ProviderId::from_wire(crate::hub::ties::build().seat[0]).expect("named");
        for linked in [[b, a], [a, b]] {
            let hub = super::Hub::sourced(
                vec![(named, crate::hub::fake::FakeStream::new() as _)],
                vec![
                    std::sync::Arc::new(Keyless(&TIE_B)),
                    std::sync::Arc::new(Keyless(&TIE_A)),
                ],
                tokio::runtime::Handle::current(),
                crate::hub::store::Store::temp(),
            );
            for p in linked {
                hub.reseat(p);
            }
            assert_eq!(hub.linked(), vec![named, a, b], "{linked:?}");
        }
    }

    /// A keyless source of its own product, `toy-own.levels`: a read answers
    /// two rows, `$BAD` a row with a key off its columns; each stream is one
    /// upstream whose sender `.1` records, and its words `.2`.
    struct ToyOwn(&'static Facts, Opens, Worded);

    /// Each `open_ticks` call's words.
    type Worded = std::sync::Arc<std::sync::Mutex<Vec<std::collections::BTreeMap<String, String>>>>;

    /// One facts for the process: a second under its id is refused.
    fn toy_own() -> (super::DataProduct, &'static Facts) {
        use arrow::datatypes::{DataType, Field, Schema};
        static TOY: std::sync::OnceLock<(super::DataProduct, &'static Facts)> =
            std::sync::OnceLock::new();
        *TOY.get_or_init(|| {
            let product = super::DataProduct::register(
                "toy-own.levels",
                "A toy ladder",
                &[("lens".to_string(), "gamma".to_string())],
                std::sync::Arc::new(Schema::new(vec![
                    Field::new("ts_utc", DataType::Int64, false),
                    Field::new("price", taji_brokerage::read::DEC, false),
                    // Stamped by the host on a process source's rows.
                    Field::new("knowable_utc", DataType::Int64, false),
                ])),
            )
            .expect("registered");
            let reads = [super::Span::History, super::Span::Live]
                .map(|span| (super::InstrumentClass::Index, product, span));
            let facts = Box::leak(Box::new(Facts {
                id: "toy-own",
                reads: Box::leak(Box::new(reads)),
                permits: 2,
                ..Facts::NONE
            }));
            (product, &*facts)
        })
    }

    #[async_trait::async_trait]
    impl Source for ToyOwn {
        fn facts(&self) -> &'static Facts {
            self.0
        }

        fn seat(&self, _: &super::Cx) -> Option<super::Seated> {
            Some(super::Seated {
                history: None,
                live: None,
                kept: true,
            })
        }

        async fn probe(&self, _: &super::Cx) -> Option<super::Plan> {
            None
        }

        async fn read(
            &self,
            _: &super::Cx,
            ask: &super::Unit,
        ) -> Result<serde_json::Value, VendorError> {
            let mut row = serde_json::json!({ "ts_utc": 1_704_240_000_i64, "price": "20.75", "knowable_utc": 1_704_240_000_i64 });
            if ask.symbol().as_deref() == Some("$BAD") {
                row["level"] = 1.into();
            }
            Ok(serde_json::json!({ "rows": [
                { "ts_utc": 1_704_153_600_i64, "price": "20.50", "knowable_utc": 1_704_153_600_i64 },
                row,
            ]}))
        }

        fn open_ticks(
            &self,
            cx: &super::Cx,
            ask: &taji_plugin::vendor::TickAsk,
            tx: crate::hub::TickTx,
        ) -> Result<tokio::task::AbortHandle, VendorError> {
            self.1.lock().expect("the opens").push(tx.downgrade());
            self.2.lock().expect("the asks").push(ask.words.clone());
            Ok(cx.spawn(async move {
                let _held = tx;
                std::future::pending::<()>().await;
            }))
        }
    }

    /// A hub linked to `toy-own` alone, each upstream's sender onto `opens`
    /// and its words onto `asked`.
    fn toy_own_hub(
        opens: &Opens,
        asked: &Worded,
    ) -> (std::sync::Arc<super::Hub>, ProviderId, super::DataProduct) {
        let (product, facts) = toy_own();
        let mut vendors = Vendors::default();
        let made = (opens.clone(), asked.clone());
        vendors
            .add(
                vec![std::sync::Arc::new(move || {
                    std::sync::Arc::new(ToyOwn(facts, made.0.clone(), made.1.clone())) as _
                })],
                Vec::new(),
                Vec::new(),
            )
            .expect("registered");
        let toy = ProviderId::from_wire("toy-own").expect("toy-own");
        let hub = super::Hub::sourced(
            Vec::new(),
            vec![std::sync::Arc::new(ToyOwn(
                facts,
                opens.clone(),
                asked.clone(),
            ))],
            tokio::runtime::Handle::current(),
            crate::hub::store::Store::temp(),
        );
        hub.reseat(toy);
        (hub, toy, product)
    }

    /// A plugin's own product is a hub product: a pinned get answers its
    /// batch on its schema, a row off its columns that symbol's `missing`,
    /// and two streams share one upstream and each reads its frame.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_registered_product_reads_and_streams_through_the_hub() {
        use taji_brokerage::{Get, Policy, StreamAsk, Subject, Update};

        let opens = Opens::default();
        let (hub, toy, product) = toy_own_hub(&opens, &Worded::default());
        let policy = Policy {
            provider: Some(toy),
            ..Policy::default()
        };

        let (good, bad): (Subject, Subject) = (
            "index:$TOY".parse().expect("an index"),
            "index:$BAD".parse().expect("an index"),
        );
        let g = Get {
            from: Some(1_704_067_200),
            provider: Some(toy),
            ..Get::new(product, vec![good.clone(), bad.clone()], 1_706_745_600)
        };
        let answer = crate::hub::fake::reference_answer(&hub, &g, &policy, 1_706_832_000)
            .await
            .expect("answered");
        let [part] = answer.parts.as_slice() else {
            panic!("one part: {answer:?}");
        };
        assert_eq!(
            (part.symbol.as_ref(), part.provider),
            (Some(&good), Some(toy))
        );
        let batch = part.rows.batch().expect("rows");
        assert_eq!(batch.schema(), product.own().expect("its own").schema);
        assert_eq!(batch.num_rows(), 2);
        let [missing] = answer.missing.as_slice() else {
            panic!("one missing: {answer:?}");
        };
        assert_eq!(missing.symbol, bad);
        assert!(
            matches!(&missing.error, taji_brokerage::ReadError::Vendor { provider, reason, .. }
                if *provider == toy && reason.contains("row 1: no column level")),
            "{:?}",
            missing.error
        );

        let ask = StreamAsk {
            product,
            symbols: vec![good.clone()],
            timeframe: None,
            since_utc: None,
            session: None,
            words: std::collections::BTreeMap::new(),
        };
        let mut first = hub.stream(&ask, &policy).expect("streamed");
        let mut second = hub.stream(&ask, &policy).expect("streamed");
        let tx = {
            let opened = opens.lock().expect("the opens");
            assert_eq!(opened.len(), 1, "two consumers, one open_ticks");
            opened[0].upgrade().expect("its task holds the sender")
        };
        let frame = product
            .batch(&serde_json::json!([{ "ts_utc": 1_706_832_000_i64, "price": "21.00", "knowable_utc": 1_706_832_000_i64 }]))
            .expect("a frame");
        tx.send(super::TickEvent::Batch(frame.clone()))
            .expect("two consumers");
        for feed in [&mut first, &mut second] {
            let update = tokio::time::timeout(crate::hub::fake::HANG, feed.recv())
                .await
                .expect("a frame in time");
            match update {
                Some(Update::Batch {
                    product: framed,
                    symbol,
                    provider,
                    batch,
                }) => {
                    assert_eq!((framed, symbol, provider), (product, good.clone(), toy));
                    assert_eq!(batch, frame);
                }
                other => panic!("not its frame: {other:?}"),
            }
        }
    }

    /// A plugin's own rows written through its door are what its next load
    /// reads: a pushed row streamed is a row read, never behind the queue.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_own_products_load_reads_the_rows_written_before_it() {
        use taji_plugin::vendor::{Host, ProductKey};

        let (hub, toy, product) = toy_own_hub(&Opens::default(), &Worded::default());
        let door = super::Door(std::sync::Arc::downgrade(&hub));
        let key = ProductKey {
            provider: toy,
            product,
            class: super::InstrumentClass::Index,
            symbol: Some("$TOY".into()),
            session: taji_brokerage::EquitySession::Regular,
            asked: None,
        };
        for ts in 1..=20_i64 {
            let row = serde_json::json!({ "ts_utc": ts, "price": "1", "knowable_utc": ts });
            door.write("toy-own", &key, &[(ts, row.to_string())], (1, ts + 1), ts)
                .expect("queued");
            let loaded = door.load("toy-own", &key, 0, ts + 1).expect("loaded");
            assert_eq!(loaded.len(), usize::try_from(ts).unwrap(), "after row {ts}");
        }
    }

    /// A plugin's door restates a row it writes again and adds one it extends.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_own_products_extend_adds_the_row_a_write_restates() {
        use taji_plugin::vendor::{Host, ProductKey};

        let (hub, toy, product) = toy_own_hub(&Opens::default(), &Worded::default());
        let door = super::Door(std::sync::Arc::downgrade(&hub));
        let key = ProductKey {
            provider: toy,
            product,
            class: super::InstrumentClass::Index,
            symbol: Some("$TOY".into()),
            session: taji_brokerage::EquitySession::Regular,
            asked: None,
        };
        let row = serde_json::json!({ "ts_utc": 5, "price": "1", "knowable_utc": 5 });
        let rows = [(5, row.to_string())];
        let held = || door.load("toy-own", &key, 0, 10).expect("loaded").len();
        door.write("toy-own", &key, &rows, (5, 6), 5)
            .expect("queued");
        door.write("toy-own", &key, &rows, (5, 6), 5)
            .expect("queued");
        assert_eq!(held(), 1);
        door.extend("toy-own", &key, &rows, (5, 6), 5)
            .expect("queued");
        assert_eq!(held(), 2);
    }

    /// A plugin product's stream takes the words its manifest declares, each
    /// value its own upstream handed them, and refuses any other word.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_registered_products_stream_takes_its_own_words() {
        use taji_brokerage::{Policy, ReadError, StreamAsk};

        let (opens, asked) = (Opens::default(), Worded::default());
        let (hub, toy, product) = toy_own_hub(&opens, &asked);
        let policy = Policy {
            provider: Some(toy),
            ..Policy::default()
        };
        let worded = |word: &str, value: &str| StreamAsk {
            product,
            symbols: vec!["index:$TOY".parse().expect("an index")],
            timeframe: None,
            since_utc: None,
            session: None,
            words: [(word.to_string(), value.to_string())].into(),
        };
        let delta = hub.stream(&worded("lens", "delta"), &policy);
        let gamma = hub.stream(&worded("lens", "gamma"), &policy);
        assert!(delta.is_ok() && gamma.is_ok(), "{delta:?} {gamma:?}");
        let lens = |value: &str| {
            std::collections::BTreeMap::from([("lens".to_string(), value.to_string())])
        };
        assert_eq!(
            *asked.lock().expect("the asks"),
            vec![lens("delta"), lens("gamma")],
            "a word's value keys its upstream"
        );
        assert!(matches!(
            hub.stream(&worded("expiries", "all"), &policy),
            Err(ReadError::BadAsk { reason }) if reason == "a toy-own.levels stream does not take expiries"
        ));
    }

    /// Each `open_ticks` call's sender, held weak as the hub holds it.
    type Opens = std::sync::Arc<std::sync::Mutex<Vec<crate::hub::WeakTickTx>>>;

    /// A keyless source streaming `index` quotes, its every upstream a task
    /// holding the one strong sender.
    struct ToyLive(Opens);

    static TOY_LIVE: Facts = Facts {
        id: "toy-live",
        reads: &[(
            super::InstrumentClass::Index,
            super::DataProduct::Quotes,
            super::Span::Live,
        )],
        permits: 2,
        ..Facts::NONE
    };

    #[async_trait::async_trait]
    impl Source for ToyLive {
        fn facts(&self) -> &'static Facts {
            &TOY_LIVE
        }

        fn seat(&self, _: &super::Cx) -> Option<super::Seated> {
            Some(super::Seated {
                history: None,
                live: None,
                kept: true,
            })
        }

        async fn probe(&self, _: &super::Cx) -> Option<super::Plan> {
            None
        }

        async fn read(
            &self,
            _: &super::Cx,
            ask: &super::Unit,
        ) -> Result<serde_json::Value, VendorError> {
            Err(VendorError::NoSource(ask.product.wire().into()))
        }

        fn open_ticks(
            &self,
            cx: &super::Cx,
            _: &taji_plugin::vendor::TickAsk,
            tx: crate::hub::TickTx,
        ) -> Result<tokio::task::AbortHandle, VendorError> {
            self.0.lock().expect("the opens").push(tx.downgrade());
            Ok(cx.spawn(async move {
                let _held = tx;
                std::future::pending::<()>().await;
            }))
        }
    }

    /// A registered provider's stream rides the hub's one upstream per ask:
    /// picked for a pin, opened once for two consumers, its `Lapsed` theirs.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_registered_source_streams_a_pinned_quote() {
        use taji_brokerage::{Policy, StreamAsk, Update};

        let opens = Opens::default();
        let mut vendors = Vendors::default();
        let made = opens.clone();
        vendors
            .add(
                vec![std::sync::Arc::new(move || {
                    std::sync::Arc::new(ToyLive(made.clone())) as _
                })],
                Vec::new(),
                Vec::new(),
            )
            .expect("registered");
        let toy = ProviderId::from_wire("toy-live").expect("toy-live");
        let hub = super::Hub::sourced(
            Vec::new(),
            vec![std::sync::Arc::new(ToyLive(opens.clone()))],
            tokio::runtime::Handle::current(),
            crate::hub::store::Store::temp(),
        );
        hub.reseat(toy);
        let ask = StreamAsk {
            product: super::DataProduct::Quotes,
            symbols: vec!["index:$TOY".parse().expect("an index")],
            timeframe: None,
            since_utc: None,
            session: None,
            words: std::collections::BTreeMap::new(),
        };
        let policy = Policy {
            provider: Some(toy),
            ..Policy::default()
        };
        let mut first = hub.stream(&ask, &policy).expect("streamed");
        let mut second = hub.stream(&ask, &policy).expect("streamed");
        assert_eq!((first.provider(), second.provider()), (toy, toy));
        let tx = {
            let opened = opens.lock().expect("the opens");
            assert_eq!(opened.len(), 1, "two consumers, one open_ticks");
            opened[0].upgrade().expect("its task holds the sender")
        };
        tx.send(super::TickEvent::Lapsed("toy-live: gone".into()))
            .expect("two consumers");
        for feed in [&mut first, &mut second] {
            assert!(
                matches!(&feed.drain()[..], [Update::Lapsed { reason, .. }] if reason == "toy-live: gone"),
                "each consumer reads the Lapsed"
            );
        }
    }

    /// [`ToyLive`] replaying its last two hours.
    struct ToyReplay;

    static TOY_REPLAY: Facts = Facts {
        id: "toy-replay",
        words: &[(super::DataProduct::Quotes, super::Span::Live, "from")],
        replay_s: Some(5_400),
        ..TOY_LIVE
    };

    #[async_trait::async_trait]
    impl Source for ToyReplay {
        fn facts(&self) -> &'static Facts {
            &TOY_REPLAY
        }

        fn seat(&self, cx: &super::Cx) -> Option<super::Seated> {
            ToyLive(Opens::default()).seat(cx)
        }

        async fn probe(&self, _: &super::Cx) -> Option<super::Plan> {
            None
        }

        async fn read(
            &self,
            cx: &super::Cx,
            ask: &super::Unit,
        ) -> Result<serde_json::Value, VendorError> {
            ToyLive(Opens::default()).read(cx, ask).await
        }
    }

    /// A `from` past a source's `replay_s` is its `no_replay`, the window in
    /// its own unit (a 90-minute window is not 1 hour).
    #[tokio::test(flavor = "multi_thread")]
    async fn a_from_past_its_replay_window_is_no_replay() {
        let mut vendors = Vendors::default();
        vendors
            .add(
                vec![std::sync::Arc::new(|| std::sync::Arc::new(ToyReplay) as _)],
                Vec::new(),
                Vec::new(),
            )
            .expect("registered");
        let toy = ProviderId::from_wire("toy-replay").expect("toy-replay");
        let hub = super::Hub::sourced(
            Vec::new(),
            vec![std::sync::Arc::new(ToyReplay)],
            tokio::runtime::Handle::current(),
            crate::hub::store::Store::temp(),
        );
        hub.reseat(toy);
        let from = (chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now())
            .timestamp()
            - 3 * 3_600)
            .to_string();
        let ask = taji_brokerage::StreamAsk {
            product: super::DataProduct::Quotes,
            symbols: vec!["index:$TOY".parse().expect("an index")],
            timeframe: None,
            since_utc: None,
            session: None,
            words: std::collections::BTreeMap::from([("from".into(), from)]),
        };
        let policy = taji_brokerage::Policy {
            provider: Some(toy),
            ..taji_brokerage::Policy::default()
        };
        match hub.stream(&ask, &policy) {
            Err(taji_brokerage::ReadError::NoReplay { provider, reason }) => {
                assert_eq!(provider, toy);
                assert_eq!(reason, "toy-replay replays its last 90 minutes alone");
            }
            other => panic!("not no_replay: {:?}", other.map(|feed| feed.provider())),
        }
    }

    /// The same facts again add nothing; other facts under one id are refused.
    #[test]
    fn facts_are_admitted_once_per_id() {
        static OTHER: Facts = Facts {
            id: "massive",
            ..Facts::NONE
        };
        assert_eq!(admit(&[&taji_massive::source::FACTS]), Ok(()));
        assert_eq!(
            admit(&[&OTHER]),
            Err("massive is another source's id".to_string())
        );
        let held = super::facts(taji_massive::provider()).expect("massive's facts");
        assert!(std::ptr::eq(held, &taji_massive::source::FACTS));
    }

    /// Facts admitted together go in together or not at all.
    #[test]
    fn a_batch_with_one_refused_facts_admits_none() {
        static FRESH: Facts = Facts {
            id: "synthetic",
            ..Facts::NONE
        };
        static OTHER: Facts = Facts {
            id: "massive",
            ..Facts::NONE
        };
        assert_eq!(
            admit(&[&FRESH, &OTHER]),
            Err("massive is another source's id".to_string())
        );
        assert!(super::facts(ProviderId::SYNTHETIC).is_none());
    }

    /// `id`'s facts in the run-time table.
    fn admitted_as(id: &str) -> Option<&'static Facts> {
        super::admitted()
            .iter()
            .copied()
            .find(|facts| facts.id == id)
    }

    /// One swap retracts a source's facts and admits another's: an update
    /// under the same id, then a different id in its place.
    #[test]
    fn a_swap_admits_and_retracts_in_one_step() {
        static FIRST: Facts = Facts {
            id: "toy-l13-1",
            ..Facts::NONE
        };
        static UPDATED: Facts = Facts {
            id: "toy-l13-1",
            permits: 2,
            ..Facts::NONE
        };
        static NEXT: Facts = Facts {
            id: "toy-l13-2",
            ..Facts::NONE
        };
        assert_eq!(super::swap(&[], &[&FIRST]), Ok(()));
        assert_eq!(super::swap(&["toy-l13-1"], &[&UPDATED]), Ok(()));
        assert!(admitted_as("toy-l13-1").is_some_and(|held| std::ptr::eq(held, &UPDATED)));
        assert_eq!(super::swap(&["toy-l13-1"], &[&NEXT]), Ok(()));
        assert!(admitted_as("toy-l13-1").is_none());
        assert!(admitted_as("toy-l13-2").is_some_and(|held| std::ptr::eq(held, &NEXT)));
    }

    /// A swap refused by a clash among the incoming facts retracts nothing
    /// and admits nothing.
    #[test]
    fn a_refused_swap_leaves_the_table() {
        static HELD: Facts = Facts {
            id: "toy-l13-3",
            ..Facts::NONE
        };
        static IN: Facts = Facts {
            id: "toy-l13-4",
            ..Facts::NONE
        };
        static CLASH: Facts = Facts {
            id: "toy-l13-4",
            permits: 2,
            ..Facts::NONE
        };
        assert_eq!(super::swap(&[], &[&HELD]), Ok(()));
        assert_eq!(
            super::swap(&["toy-l13-3"], &[&IN, &CLASH]),
            Err("toy-l13-4 is another source's id".to_string())
        );
        assert!(admitted_as("toy-l13-3").is_some_and(|held| std::ptr::eq(held, &HELD)));
        assert!(admitted_as("toy-l13-4").is_none());
    }

    /// A test's hub over a hand-built arm list is held to the one-arm-a-venue
    /// rule as a boot is.
    #[test]
    #[should_panic(expected = "venue alpaca: registered twice")]
    fn a_test_hub_over_two_arms_of_one_venue_is_refused() {
        Vendors::of(
            Vec::new(),
            vec![
                std::sync::Arc::new(taji_alpaca::venue::Arm),
                std::sync::Arc::new(taji_alpaca::venue::Arm),
            ],
        );
    }

    /// A hub over no source has no gate for a provider, through the hub or
    /// through a source's own door; one over two has a gate for each and for
    /// the composed series.
    #[tokio::test]
    async fn a_hub_has_a_gate_for_each_of_its_sources_and_no_other() {
        let hub = |sources: Vec<std::sync::Arc<dyn Source>>| {
            super::Hub::sourced(
                Vec::new(),
                sources,
                tokio::runtime::Handle::current(),
                crate::hub::store::Store::temp(),
            )
        };
        let none = hub(Vec::new());
        let refused = |e: VendorError| matches!(&e, VendorError::NoSource(why) if why == "massive is not registered");
        assert!(
            (none
                .gate(taji_massive::provider())
                .map_err(VendorError::from))
            .is_err_and(refused)
        );
        let called = none
            .cx(taji_massive::provider())
            .call(async { Ok(()) })
            .await;
        assert!(called.is_err_and(refused));

        let sources: Vec<std::sync::Arc<dyn Source>> = vec![
            std::sync::Arc::new(taji_fred::source::Fred::default()),
            std::sync::Arc::new(taji_massive::source::Massive::default()),
        ];
        let two = hub(sources);
        for p in [
            taji_fred::provider(),
            taji_massive::provider(),
            ProviderId::SYNTHETIC,
        ] {
            assert!(two.gate(p).is_ok(), "{p:?}");
        }
        assert!(
            two.cx(taji_fred::provider())
                .call(async { Ok(()) })
                .await
                .is_ok()
        );
    }
}
