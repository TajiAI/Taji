//! What each linked key's plan grants, per provider × class (× product): one
//! store per hub, read by routing ([`super::source`]), the read walk and
//! coverage.
//!
//! - A product's access is its learned one, else the product's grant,
//!   else the class's, else, where no plan gates the provider's class
//!   ([`products::gated`]), the product's declared one (`Facts::live_access`)
//!   or `realtime`, else unknown.
//! - A class's bars depth is its bars row's, narrowed by the plan's:
//!   the later start at the read's instant wins.
//! - History and now reads refuse only a refused product; an unknown plan
//!   ranks after a known one. A stream also refuses a history-only product,
//!   delayed bars without `lagged`, and an unknown plan unless the provider
//!   streams one ([`products::unknown_streams`]); it ranks real-time, then
//!   unknown, then delayed.
//! - A refusal learned off a stream refuses only streaming (`history`); one
//!   off a read refuses every span, and is never loosened by a stream's.
//! - The probed grants are `<state dir>/sources/grants.json`, which readers
//!   with no hub load; learned refusals are memory only.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Map, Value, json};
use taji_brokerage::data_request::{Access, Depth};
use taji_brokerage::{DataProduct, InstrumentClass, Interval, ProviderId};

use super::plugin::bars_cap;
use super::products::{self, Span};

pub use taji_plugin::vendor::ClassGrant;

#[derive(Debug, Clone, Default)]
pub struct Grants {
    probed: BTreeMap<ProviderId, BTreeMap<InstrumentClass, ClassGrant>>,
    learned: BTreeMap<(ProviderId, InstrumentClass, DataProduct), Access>,
}

impl Grants {
    /// Seat `classes` as probed grants for `p`. Tests only.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn with_probed(
        mut self,
        p: ProviderId,
        classes: BTreeMap<InstrumentClass, Option<ClassGrant>>,
    ) -> Self {
        let probed = self.probed.entry(p).or_default();
        for (class, grant) in classes {
            if let Some(grant) = grant {
                probed.insert(class, grant);
            }
        }
        self
    }

    /// What `p`'s plan lets it do with `class`, or `product` of it; `None`
    /// unknown.
    #[must_use]
    pub fn access(
        &self,
        p: ProviderId,
        class: InstrumentClass,
        product: Option<DataProduct>,
    ) -> Option<Access> {
        if let Some(learned) = product.and_then(|product| self.learned.get(&(p, class, product))) {
            return Some(*learned);
        }
        let grant = self.class(p, class);
        grant
            .and_then(|g| g.products.get(&product?).copied())
            .or_else(|| grant?.access)
            .or_else(|| (!products::gated(p, class)).then(|| declared(p, class, product)))
    }

    /// How far back `p` serves `class` bars at `interval` read at `now`,
    /// `None` unmeasured.
    #[must_use]
    pub fn depth(
        &self,
        p: ProviderId,
        class: InstrumentClass,
        interval: Interval,
        now: i64,
    ) -> Option<Depth> {
        let plan = self.class(p, class).and_then(|g| g.depth);
        match (row_depth(p, class, interval), plan) {
            (Some(row), Some(plan)) if plan.start(now) > row.start(now) => Some(plan),
            (row, plan) => row.or(plan),
        }
    }

    /// Each class `p` serves bars of as its access word, `null` unknown.
    #[must_use]
    pub fn words(&self, p: ProviderId) -> Value {
        (self.classes(p).into_iter())
            .map(|(class, access)| (class.wire().to_string(), access.map(Access::wire).into()))
            .collect::<Map<_, _>>()
            .into()
    }

    /// Each class `p` serves bars of and its access, `None` unknown.
    #[must_use]
    pub fn classes(&self, p: ProviderId) -> Vec<(InstrumentClass, Option<Access>)> {
        (bars_cap(p).into_iter())
            .flat_map(|cap| cap.classes)
            .map(|class| (*class, self.access(p, *class, None)))
            .collect()
    }

    /// `p`'s `class` grant as coverage states it: the plan's own depth, the
    /// access resolved, a learned access among `products`; `None` where Taji
    /// models no plan for `p` (routing's real-time fallback is no measured
    /// grant).
    #[must_use]
    pub fn grant(&self, p: ProviderId, class: InstrumentClass) -> Option<ClassGrant> {
        if !products::gated(p, class) {
            return None;
        }
        let held = self.class(p, class).cloned().unwrap_or_default();
        let mut grant = ClassGrant {
            access: self.access(p, class, None),
            ..held
        };
        let learned = self
            .learned
            .iter()
            .filter(|((lp, lc, _), _)| (*lp, *lc) == (p, class));
        for ((_, _, product), access) in learned {
            grant.products.insert(*product, *access);
        }
        Some(grant)
    }

    /// `p`'s grants on its `tier` ([`super::plugin::Facts::tiers`]), as a boot
    /// off its marker seats them. Tests only.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn tier(p: ProviderId, tier: &str) -> Self {
        let plan = tier_plan(p, tier).expect("a tier its facts name");
        let held = Mutex::new(Self::default());
        seat(&held, Path::new(""), p, plan);
        held.into_inner().expect("unpoisoned")
    }

    /// The grants `<state_dir>/sources/grants.json` holds; none where it does
    /// not read.
    #[must_use]
    pub fn load(state_dir: &Path) -> Self {
        let held: Value = std::fs::read_to_string(file(state_dir))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let probed = held
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(p, classes)| {
                let classes = classes
                    .as_object()?
                    .iter()
                    .filter_map(|(class, word)| {
                        Some((InstrumentClass::of_wire(class)?, grant_of(word)))
                    })
                    .collect();
                Some((ProviderId::register(p).ok()?, classes))
            })
            .collect();
        Self {
            probed,
            learned: BTreeMap::new(),
        }
    }

    /// `self` with `p`'s `class` grant seated as a probe would seat it.
    #[must_use]
    pub fn with(mut self, p: ProviderId, class: InstrumentClass, grant: ClassGrant) -> Self {
        self.probed.entry(p).or_default().insert(class, grant);
        self
    }

    fn class(&self, p: ProviderId, class: InstrumentClass) -> Option<&ClassGrant> {
        self.probed.get(&p)?.get(&class)
    }

    /// Writes the probed grants under `state_dir`; none where it is empty (a
    /// test hub).
    fn save(&self, state_dir: &Path) {
        if state_dir.as_os_str().is_empty() {
            return;
        }
        let words: Map<String, Value> = self
            .probed
            .iter()
            .map(|(p, classes)| {
                let classes: Map<String, Value> = classes
                    .iter()
                    .map(|(class, grant)| (class.wire().to_string(), class_word(grant)))
                    .collect();
                (p.wire().to_string(), classes.into())
            })
            .collect();
        let written =
            taji_persist::write_atomic(&file(state_dir), Value::from(words).to_string().as_bytes());
        if let Err(why) = written {
            log::warn!("hub: {} not written ({why})", file(state_dir).display());
        }
    }
}

/// How `p` declares it streams `product` of an ungated `class`
/// ([`super::plugin::Facts::live_access`]); real-time where it declares nothing.
fn declared(p: ProviderId, class: InstrumentClass, product: Option<DataProduct>) -> Access {
    (super::plugin::facts(p).into_iter())
        .flat_map(|facts| facts.live_access)
        .find(|&&(c, d, _)| c == class && Some(d) == product)
        .map_or(Access::Realtime, |&(.., access)| access)
}

/// The plan `p`'s facts name for `tier` ([`super::plugin::Facts::tiers`]);
/// `None` where `p` declares no such tier or no facts are admitted. Tests only.
#[cfg(any(test, feature = "test-support"))]
#[must_use]
pub fn tier_plan(p: ProviderId, tier: &str) -> Option<super::plugin::Plan> {
    let (_, plan) = (super::plugin::facts(p).into_iter())
        .flat_map(|facts| facts.tiers)
        .find(|(word, _)| *word == tier)?;
    Some(plan())
}

/// Real-time on each class TradeStation's bind probe asks: what it seats for
/// an entitled sign-in. Tests only.
#[cfg(any(test, feature = "test-support"))]
#[must_use]
pub fn tradestation_entitled() -> BTreeMap<InstrumentClass, Option<ClassGrant>> {
    use InstrumentClass::{Equity, Future, Index, Option};
    let realtime = ClassGrant {
        access: Some(Access::Realtime),
        ..ClassGrant::default()
    };
    [Equity, Index, Future, Option]
        .into_iter()
        .map(|class| (class, Some(realtime.clone())))
        .collect()
}

/// Alpaca on `atp` and an entitled TradeStation ([`tradestation_entitled`]):
/// a test's linked plans.
#[cfg(test)]
#[must_use]
pub(crate) fn entitled() -> Grants {
    let held = Mutex::new(Grants::tier(taji_alpaca::provider(), "atp"));
    seat(
        &held,
        Path::new(""),
        taji_tradestation::provider(),
        tradestation_entitled(),
    );
    held.into_inner().expect("unpoisoned")
}

/// `p`'s probed grants replaced by `classes` (a `None` class keeps its
/// prior), its learned refusals cleared, written under `state_dir`.
pub(crate) fn seat(
    grants: &Mutex<Grants>,
    state_dir: &Path,
    p: ProviderId,
    classes: BTreeMap<InstrumentClass, Option<ClassGrant>>,
) {
    let mut held = super::lock(grants);
    let probed = held.probed.entry(p).or_default();
    for (class, grant) in classes {
        if let Some(grant) = grant {
            probed.insert(class, grant);
        }
    }
    held.learned.retain(|(lp, _, _), _| *lp != p);
    held.save(state_dir);
}

/// `p`'s plan granting `class` `product` only `access`, remembered until `p`
/// is seated again; an access already refused stays refused.
pub(crate) fn learn(
    grants: &Mutex<Grants>,
    p: ProviderId,
    class: InstrumentClass,
    product: DataProduct,
    access: Access,
) {
    let mut held = super::lock(grants);
    if held.access(p, class, Some(product)) != Some(Access::Refused) {
        held.learned.insert((p, class, product), access);
    }
}

/// `p`'s learned refusals dropped, its probed grants kept.
pub(crate) fn forget_learned(grants: &Mutex<Grants>, p: ProviderId) {
    super::lock(grants).learned.retain(|(lp, _, _), _| *lp != p);
}

/// Everything known of `p`'s plan dropped but the grants of `kept`'s
/// products, written under `state_dir`.
pub(crate) fn forget(
    grants: &Mutex<Grants>,
    state_dir: &Path,
    p: ProviderId,
    kept: &[(InstrumentClass, DataProduct)],
) {
    let mut held = super::lock(grants);
    let probed = held.probed.remove(&p).unwrap_or_default();
    let probed = keeping(probed, kept);
    if !probed.is_empty() {
        held.probed.insert(p, probed);
    }
    held.learned.retain(|(lp, _, _), _| *lp != p);
    held.save(state_dir);
}

/// Every provider's plan dropped from memory but the grants of the products
/// only its options serve ([`super::plugin::options`]), which its source
/// seats, nothing written: what a Forget leaves on disk once
/// `sources/grants.json` went with the markers, so a read sees what a
/// relaunch would.
pub(crate) fn forget_every(grants: &Mutex<Grants>) {
    let mut held = super::lock(grants);
    let probed = std::mem::take(&mut held.probed);
    *held = Grants::default();
    for (p, classes) in probed {
        let classes = keeping(classes, &option_products(p));
        if !classes.is_empty() {
            held.probed.insert(p, classes);
        }
    }
}

/// The products only `p`'s options serve: its source seats their grants as
/// each option fares, so forgetting `p`'s key keeps them.
pub(crate) fn option_products(p: ProviderId) -> Vec<(InstrumentClass, DataProduct)> {
    (super::plugin::options(p).iter())
        .flat_map(|option| option.products.iter().copied())
        .collect()
}

/// `classes` narrowed to `kept`'s product grants.
fn keeping(
    classes: BTreeMap<InstrumentClass, ClassGrant>,
    kept: &[(InstrumentClass, DataProduct)],
) -> BTreeMap<InstrumentClass, ClassGrant> {
    (classes.into_iter())
        .filter_map(|(class, grant)| {
            let products: BTreeMap<DataProduct, Access> = (grant.products.into_iter())
                .filter(|(product, _)| kept.contains(&(class, *product)))
                .collect();
            (!products.is_empty()).then(|| {
                let grant = ClassGrant {
                    products,
                    ..ClassGrant::default()
                };
                (class, grant)
            })
        })
        .collect()
}

/// What a refusal of delayed bars tells the caller to do.
pub(crate) const PASS_LAGGED: &str = "pass lagged";

/// What ends a delayed plan's refusal on a [`Policy::live_only`] stream.
///
/// [`Policy::live_only`]: taji_brokerage::Policy::live_only
pub(crate) const LIVE_ONLY: &str = "live only";

/// `p` as a person names it: its venue's name, else its id.
fn name(p: ProviderId) -> &'static str {
    (taji_types::Venue::from_wire(p.wire()))
        .map(|venue| crate::venues::facts(venue).name)
        .filter(|name| !name.is_empty())
        .unwrap_or(p.wire())
}

/// Why `p`'s plan does not serve `class` `product` at `span`, `None` where
/// it does or may.
pub(crate) fn why_not(
    grants: &Grants,
    p: ProviderId,
    class: InstrumentClass,
    product: DataProduct,
    span: Span,
    lagged: bool,
) -> Option<String> {
    let (c, pr) = (class.wire(), product.wire());
    let access = grants.access(p, class, Some(product));
    if access == Some(Access::Refused) {
        // Only an option off or not ready refuses its products.
        if let Some(option) = (super::plugin::options(p).iter())
            .find(|option| option.products.contains(&(class, product)))
        {
            return Some(format!("{} serves this with {} on", name(p), option.label));
        }
        return Some(format!("your plan refuses {c} {pr}"));
    }
    if span != Span::Live {
        return None;
    }
    match access {
        Some(Access::History) => Some(match grants.access(p, class, None) {
            Some(Access::Delayed { late_s }) => {
                format!(
                    "your plan streams {c} {} min late, and no {pr}",
                    late_s / 60
                )
            }
            _ => format!("your plan does not stream {c} {pr}"),
        }),
        Some(Access::Delayed { late_s }) if product == DataProduct::Bars && !lagged => {
            Some(format!(
                "your plan streams {c} bars {} min late; {PASS_LAGGED}",
                late_s / 60
            ))
        }
        None if !products::unknown_streams(p, product) => Some(format!(
            "your plan for {c} is unknown, so it does not stream"
        )),
        _ => None,
    }
}

/// Why `p` holds no `class` bars at `interval` from `start`, read at `now`:
/// before its first day, or beyond its rolling window, ` on your plan` where
/// the plan narrowed the row's. A span starting before the window is refused
/// whole.
pub(crate) fn depth_why_not(
    grants: &Grants,
    p: ProviderId,
    class: InstrumentClass,
    interval: Interval,
    start: i64,
    now: i64,
) -> Option<String> {
    let depth = grants.depth(p, class, interval, now)?;
    if start >= depth.start(now) {
        return None;
    }
    let bars = match interval {
        Interval::OneSecond => "1-second",
        Interval::OneMinute => "1-minute",
        Interval::FiveMinute => "5-minute",
        Interval::HalfHour => "30-minute",
        Interval::Hour => "1-hour",
        Interval::FourHour => "4-hour",
        Interval::Daily => "daily",
    };
    let said = match depth {
        Depth::Since(first) => {
            let day = chrono::DateTime::from_timestamp(first, 0)
                .map_or_else(String::new, |t| t.format("%Y-%m-%d").to_string());
            format!("{} has no {bars} bars before {day}", p.wire())
        }
        Depth::Rolling(days) => {
            format!("{} serves {bars} bars for the last {days} days", p.wire())
        }
    };
    let narrowed = row_depth(p, class, interval) != Some(depth);
    Some(if narrowed {
        format!("{said} on your plan")
    } else {
        said
    })
}

/// `p`'s place by its plan within `span`: live and now, real-time, then
/// unknown, then delayed; history, a known plan before an unknown one.
pub(crate) fn rank(
    grants: &Grants,
    p: ProviderId,
    class: InstrumentClass,
    product: DataProduct,
    span: Span,
) -> u8 {
    let access = grants.access(p, class, Some(product));
    match (span, access) {
        (Span::Live | Span::Now, Some(Access::Realtime)) => 0,
        (_, None) => 1,
        (Span::Live | Span::Now, _) => 2,
        _ => 0,
    }
}

/// A bars depth as the wire's word: `{"since_utc": n}`, `{"rolling_days": n}`,
/// `null` unmeasured.
#[must_use]
pub fn depth_word(depth: Option<Depth>) -> Value {
    match depth {
        Some(Depth::Since(first)) => json!({"since_utc": first}),
        Some(Depth::Rolling(days)) => json!({"rolling_days": days}),
        None => Value::Null,
    }
}

fn row_depth(p: ProviderId, class: InstrumentClass, interval: Interval) -> Option<Depth> {
    bars_cap(p)?.depth(class, interval)
}

fn file(state_dir: &Path) -> PathBuf {
    state_dir.join("sources").join("grants.json")
}

fn class_word(grant: &ClassGrant) -> Value {
    let late_s = match grant.access {
        Some(Access::Delayed { late_s }) => Some(late_s),
        _ => None,
    };
    json!({
        "access": grant.access.map(Access::wire),
        "late_s": late_s,
        "depth": depth_word(grant.depth),
        "products": grant
            .products
            .iter()
            .map(|(product, access)| (product.wire().to_string(), access_word(*access)))
            .collect::<Map<_, _>>(),
    })
}

/// A product's access as its word, `{"delayed": late_s}` where it is late.
fn access_word(access: Access) -> Value {
    match access {
        Access::Delayed { late_s } => json!({ "delayed": late_s }),
        access => access.wire().into(),
    }
}

fn access_of(word: &Value, late_s: Option<i64>) -> Option<Access> {
    if let Some(late_s) = word["delayed"].as_i64() {
        return Some(Access::Delayed { late_s });
    }
    Some(match word.as_str()? {
        "realtime" => Access::Realtime,
        "delayed" => Access::Delayed { late_s: late_s? },
        "history" => Access::History,
        "refused" => Access::Refused,
        _ => return None,
    })
}

fn grant_of(word: &Value) -> ClassGrant {
    let depth = match (
        word["depth"]["since_utc"].as_i64(),
        word["depth"]["rolling_days"].as_u64(),
    ) {
        (Some(first), _) => Some(Depth::Since(first)),
        (_, Some(days)) => u32::try_from(days).ok().map(Depth::Rolling),
        _ => None,
    };
    ClassGrant {
        access: access_of(&word["access"], word["late_s"].as_i64()),
        depth,
        products: word["products"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(product, access)| {
                Some((DataProduct::of_wire(product)?, access_of(access, None)?))
            })
            .collect(),
    }
}

/// Whether a key's plan decides any class `p` serves bars of.
#[must_use]
pub fn gated(p: ProviderId) -> bool {
    bars_cap(p).is_some_and(|cap| cap.classes.iter().any(|class| products::gated(p, *class)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use DataProduct::{Bars, Fundamentals, Quotes, Trades};
    use InstrumentClass::{Equity, Future, Index};

    const DELAYED: Access = Access::Delayed { late_s: 900 };

    fn massive(classes: &[(InstrumentClass, ClassGrant)]) -> Grants {
        Grants {
            probed: BTreeMap::from([(taji_massive::provider(), classes.iter().cloned().collect())]),
            ..Grants::default()
        }
    }

    fn delayed() -> ClassGrant {
        ClassGrant {
            access: Some(DELAYED),
            products: BTreeMap::from([(Bars, Access::History)]),
            ..ClassGrant::default()
        }
    }

    fn basic() -> ClassGrant {
        ClassGrant {
            access: Some(Access::History),
            depth: Some(Depth::Rolling(730)),
            ..ClassGrant::default()
        }
    }

    #[test]
    fn access_is_learned_then_product_then_class_then_ungated() {
        let mut grants = massive(&[(Equity, delayed())]);
        assert_eq!(
            grants.access(taji_massive::provider(), Equity, Some(Bars)),
            Some(Access::History)
        );
        assert_eq!(
            grants.access(taji_massive::provider(), Equity, Some(Quotes)),
            Some(DELAYED)
        );
        assert_eq!(
            grants.access(taji_massive::provider(), Equity, None),
            Some(DELAYED)
        );
        assert_eq!(grants.access(taji_massive::provider(), Future, None), None);
        assert_eq!(
            grants.access(taji_robinhood::provider(), Equity, Some(Bars)),
            Some(Access::Realtime)
        );
        assert_eq!(
            grants.grant(taji_robinhood::provider(), Equity),
            None,
            "no plan modelled"
        );
        grants.learned.insert(
            (taji_massive::provider(), Equity, Fundamentals),
            Access::Refused,
        );
        assert_eq!(
            grants.access(taji_massive::provider(), Equity, Some(Fundamentals)),
            Some(Access::Refused)
        );
        assert_eq!(
            grants
                .grant(taji_massive::provider(), Equity)
                .unwrap()
                .products[&Fundamentals],
            Access::Refused
        );
    }

    /// Massive's row reaches 2003; Basic's two years start later, so they win.
    #[test]
    fn a_plan_narrows_the_rows_depth_where_it_starts_later() {
        const NOW: i64 = 1_793_000_000;
        let grants = massive(&[(Equity, basic()), (Index, basic())]);
        assert_eq!(
            grants.depth(taji_massive::provider(), Equity, Interval::Daily, NOW),
            Some(Depth::Rolling(730))
        );
        assert_eq!(
            Grants::default().depth(taji_massive::provider(), Equity, Interval::Daily, NOW),
            Some(Depth::Since(1_063_152_000))
        );
        assert_eq!(
            grants.depth(taji_massive::provider(), Index, Interval::Daily, NOW),
            Some(Depth::Rolling(730)),
            "a row measuring none takes the plan's"
        );
        let early = massive(&[(
            Equity,
            ClassGrant {
                depth: Some(Depth::Since(0)),
                ..basic()
            },
        )]);
        assert_eq!(
            early.depth(taji_massive::provider(), Equity, Interval::Daily, NOW),
            Some(Depth::Since(1_063_152_000))
        );
        let why = depth_why_not(
            &grants,
            taji_massive::provider(),
            Equity,
            Interval::Daily,
            NOW - 800 * 86_400,
            NOW,
        );
        assert_eq!(
            why.as_deref(),
            Some("massive serves daily bars for the last 730 days on your plan")
        );
    }

    /// Equity on Schwab at `access`.
    fn schwab(access: Access) -> Grants {
        let equity = ClassGrant {
            access: Some(access),
            ..ClassGrant::default()
        };
        Grants::default().with(taji_schwab::provider(), Equity, equity)
    }

    /// A read refuses only a refused product, and a stream also a history-only
    /// one, delayed bars without `lagged` and an unknown plan but where the
    /// provider streams one, each in the plan's words; a refused product only
    /// an option serves names the option, by the provider's name.
    #[test]
    fn a_read_or_a_stream_is_refused_in_the_plans_words() {
        use InstrumentClass::{Crypto, Option as Options};
        super::super::plugin::seeded();
        let access = |access| ClassGrant {
            access: Some(access),
            ..ClassGrant::default()
        };
        let refused = |product| ClassGrant {
            products: BTreeMap::from([(product, Access::Refused)]),
            ..ClassGrant::default()
        };
        let (m, r, s) = (
            taji_massive::provider(),
            taji_robinhood::provider(),
            taji_schwab::provider(),
        );
        let mixed = massive(&[
            (Equity, delayed()),
            (Future, access(Access::Delayed { late_s: 600 })),
            (Options, access(Access::Refused)),
            (Crypto, basic()),
        ]);
        let mut learned = mixed.clone();
        (learned.learned).insert((m, Equity, Fundamentals), Access::Refused);
        let off =
            Grants::default()
                .with(r, Future, refused(Bars))
                .with(r, Equity, refused(Fundamentals));
        let unprobed = Grants::default();
        for (case, grants, p, asks) in [
            (
                "a plan of each grant",
                &mixed,
                m,
                &[
                    (Equity, Quotes, Span::Live, false, None),
                    (Equity, Trades, Span::Live, false, None),
                    (
                        Equity,
                        Bars,
                        Span::Live,
                        true,
                        Some("your plan streams equity 15 min late, and no bars"),
                    ),
                    (
                        Future,
                        Bars,
                        Span::Live,
                        false,
                        Some("your plan streams future bars 10 min late; pass lagged"),
                    ),
                    (Future, Bars, Span::Live, true, None),
                    (
                        Options,
                        Quotes,
                        Span::Live,
                        true,
                        Some("your plan refuses option quotes"),
                    ),
                    (
                        Crypto,
                        Quotes,
                        Span::Live,
                        true,
                        Some("your plan does not stream crypto quotes"),
                    ),
                    (
                        Index,
                        Quotes,
                        Span::Live,
                        true,
                        Some("your plan for index is unknown, so it does not stream"),
                    ),
                    (Index, Bars, Span::History, false, None),
                    (
                        Options,
                        Bars,
                        Span::History,
                        false,
                        Some("your plan refuses option bars"),
                    ),
                ][..],
            ),
            (
                "a learned refusal",
                &learned,
                m,
                &[(
                    Equity,
                    Fundamentals,
                    Span::Now,
                    false,
                    Some("your plan refuses equity fundamentals"),
                )][..],
            ),
            (
                "Robinhood Legend off",
                &off,
                r,
                &[
                    (
                        Future,
                        Bars,
                        Span::Live,
                        false,
                        Some("Robinhood serves this with Robinhood Legend on"),
                    ),
                    (
                        Equity,
                        Fundamentals,
                        Span::Now,
                        false,
                        Some("your plan refuses equity fundamentals"),
                    ),
                ][..],
            ),
            (
                "Schwab flagged delayed",
                &schwab(DELAYED),
                s,
                &[
                    (
                        Equity,
                        Bars,
                        Span::Live,
                        false,
                        Some("your plan streams equity bars 15 min late; pass lagged"),
                    ),
                    (Equity, Bars, Span::Live, true, None),
                    (Equity, Quotes, Span::Live, false, None),
                ][..],
            ),
            (
                "Schwab flagged real-time",
                &schwab(Access::Realtime),
                s,
                &[(Equity, Bars, Span::Live, false, None)][..],
            ),
            (
                "Schwab unprobed",
                &unprobed,
                s,
                &[
                    (
                        Equity,
                        Bars,
                        Span::Live,
                        true,
                        Some("your plan for equity is unknown, so it does not stream"),
                    ),
                    (Equity, Quotes, Span::Live, false, None),
                    (Equity, DataProduct::Depth, Span::Live, false, None),
                    (Options, Quotes, Span::Live, false, None),
                    (Options, DataProduct::Depth, Span::Live, false, None),
                ][..],
            ),
        ] {
            for &(class, product, span, lagged, want) in asks {
                assert_eq!(
                    why_not(grants, p, class, product, span, lagged).as_deref(),
                    want,
                    "{case}: {class:?} {product:?} {span:?}, lagged {lagged}"
                );
            }
        }
        assert_eq!(
            unprobed.words(s),
            json!({"equity": null, "index": null, "future": null, "option": null})
        );
    }

    #[test]
    fn forgetting_learned_keeps_the_probed_grants_and_other_providers() {
        let held = Mutex::new(massive(&[(Equity, delayed())]));
        learn(
            &held,
            taji_tradestation::provider(),
            Equity,
            DataProduct::Depth,
            Access::Refused,
        );
        learn(
            &held,
            taji_massive::provider(),
            Equity,
            Fundamentals,
            Access::Refused,
        );
        let refused = |p, product| {
            super::super::lock(&held).access(p, Equity, Some(product)) == Some(Access::Refused)
        };
        assert!(refused(taji_tradestation::provider(), DataProduct::Depth));
        forget_learned(&held, taji_tradestation::provider());
        assert!(
            !refused(taji_tradestation::provider(), DataProduct::Depth),
            "the relink forgot it"
        );
        assert!(
            refused(taji_massive::provider(), Fundamentals),
            "another provider's stays"
        );
        assert_eq!(
            super::super::lock(&held).access(taji_massive::provider(), Equity, None),
            Some(Access::Delayed { late_s: 900 }),
            "the probed grants stay"
        );
    }

    /// A refusal learned off a stream refuses only streaming; one off a read
    /// outranks it, whichever came first.
    #[test]
    fn a_stream_refusal_refuses_streaming_only_and_never_loosens_a_reads() {
        let provider = taji_tradestation::provider();
        let after = |refusals: &[Access]| {
            let held = Mutex::new(Grants::default());
            for &access in refusals {
                learn(&held, provider, Equity, Quotes, access);
            }
            super::super::lock(&held).clone()
        };
        for (refusals, want) in [
            (&[Access::History][..], Access::History),
            (&[Access::History, Access::Refused][..], Access::Refused),
            (&[Access::Refused, Access::History][..], Access::Refused),
        ] {
            assert_eq!(
                after(refusals).access(provider, Equity, Some(Quotes)),
                Some(want),
                "{refusals:?}"
            );
        }

        let streamed = after(&[Access::History]);
        let why = |span| why_not(&streamed, provider, Equity, Quotes, span, true);
        assert_eq!(
            why(Span::Live).as_deref(),
            Some("your plan does not stream equity quotes")
        );
        assert_eq!(why(Span::Now), None);
        assert_eq!(why(Span::History), None);
    }

    #[test]
    fn a_known_plan_ranks_first_and_live_ranks_delayed_last() {
        let (m, r, s) = (
            taji_massive::provider(),
            taji_robinhood::provider(),
            taji_schwab::provider(),
        );
        let known = massive(&[(Equity, delayed())]);
        let unprobed = Grants::default();
        let (late, realtime) = (schwab(DELAYED), schwab(Access::Realtime));
        for (case, grants, p, class, product, span, want) in [
            ("known", &known, m, Equity, Bars, Span::History, 0),
            ("unknown", &known, m, Index, Bars, Span::History, 1),
            ("unknown", &known, m, Index, Quotes, Span::Now, 1),
            ("ungated", &known, r, Equity, Quotes, Span::Live, 0),
            ("unknown", &known, m, Index, Quotes, Span::Live, 1),
            ("delayed", &known, m, Equity, Quotes, Span::Live, 2),
            ("delayed", &late, s, Equity, Quotes, Span::Live, 2),
            ("real-time", &realtime, s, Equity, Quotes, Span::Live, 0),
            ("unprobed", &unprobed, s, Equity, Quotes, Span::Live, 1),
            (
                "unprobed",
                &unprobed,
                s,
                InstrumentClass::Option,
                Quotes,
                Span::Live,
                1,
            ),
        ] {
            assert_eq!(
                rank(grants, p, class, product, span),
                want,
                "{case}: {} {class:?} {product:?} {span:?}",
                p.wire()
            );
        }
    }

    #[test]
    fn seated_grants_round_trip_the_file_and_a_none_keeps_the_prior() {
        let dir = tempfile::tempdir().expect("a state dir");
        let held = Mutex::new(Grants::default());
        seat(
            &held,
            dir.path(),
            taji_massive::provider(),
            BTreeMap::from([(Equity, Some(delayed())), (Future, Some(basic()))]),
        );
        super::super::lock(&held).learned.insert(
            (taji_massive::provider(), Equity, Fundamentals),
            Access::Refused,
        );
        seat(
            &held,
            dir.path(),
            taji_massive::provider(),
            BTreeMap::from([(Equity, None), (Index, None)]),
        );
        let seated = super::super::lock(&held).clone();
        assert!(seated.learned.is_empty(), "a seat clears the learned");
        let loaded = Grants::load(dir.path());
        assert_eq!(loaded.probed, seated.probed);
        assert_eq!(
            loaded.class(taji_massive::provider(), Equity),
            Some(&delayed())
        );
        assert_eq!(loaded.class(taji_massive::provider(), Index), None);
        assert_eq!(
            loaded.words(taji_massive::provider()),
            json!({
                "equity": "delayed",
                "option": null,
                "index": null,
                "future": "history",
                "crypto": null,
                "forex": null,
            })
        );
        forget(&held, dir.path(), taji_massive::provider(), &[]);
        assert!(Grants::load(dir.path()).probed.is_empty());
    }

    #[test]
    fn forgetting_every_grant_empties_memory_and_writes_nothing() {
        let dir = tempfile::tempdir().expect("a state dir");
        let held = Mutex::new(Grants::default());
        seat(
            &held,
            dir.path(),
            taji_massive::provider(),
            BTreeMap::from([(Equity, Some(delayed()))]),
        );
        seat(
            &held,
            dir.path(),
            taji_tradestation::provider(),
            BTreeMap::from([(Future, Some(basic()))]),
        );
        learn(
            &held,
            taji_tradestation::provider(),
            Equity,
            Quotes,
            Access::Refused,
        );
        std::fs::remove_file(file(dir.path())).expect("the file a Forget removes");

        forget_every(&held);

        let left = super::super::lock(&held).clone();
        assert!(left.probed.is_empty(), "{:?}", left.probed);
        assert!(left.learned.is_empty(), "{:?}", left.learned);
        assert!(!file(dir.path()).exists(), "a Forget's file stays gone");
    }

    #[test]
    fn grants_file_naming_an_unregistered_word_loads_its_grants() {
        const WORD: &str = "w2-unregistered-grants";
        assert_eq!(ProviderId::from_wire(WORD), None);
        let dir = tempfile::tempdir().expect("a state dir");
        std::fs::create_dir_all(dir.path().join("sources")).unwrap();
        std::fs::write(
            file(dir.path()),
            json!({ WORD: { "equity": class_word(&delayed()) } }).to_string(),
        )
        .unwrap();

        let loaded = Grants::load(dir.path());
        let provider = ProviderId::from_wire(WORD).expect("registered on load");
        assert_eq!(loaded.class(provider, Equity), Some(&delayed()));
    }

    #[test]
    fn a_failed_grants_write_leaves_the_file_as_it_was() {
        let dir = tempfile::tempdir().expect("a state dir");
        std::fs::create_dir_all(dir.path().join("sources")).unwrap();
        std::fs::write(file(dir.path()), "{}").unwrap();
        let mut tmp = file(dir.path()).into_os_string();
        tmp.push(".tmp");
        std::fs::create_dir(tmp).unwrap();

        Grants::default()
            .with(taji_tradestation::provider(), Equity, delayed())
            .save(dir.path());

        assert_eq!(std::fs::read_to_string(file(dir.path())).unwrap(), "{}");
    }
}
