//! The one order every read asks its providers in (`docs/architecture/data.md` § Which
//! provider answers?): the linked providers that serve the ask, best first. The
//! read walks it, passing over one that answers `NoSource`. Nothing here does
//! I/O: the probes read what the hub already holds.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::NaiveDate;
use taji_brokerage::data_request::{self, Access, DataRequest, ProviderCap, RankKey, Ties};
use taji_brokerage::reference::Caev;
use taji_brokerage::{
    DataProduct, EquitySession, Get, InstrumentClass, Interval, Policy, ProviderId, ReadError,
    Skipped, Subject, Tried, adjustment_word,
};
use taji_types::Adjustment;

use super::Hub;
use super::grants::{self, Grants};
use super::plugin::{OptionState, SourceOption};
use super::plugin::{bars_cap, capped};
use super::products::{self, Span};

/// The providers to walk, and those passed over with why.
pub(crate) type Judged = (Vec<ProviderId>, Vec<(ProviderId, String)>);

/// What the rule reads off the hub for one class.
#[derive(Debug, Clone, Default)]
pub struct Held {
    /// `Hub::linked`, its order the tiebreak.
    pub linked: Vec<ProviderId>,
    /// [`super::preferred`] of the asked product and class, the user's order.
    pub preferred: Vec<ProviderId>,
    /// `Hub::grants`.
    pub grants: Grants,
    pub now: i64,
    /// The symbols of the class each provider streams the asked product of,
    /// off the hub's open upstreams; empty off a live read.
    pub streaming: HashMap<ProviderId, BTreeSet<String>>,
    /// `Hub::locked`: a credential sealed in a vault this session has not
    /// opened.
    pub locked: Vec<ProviderId>,
    /// `Hub::unseated`: on, unseated, with what a read of it is refused.
    pub unseated: Vec<(ProviderId, String)>,
    /// `Hub::off`: linked, its data switched off.
    pub off: Vec<ProviderId>,
    /// `Source::down` of each linked provider.
    pub down: Vec<(ProviderId, String)>,
    /// [`Hub::downs`] of an option that is on.
    pub option_down: Vec<Down>,
    /// The hub's [`Ties`].
    pub ties: &'static Ties,
    /// Each provider judged by what it declares alone, as a coverage page judges it: no `Facts::refuses`, which may
    /// read what a provider holds now.
    pub declared: bool,
}

impl Held {
    /// `linked` and nothing else known: what a plane that is not a hub holds.
    #[must_use]
    pub fn linked(linked: Vec<ProviderId>) -> Self {
        Self {
            linked,
            now: taji_types::clock::now().as_second(),
            ..Self::default()
        }
    }

    /// Why `p` answers no `product` of `class` here: [`not_running`] where it
    /// is [`Held::unseated`], else [`not_linked`].
    fn unread(&self, product: DataProduct, class: InstrumentClass, p: ProviderId) -> ReadError {
        match self.unseated.iter().find(|(q, _)| *q == p) {
            Some((_, why)) => not_running(product, Some(class), p, why),
            None => not_linked(p, &self.locked),
        }
    }
}

impl Hub {
    /// The providers that may answer `g` read at `span` for `class`, best
    /// first.
    ///
    /// # Errors
    /// [`ReadError::NotLinked`] for a pin not linked here, else
    /// [`ReadError::NotServed`] naming each linked provider passed over.
    pub fn source(
        &self,
        g: &Get,
        span: Span,
        class: InstrumentClass,
        policy: &Policy,
    ) -> Result<Vec<ProviderId>, ReadError> {
        self.sim(g, class)?;
        order(g, span, class, policy, &self.held(g, span, class))
    }

    /// [`Hub::source`] and every linked provider it passed over, with why.
    pub(crate) fn judged(
        &self,
        g: &Get,
        span: Span,
        class: InstrumentClass,
        policy: &Policy,
    ) -> Result<Judged, ReadError> {
        self.sim(g, class)?;
        judge(g, span, class, policy, &self.held(g, span, class))
    }

    /// Each linked provider whose source is down, whatever it reads; else whose first option is
    /// down, scoped to that option's products.
    #[must_use]
    pub fn downs(&self) -> Vec<Down> {
        let sources = self.sources();
        self.linked()
            .into_iter()
            .filter_map(|provider| {
                let source = sources.iter().find(|s| s.facts().id == provider.wire())?;
                let (downed, products) = match source.down() {
                    Some(downed) => (downed, None),
                    None => source.facts().options.iter().find_map(|option| {
                        match source.option_state(option.key)? {
                            OptionState::Down(downed) => Some((downed, Some(option.products))),
                            OptionState::Note(_) => None,
                        }
                    })?,
                };
                Some(Down {
                    provider,
                    state: downed.state,
                    reason: downed.reason,
                    reopen: source.reopens(),
                    products,
                })
            })
            .collect()
    }

    /// How `p`'s `option` fares, its down as [`Hub::downs`] names one; `None` where `p` is not read
    /// or its source says nothing.
    #[must_use]
    pub fn option_fares(&self, p: ProviderId, option: &'static SourceOption) -> Option<Fares> {
        if !self.linked().contains(&p) {
            return None;
        }
        let source = self.plugin(p).ok()?;
        Some(match source.option_state(option.key)? {
            OptionState::Down(downed) => Fares::Down(Down {
                provider: p,
                state: downed.state,
                reason: downed.reason,
                reopen: source.reopens(),
                products: Some(option.products),
            }),
            OptionState::Note(note) => Fares::Note(note),
        })
    }

    /// [`Hub::downs`] that read `class` bars, live or history.
    #[must_use]
    pub fn down(&self, class: InstrumentClass) -> Vec<Down> {
        let reads = |p: ProviderId| {
            self.plugin(p).is_ok_and(|source| {
                let reads = source.facts().reads;
                reads.contains(&(class, DataProduct::Bars, Span::Live))
                    || reads.contains(&(class, DataProduct::Bars, Span::History))
            })
        };
        self.downs()
            .into_iter()
            .filter(|down| down.reaches(class, DataProduct::Bars) && reads(down.provider))
            .collect()
    }

    /// [`Hub::downs`] that would stream `class`'s `product`.
    #[must_use]
    pub fn down_streaming(&self, class: InstrumentClass, product: DataProduct) -> Vec<Down> {
        let reads = |p: ProviderId| {
            self.plugin(p)
                .is_ok_and(|source| (source.facts().reads).contains(&(class, product, Span::Live)))
        };
        self.downs()
            .into_iter()
            .filter(|down| match down.products {
                None => reads(down.provider),
                Some(products) => products.contains(&(class, product)),
            })
            .collect()
    }

    /// [`Hub::down`] narrowed to the providers that would serve bars ask `g`, live or from
    /// history, were they up.
    #[must_use]
    pub fn down_serving(&self, g: &Get, class: InstrumentClass) -> Vec<Down> {
        let (interval, session) = bars_shape(g, class);
        let serves = |p| {
            [Span::Live, Span::History].into_iter().any(|span| {
                products::why_not(p, class, DataProduct::Bars, interval, session, span, &[])
                    .is_none()
            })
        };
        self.downs()
            .into_iter()
            .filter(|down| match down.products {
                None => serves(down.provider),
                Some(products) => products.contains(&(class, DataProduct::Bars)),
            })
            .collect()
    }

    /// `p`'s source started again where it [`super::plugin::Source::reopens`]; false where it does
    /// not, where this hub does not read `p` (unseated or its data off), or no source is `p`'s.
    pub fn reopen(&self, p: ProviderId) -> bool {
        if !self.linked().contains(&p) {
            return false;
        }
        let Ok(source) = self.plugin(p) else {
            return false;
        };
        if source.reopens() {
            source.reopen();
        }
        source.reopens()
    }

    /// Whether `p`'s source keeps a sign-in for its option `key`, read or not.
    #[must_use]
    pub fn option_signed_in(&self, p: ProviderId, key: &str) -> bool {
        self.plugin(p)
            .is_ok_and(|source| source.option_signed_in(key))
    }

    /// `p`'s source forgets the sign-in its option `key` keeps.
    ///
    /// # Errors
    /// The source's own refusal, or `NoSource` where no source is `p`'s.
    pub async fn option_sign_out(
        &self,
        p: ProviderId,
        key: &str,
    ) -> Result<(), taji_plugin::vendor::VendorError> {
        let source = (self.plugin(p))
            .map_err(|e| taji_plugin::vendor::VendorError::NoSource(e.to_string()))?;
        source.option_sign_out(key).await
    }

    /// A sim symbol is never asked of a vendor: the store alone answers it.
    fn sim(&self, g: &Get, class: InstrumentClass) -> Result<(), ReadError> {
        if g.symbols.is_empty() || !g.symbols.iter().all(|s| self.store.synthetic(&s.key())) {
            return Ok(());
        }
        let why = "a sim symbol is never asked of a vendor".to_string();
        Err(not_served(
            g.product,
            Some(class),
            vec![(ProviderId::SYNTHETIC, why)],
        ))
    }

    fn held(&self, g: &Get, span: Span, class: InstrumentClass) -> Held {
        let linked = self.linked();
        let sources = self.sources();
        let down = linked
            .iter()
            .filter_map(|&p| {
                let source = sources.iter().find(|s| s.facts().id == p.wire())?;
                Some((p, source.down()?.reason))
            })
            .collect();
        Held {
            linked,
            preferred: super::preferred(&self.state_dir, g.product, class),
            grants: self.grants(),
            now: self.wall(),
            streaming: if span == Span::Live {
                self.streaming(class, g.product)
            } else {
                HashMap::new()
            },
            locked: self.locked(),
            unseated: self.unseated(),
            off: self.off(),
            down,
            option_down: (self.downs().into_iter())
                .filter(|down| down.products.is_some())
                .collect(),
            ties: self.ties,
            declared: false,
        }
    }

    /// The symbols of `class` each provider streams `product` of: its live,
    /// unlapsed upstreams. A daily bar wire is its closer's, no vendor
    /// subscription.
    fn streaming(
        &self,
        class: InstrumentClass,
        product: DataProduct,
    ) -> HashMap<ProviderId, BTreeSet<String>> {
        let held: Vec<(ProviderId, String)> = if product == DataProduct::Bars {
            super::lock(&self.open)
                .iter()
                .filter(|(wire, open)| {
                    wire.timeframe != taji_types::Timeframe::Daily
                        && !open.lapsed.load(std::sync::atomic::Ordering::Relaxed)
                        && wire.item.class() == Some(class)
                })
                .map(|(wire, _)| (wire.provider, wire.item.key()))
                .collect()
        } else {
            self.ticks.streaming(class, product)
        };
        let mut streaming: HashMap<ProviderId, BTreeSet<String>> = HashMap::new();
        for (provider, symbol) in held {
            streaming.entry(provider).or_default().insert(symbol);
        }
        streaming
    }
}

/// A linked provider serving nothing until started again ([`Hub::down`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Down {
    pub provider: ProviderId,
    /// Who acts: its `Source::down`'s state.
    pub state: super::plugin::DownState,
    /// Its `Source::down`'s words.
    pub reason: String,
    /// Its `Source::reopens`: `POST /verb/link/data/reopen` starts it again.
    pub reopen: bool,
    /// An option's down: the products only that option serves; `None` where the source is down.
    pub products: Option<&'static [(InstrumentClass, DataProduct)]>,
}

/// How an option that is on fares ([`Hub::option_fares`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fares {
    Down(Down),
    /// Its health sentence.
    Note(String),
}

impl Down {
    /// Whether it reaches an ask of `class`'s `product`: a source's always, an option's on its products.
    #[must_use]
    pub fn reaches(&self, class: InstrumentClass, product: DataProduct) -> bool {
        self.products
            .is_none_or(|products| products.contains(&(class, product)))
    }
}

/// One provider a series may be pinned to ([`Hub::candidates`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub provider: ProviderId,
    pub serves: bool,
    /// Its plan's access to the class's bars, `None` unknown.
    pub tier: Option<Access>,
    /// The basis it answers the ask on.
    pub basis: Adjustment,
    /// Where it does not serve: the refusal's code (`not_linked`,
    /// `vault_locked`), the basis it lacks, `delayed`, else `not_served`.
    pub reason: Option<&'static str>,
}

impl Hub {
    /// Every provider that reads `class` bars, for history ask `g`: those
    /// serving it in the walk's order, then the rest. Empty for a sim symbol.
    #[must_use]
    pub fn candidates(&self, g: &Get, class: InstrumentClass) -> Vec<Candidate> {
        if self.sim(g, class).is_err() {
            return Vec::new();
        }
        candidates(g, class, &self.held(g, Span::History, class))
    }

    /// Each product `provider` streams under a symbol cap, with the most
    /// symbols of one class it holds open and the cap: a product's row over the
    /// classes without a cap of their own (`None`), then one per class with one.
    pub(crate) fn slots(
        &self,
        provider: ProviderId,
    ) -> Vec<(DataProduct, Option<InstrumentClass>, usize, usize)> {
        let Some(facts) = super::plugin::facts(provider) else {
            return Vec::new();
        };
        let used = |class: InstrumentClass, product| {
            (self.streaming(class, product).get(&provider)).map_or(0, BTreeSet::len)
        };
        let mut slots = Vec::new();
        for product in [
            DataProduct::Bars,
            DataProduct::Quotes,
            DataProduct::Trades,
            DataProduct::Depth,
        ] {
            let classed = (facts.class_capacity.iter()).filter(|(_, q, _)| *q == product);
            if let Some(&(_, cap)) = facts.capacity.iter().find(|(q, _)| *q == product) {
                let most = (InstrumentClass::ALL.iter())
                    .filter(|class| !classed.clone().any(|(c, _, _)| c == *class))
                    .map(|class| used(*class, product))
                    .max()
                    .unwrap_or(0);
                slots.push((product, None, most, cap));
            }
            slots.extend(
                classed.map(|&(class, _, cap)| (product, Some(class), used(class, product), cap)),
            );
        }
        slots
    }
}

/// [`Hub::source`] over what `held` says.
///
/// # Errors
/// As [`Hub::source`].
pub fn order(
    g: &Get,
    span: Span,
    class: InstrumentClass,
    policy: &Policy,
    held: &Held,
) -> Result<Vec<ProviderId>, ReadError> {
    judge(g, span, class, policy, held).map(|(order, _)| order)
}

fn judge(
    g: &Get,
    span: Span,
    class: InstrumentClass,
    policy: &Policy,
    held: &Held,
) -> Result<Judged, ReadError> {
    let down_why = |p| {
        held.down
            .iter()
            .find(|(q, _)| *q == p)
            .map(|(_, why)| why.clone())
    };
    let why = |p| why_not(g, span, class, policy, held, p);
    let mut served = Vec::new();
    let mut skipped = Vec::new();
    for &p in &held.linked {
        if policy.provider != Some(p)
            && let Some(why) = down_why(p)
        {
            skipped.push((p, why));
            continue;
        }
        match why(p) {
            None => served.push(p),
            Some(why) => skipped.push((p, why)),
        }
    }
    // A pin that is switched off says so rather than answer from another; a
    // listed one is passed over.
    if let Some(p) = policy.provider.filter(|p| held.off.contains(p)) {
        return Err(off(p));
    }
    if let Some(pin) = policy.provider {
        if !held.linked.contains(&pin) || held.locked.contains(&pin) {
            return Err(held.unread(g.product, class, pin));
        }
        return match why(pin) {
            None => Ok((vec![pin], skipped)),
            Some(why) => Err(not_served(g.product, Some(class), vec![(pin, why)])),
        };
    }
    let reads = |p: ProviderId| {
        products::reads(p).contains(&(class, g.product, span))
            || products::unclassed(p).contains(&(g.product, span))
    };
    skipped.extend((held.off.iter().filter(|p| reads(**p))).map(|&p| (p, off_words(p))));
    // A pick that cannot answer is said, never passed over in silence.
    skipped.extend(
        (held.preferred.iter())
            .filter(|p| !held.linked.contains(p) && !held.off.contains(p) && reads(**p))
            .map(|&p| {
                let unread = held.unread(g.product, class, p);
                (p, super::reason(&unread).to_string())
            }),
    );
    if served.is_empty() {
        // A provider the vault holds back would serve this: say so, never
        // `not_served`.
        if let Some(&p) = held
            .locked
            .iter()
            .find(|&&p| products::reads(p).contains(&(class, g.product, span)))
        {
            return Err(not_linked(p, &held.locked));
        }
        if let Some((p, _)) = held.unseated.iter().find(|(p, _)| reads(*p)) {
            return Err(held.unread(g.product, class, *p));
        }
        return Err(not_served(g.product, Some(class), skipped));
    }
    let live = span == Span::Live;
    let place = |p: ProviderId| {
        (held.preferred.iter().position(|&q| q == p)).unwrap_or(held.preferred.len())
    };
    // Stable: ties keep the linked order. The user's list leads the build's
    // whole order, `live_first` too; a provider the build does not name is after
    // every one it names, whatever its plan, unless the list places it.
    served.sort_by_key(|&p| {
        (
            h24_tier(g, span, class, held, p),
            products::hotlist_rank(p, g.product, &g.words),
            Some(p) != policy.prefer,
            place(p),
            live && !held.ties.live_first(p.wire()),
            !held.ties.names(p.wire()),
            rank(g, span, class, held, p),
        )
    });
    // Each crypto venue is its own tape; an equity print is the one
    // consolidated tape whichever provider serves it.
    if span == Span::History && g.product == DataProduct::Trades && class == InstrumentClass::Crypto
    {
        let live = live_order(g, class, policy, held);
        served.sort_by_key(|&p| {
            (
                Some(p) != policy.prefer,
                place(p),
                live.iter().position(|&q| q == p).unwrap_or(live.len()),
            )
        });
    }
    Ok((served, skipped))
}

/// The order `g`'s pair streams its trades in: an unpinned crypto trades
/// history read follows it, so history and live name one venue while the same
/// providers are up. Empty where nothing streams them.
fn live_order(g: &Get, class: InstrumentClass, policy: &Policy, held: &Held) -> Vec<ProviderId> {
    let live = Get {
        words: BTreeMap::new(),
        limit: None,
        from: None,
        at: None,
        ..g.clone()
    };
    order(&live, Span::Live, class, policy, held).unwrap_or_default()
}

/// What `p` gives a `24h` equity's live minutes at `held.now`: 0 live, 1
/// delayed, 2 nothing (overnight without [`products::overnight_live`]); 0 for
/// every other ask. The live ranks first at every hour.
fn h24_tier(g: &Get, span: Span, class: InstrumentClass, held: &Held, p: ProviderId) -> u8 {
    let h24 = span == Span::Live
        && g.product == DataProduct::Bars
        && class == InstrumentClass::Equity
        && g.session_for(class) == EquitySession::H24;
    if !h24 {
        0
    } else if super::overnight(held.now) && !products::overnight_live(p) {
        2
    } else {
        let access = held.grants.access(p, class, Some(g.product));
        u8::from(matches!(access, Some(Access::Delayed { .. })))
    }
}

/// [`Hub::candidates`] over what `held` says.
fn candidates(g: &Get, class: InstrumentClass, held: &Held) -> Vec<Candidate> {
    let ranked = order(g, Span::History, class, &Policy::default(), held).unwrap_or_default();
    let others = (capped().into_iter().map(|(p, _)| p))
        .filter(|p| !ranked.contains(p))
        .filter(|p| products::reads(*p).contains(&(class, DataProduct::Bars, Span::History)));
    let basis = |p| bars_basis(g.adjustment, Some(class), Some(p));
    let tier = |p| held.grants.access(p, class, Some(DataProduct::Bars));
    let reason = |p| {
        if !held.linked.contains(&p) || held.locked.contains(&p) {
            held.unread(DataProduct::Bars, class, p).code()
        } else if basis_why_not(g, class, p).is_some() {
            adjustment_word(basis(p))
        } else if matches!(tier(p), Some(Access::Delayed { .. })) {
            "delayed"
        } else {
            "not_served"
        }
    };
    (ranked.iter().map(|&p| (p, None)))
        .chain(others.map(|p| (p, Some(reason(p)))))
        .map(|(provider, reason)| Candidate {
            provider,
            serves: reason.is_none(),
            tier: tier(provider),
            basis: basis(provider),
            reason,
        })
        .collect()
}

/// `provider`'s credential did not read: `VaultLocked` where `locked` holds it,
/// else `NotLinked`.
#[must_use]
pub fn not_linked(provider: ProviderId, locked: &[ProviderId]) -> ReadError {
    if locked.contains(&provider) {
        return ReadError::VaultLocked {
            provider,
            reason: format!("{}: {}", provider.wire(), taji_brokerage::VAULT_LOCKED),
        };
    }
    ReadError::NotLinked {
        provider,
        reason: format!("{} is not linked; run taji-link", provider.wire()),
    }
}

/// 501 for `p`, on but unseated, in the words its seat failed on
/// ([`Hub::unseated`]): never `not_linked`, which a keyless source cannot be.
#[must_use]
pub fn not_running(
    product: DataProduct,
    class: Option<InstrumentClass>,
    p: ProviderId,
    why: &str,
) -> ReadError {
    ReadError::NotServed {
        tried: Vec::new(),
        product,
        class,
        skipped: vec![Skipped {
            provider: p,
            reason: why.to_string(),
            continuous: false,
        }],
        reason: why.to_string(),
    }
}

/// `provider`'s data is switched off (`data.<provider>` false).
#[must_use]
pub fn off(provider: ProviderId) -> ReadError {
    ReadError::NotLinked {
        provider,
        reason: off_words(provider),
    }
}

/// What a read refused or a stream lapsed for an off provider says.
#[must_use]
pub fn off_words(provider: ProviderId) -> String {
    format!("{} data is off: turn it on in Connections", provider.wire())
}

/// What a stream lapsed for an option switched off says.
#[must_use]
pub fn option_off_words(provider: ProviderId, key: &str) -> String {
    format!(
        "{} {key} is switched off: turn it on in Connections",
        provider.wire()
    )
}

/// `NotServed` for `class`, its `reason` `"<p>: <why>; …"`, or that no linked
/// provider serves it where none was skipped; a blank `why` reads as what
/// the provider does not serve.
#[must_use]
pub fn not_served(
    product: DataProduct,
    class: Option<InstrumentClass>,
    skipped: Vec<(ProviderId, String)>,
) -> ReadError {
    let what = class.map_or(product.wire(), InstrumentClass::wire);
    let skipped: Vec<(ProviderId, String)> = skipped
        .into_iter()
        .map(|(p, why)| match why.trim() {
            "" => (p, format!("serves no {what} {}", product.wire())),
            _ => (p, why),
        })
        .collect();
    let reason = if skipped.is_empty() {
        format!("no linked provider serves {what}")
    } else {
        skipped
            .iter()
            .map(|(p, why)| said(*p, why))
            .collect::<Vec<_>>()
            .join("; ")
    };
    ReadError::NotServed {
        product,
        class,
        tried: (skipped.iter())
            .map(|(provider, why)| Tried {
                provider: *provider,
                why: why.clone(),
            })
            .collect(),
        skipped: skipped
            .into_iter()
            .map(|(provider, reason)| Skipped {
                provider,
                reason,
                continuous: false,
            })
            .collect(),
        reason,
    }
}

/// `e` with each of `continuous` it skipped marked as serving no continuous
/// future ([`Skipped::continuous`]).
#[must_use]
pub fn no_continuous(mut e: ReadError, continuous: &[ProviderId]) -> ReadError {
    if let ReadError::NotServed { skipped, .. } = &mut e {
        for skip in skipped.iter_mut() {
            skip.continuous |= continuous.contains(&skip.provider);
        }
    }
    e
}

/// `why` as a reason's `"<p>: <why>"`, a why opening on `p`'s own name (as
/// `"<p> serves …"`) naming it once.
#[must_use]
pub(crate) fn said(p: ProviderId, why: &str) -> String {
    let name = p.wire();
    let why = why
        .strip_prefix(name)
        .and_then(|rest| rest.strip_prefix(' '))
        .unwrap_or(why);
    format!("{name}: {why}")
}

/// The span `g` is read at, never `Live` (a stream's caller names it): a
/// span, a bars tail or a quote tail ([`products::quote_tail`]) is history; a now read of a product no source serves
/// as one (`search`, `calendar`, a chain) is asked on request, which `READS`
/// lists as history.
#[must_use]
pub fn span(g: &Get) -> Span {
    if g.from.is_some() || g.product == DataProduct::Bars || products::quote_tail(g) {
        return Span::History;
    }
    let now = capped().into_iter().any(|(p, _)| {
        products::reads(p)
            .iter()
            .any(|&(_, product, span)| product == g.product && span == Span::Now)
    });
    if now { Span::Now } else { Span::History }
}

/// The basis `class` bars off `provider` are on: an equity's `asked`, else
/// `provider`'s own. No other class has a corporate-action basis, so what it
/// asks is ignored.
#[must_use]
pub(super) fn bars_basis(
    asked: Option<Adjustment>,
    class: Option<InstrumentClass>,
    provider: Option<ProviderId>,
) -> Adjustment {
    asked
        .filter(|_| class == Some(InstrumentClass::Equity))
        .unwrap_or_else(|| products::basis(provider))
}

/// The one basis an equity bars read asking none and pinning no provider is
/// on (`docs/architecture/data.md` § Why does one answer carry one basis?), off `ranked`, the walk's order:
/// split-spinoff where any of them states it, else the first's own.
#[must_use]
pub fn unasked_basis(ranked: &[ProviderId]) -> Adjustment {
    let states = |p: ProviderId| {
        bars_cap(p).is_some_and(|cap| cap.adjustments.contains(&Adjustment::SplitSpinoff))
    };
    if ranked.iter().any(|&p| states(p)) {
        return Adjustment::SplitSpinoff;
    }
    products::basis(ranked.first().copied())
}

/// Why `p` does not serve the basis `class` bars `g` is on, `None` where it
/// does: a provider answers an equity only on the bases its row states, a
/// span's or a tail's. Another class ignores the basis asked ([`bars_basis`]).
pub(super) fn basis_why_not(g: &Get, class: InstrumentClass, p: ProviderId) -> Option<String> {
    if class != InstrumentClass::Equity {
        return None;
    }
    equity_basis_why_not(p, bars_basis(g.adjustment, Some(class), Some(p)))
}

/// Why `p` does not serve an equity's bars on `adjustment`, `None` where it
/// does or its row states no basis (or it has no row).
#[must_use]
pub fn equity_basis_why_not(p: ProviderId, adjustment: Adjustment) -> Option<String> {
    bases_why_not(p, bars_cap(p)?, adjustment)
}

/// One held corporate action as a basis tells it: its event type and its
/// ex-date, either unstated.
pub type Action = (Option<Caev>, Option<NaiveDate>);

/// The basis `p` answers an equity's bars read on `asked` over `(from, now)`
/// on: `asked` where its row states it or none, else its nearest stated basis
/// (ties in its row's order) that no action in `actions`, the symbol's held
/// corporate actions, tells from `asked` (`docs/architecture/data.md` § How do several providers make one series?).
/// `None` held tells none apart.
///
/// # Errors
/// [`equity_basis_why_not`]'s words.
pub fn equity_basis(
    p: ProviderId,
    asked: Adjustment,
    (from, now): (i64, i64),
    actions: Option<&[Action]>,
) -> Result<Adjustment, String> {
    let Some(why) = equity_basis_why_not(p, asked) else {
        return Ok(asked);
    };
    let (Some(cap), Some(actions)) = (bars_cap(p), actions) else {
        return Err(why);
    };
    let window = (ny_date(from), ny_date(now));
    cap.adjustments
        .iter()
        .copied()
        .filter(|&a| !told_apart(a, asked, window, actions))
        .min_by_key(|&a| rung(a).abs_diff(rung(asked)))
        .ok_or(why)
}

/// Where `a` stands on the ladder Raw < Split < SplitSpinoff <
/// SplitDividendSpinoff: each rung adjusts one more kind of action.
fn rung(a: Adjustment) -> u8 {
    match a {
        Adjustment::Raw => 0,
        Adjustment::Split => 1,
        Adjustment::SplitSpinoff => 2,
        Adjustment::SplitDividendSpinoff => 3,
    }
}

/// The rung whose step up adjusts `caev`; `None` for an event no basis
/// adjusts (a merger, a name change).
fn step(caev: Caev) -> Option<u8> {
    match caev {
        Caev::Splf | Caev::Splr | Caev::Dvse => Some(1),
        Caev::Soff => Some(2),
        Caev::Dvca | Caev::Capg => Some(3),
        _ => None,
    }
}

/// Whether an action in `actions` with an ex-date after `from` through `now`
/// (New York dates) steps between `a` and `b`. Back-adjustment restates every
/// bar before an ex-date, so one past the read's end still tells them apart;
/// a row stating no type or no ex-date tells every pair.
fn told_apart(
    a: Adjustment,
    b: Adjustment,
    (from, now): (NaiveDate, NaiveDate),
    actions: &[Action],
) -> bool {
    let (lo, hi) = (rung(a).min(rung(b)), rung(a).max(rung(b)));
    actions.iter().any(|&(caev, ex)| {
        ex.is_none_or(|ex| from < ex && ex <= now)
            && caev.is_none_or(|caev| step(caev).is_some_and(|s| lo < s && s <= hi))
    })
}

/// `secs`' New York date.
fn ny_date(secs: i64) -> NaiveDate {
    jiff::Timestamp::from_second(secs)
        .ok()
        .and_then(|ts| ts.in_tz("America/New_York").ok())
        .and_then(|z| {
            let d = z.date();
            NaiveDate::from_ymd_opt(
                i32::from(d.year()),
                u32::from(d.month().unsigned_abs()),
                u32::from(d.day().unsigned_abs()),
            )
        })
        .unwrap_or_default()
}

/// `p`'s bases, its row `cap`'s, in words where `adjustment` is not one,
/// `None` where it is or the row states none.
fn bases_why_not(p: ProviderId, cap: &ProviderCap, adjustment: Adjustment) -> Option<String> {
    if cap.adjustments.is_empty() || cap.adjustments.contains(&adjustment) {
        return None;
    }
    let words: Vec<&str> = cap
        .adjustments
        .iter()
        .map(|a| adjustment_word(*a))
        .collect();
    let name = p.wire();
    Some(match words.as_slice() {
        [only] => format!(r#"{name} serves adjustment {only} only; pass "adjustment": "{only}""#),
        _ => format!(
            r#"{name} serves adjustment {}; pass one as "adjustment""#,
            words.join(", ")
        ),
    })
}

/// A bars span's request as `provider` would serve it, on [`bars_basis`]: a
/// class with no corporate-action basis on the provider's own, judged by its
/// vendor client as a pin's is ([`basis_why_not`]).
fn request(g: &Get, class: InstrumentClass, provider: ProviderId) -> Option<DataRequest> {
    let from = g.from?;
    if g.product != DataProduct::Bars {
        return None;
    }
    let adjustment = bars_basis(g.adjustment, Some(class), Some(provider));
    Some(DataRequest {
        item: g.symbols.first()?.clone(),
        interval: Interval::of_item(g.timeframe?, g.symbols.first()?),
        start: from,
        end: g.to,
        adjustment,
        session: g.session_for(class),
    })
}

/// The interval and session `g` asks of `class`'s bars.
fn bars_shape(g: &Get, class: InstrumentClass) -> (Option<Interval>, EquitySession) {
    let calendar = (g.symbols.first()).and_then(taji_brokerage::calendar::SessionCalendar::of_item);
    (
        g.timeframe.map(|tf| Interval::of(tf, calendar)),
        g.session_for(class),
    )
}

/// Why `p` does not answer `g`, `None` where it does.
fn why_not(
    g: &Get,
    span: Span,
    class: InstrumentClass,
    policy: &Policy,
    held: &Held,
    p: ProviderId,
) -> Option<String> {
    if span == Span::Live {
        return why_not_live(g, class, policy, held, p);
    }
    // The plan gates serve applies (`products` `entitled`), judged here so no
    // refusal names a provider whose fetch would refuse.
    if let Some(why) = plan_why_not(held, p, class, g.product, span, policy.lagged) {
        return Some(why);
    }
    // Every other product's past is the store's to answer or refuse
    // (`products::serve_now`); a read-through product stores none.
    if let Some(at) = products::past_at(g, held.now)
        && products::through(g.product)
        && products::now_only(p, g.class, g.product)
    {
        return Some(products::now_only_why(g.product, p, at));
    }
    if products::any_market_wide(g.product)
        && g.symbols.is_empty()
        && !products::market_wide(p).contains(&g.product)
    {
        return Some(format!("reads no market-wide {}", g.product.wire()));
    }
    let (interval, session) = bars_shape(g, class);
    if let Some(req) = &request(g, class, p) {
        // A future's default view is its whole tape, which every provider of
        // its bars serves: a provider of none is refused for its class below.
        if session != EquitySession::Regular
            && session != EquitySession::default_for(class, req.interval.timeframe())
            && !products::serves(p, class, DataProduct::Bars, interval, session)
        {
            return Some(format!(
                "{} does not serve {} session bars",
                p.wire(),
                session.wire()
            ));
        }
        if bars_key(req, class, p, held.ties).is_none() {
            return Some(bars_why_not(req, class, p));
        }
        if let Some(why) =
            grants::depth_why_not(&held.grants, p, class, req.interval, req.start, held.now)
        {
            return Some(why);
        }
    }
    // A now read's `to` word is its end ([`products::past_at`]), no word a
    // provider declares.
    let [from, to, symbology_word] = products::KERNEL_WORDS;
    let mut words: Vec<(&str, &str)> = g
        .words
        .iter()
        .filter(|(word, _)| *word != to)
        .map(|(word, value)| (word.as_str(), value.as_str()))
        .collect();
    if g.from.is_some() {
        words.extend([(from, ""), (to, "")]);
    }
    // A word off the item's kind, which only a provider declaring it takes.
    if let Some(symbology) = g
        .symbols
        .first()
        .and_then(taji_plugin::vendor::read::symbology)
    {
        words.push((symbology_word, symbology));
    }
    if let Some(why) = products::why_not(p, class, g.product, interval, session, span, &words) {
        return Some(why);
    }
    // The basis only once the class and the read are served (a span's in
    // `bars_why_not`), so a provider reading none of the class says so.
    if g.product == DataProduct::Bars {
        return basis_why_not(g, class, p);
    }
    None
}

/// [`grants::why_not`], but a product of an option that is on and down passed over with its down reason.
fn plan_why_not(
    held: &Held,
    p: ProviderId,
    class: InstrumentClass,
    product: DataProduct,
    span: Span,
    lagged: bool,
) -> Option<String> {
    let why = grants::why_not(&held.grants, p, class, product, span, lagged)?;
    Some(
        (held.option_down.iter())
            .find(|down| down.provider == p && down.reaches(class, product))
            .map_or(why, |down| down.reason.clone()),
    )
}

/// Why `p` does not stream `g`, in the order a tick stream has always said it.
fn why_not_live(
    g: &Get,
    class: InstrumentClass,
    policy: &Policy,
    held: &Held,
    p: ProviderId,
) -> Option<String> {
    let product = g.product;
    // A typed live word is a provider feature: only one declaring it honours
    // it, so it is refused before the provider's tier.
    if let Some(word) = g
        .words
        .keys()
        .find(|word| !products::declares(p, product, Span::Live, word))
    {
        return Some(format!("does not take {word}"));
    }
    if !products::reads(p).contains(&(class, product, Span::Live)) {
        return Some(format!("streams no {} {}", class.wire(), product.wire()));
    }
    if policy.by_order && !products::by_order(p).contains(&class) {
        return Some(format!("builds no {} book by order", class.wire()));
    }
    if policy.acts && super::plugin::facts(p).is_some_and(|facts| facts.process) {
        return Some("a plugin's process feeds no stream an order acts on".into());
    }
    if policy.live_only
        && let Some(Access::Delayed { late_s }) = held.grants.access(p, class, Some(product))
    {
        return Some(format!(
            "your plan streams {} {} {} min late; {}",
            class.wire(),
            product.wire(),
            late_s / 60,
            grants::LIVE_ONLY
        ));
    }
    if let Some(why) = plan_why_not(held, p, class, product, Span::Live, policy.lagged) {
        return Some(why);
    }
    // A full provider is passed over for a new symbol, so it overflows to the next ranked one.
    if let Some(cap) = super::plugin::capacity(p, class, product) {
        let streamed = held.streaming.get(&p);
        let in_use = streamed.map_or(0, BTreeSet::len);
        // Joining a symbol already streamed takes no slot.
        let new: BTreeSet<String> = (g.symbols.iter().map(Subject::key))
            .filter(|symbol| !streamed.is_some_and(|held| held.contains(symbol)))
            .collect();
        if !new.is_empty() && in_use + new.len() > cap {
            return Some(format!("streams {cap} symbols at once, {in_use} in use"));
        }
    }
    (super::plugin::facts(p).filter(|_| !held.declared))
        .and_then(|facts| (facts.refuses)(product, g))
}

/// `p`'s place within `span`, its plan's ([`grants::rank`]) first in bars and
/// now: history bars at an interval by [`data_request::rank_key`], live by
/// [`Ties::stream`]. Other history by [`Ties::reference`], else metered
/// last, the plan only breaking ties: a market-data plan says nothing of
/// contract facts. Then its [`Ties::place`] among equals (inside the
/// bars key, after cost and volume). One in [`Ties::last`] is after every
/// other provider on any plan in every read but a bars one, and one in
/// [`Ties::now_last`] before it in a read at now alone. A live product a
/// provider polls (`Facts::polled`) is
/// after every pushed one, and one it samples (`Facts::sampled`) after every
/// whole one and before a polled one.
fn rank(
    g: &Get,
    span: Span,
    class: InstrumentClass,
    held: &Held,
    p: ProviderId,
) -> (u8, u8, u8, Option<RankKey>) {
    let (ties, id) = (held.ties, p.wire());
    let plan = grants::rank(&held.grants, p, class, g.product, span);
    let last = ties.last(id);
    let place = ties.place(id);
    match span {
        Span::History => match request(g, class, p) {
            Some(req) => (plan, 0, 0, bars_key(&req, class, p, ties)),
            None => (
                u8::from(last),
                ties.reference(g.product, class, id)
                    .unwrap_or_else(|| u8::from(products::metered(p))),
                plan * 10 + place,
                None,
            ),
        },
        Span::Now if last => (u8::MAX, 0, place, None),
        Span::Now if ties.now_last(id) => (u8::MAX - 1, plan, place, None),
        Span::Now => (plan, 0, place, None),
        // A polled stream after every pushed one on any plan.
        Span::Live
            if super::plugin::facts(p).is_some_and(|facts| facts.polled.contains(&g.product)) =>
        {
            (u8::MAX, plan, place, None)
        }
        // A sampled tape after every whole pushed one on any plan, before a polled one.
        Span::Live if super::plugin::sampled(p, class, g.product) => {
            (u8::MAX - 1, plan, place, None)
        }
        Span::Live => (plan * 10 + ties.stream(id), 0, place, None),
    }
}

/// `p`'s [`RankKey`] for `req` read as `class`, `None` where its row (or no
/// row) does not serve it.
fn bars_key(
    req: &DataRequest,
    class: InstrumentClass,
    p: ProviderId,
    ties: &Ties,
) -> Option<RankKey> {
    data_request::rank_key(req, class, bars_cap(p)?, ties.place(p.wire()))
}

/// The capable of `linked` for `req`, in [`RankKey`] order; ties in
/// [`capped`]'s order.
#[must_use]
pub fn bars_rank(req: &DataRequest, linked: &[ProviderId], ties: &Ties) -> Vec<ProviderId> {
    let Some(class) = req.item.class() else {
        return Vec::new();
    };
    let mut keyed: Vec<(RankKey, ProviderId)> = (capped().into_iter())
        .filter(|(p, _)| linked.contains(p))
        .filter_map(|(p, _)| Some((bars_key(req, class, p, ties)?, p)))
        .collect();
    keyed.sort_by_key(|(key, _)| *key);
    keyed.into_iter().map(|(_, p)| p).collect()
}

/// `p`'s row where it serves `req`, `None` where it does not.
#[must_use]
pub fn capable(req: &DataRequest, p: ProviderId) -> Option<&'static ProviderCap> {
    let class = req.item.class()?;
    bars_cap(p).filter(|cap| cap.serves(req, class))
}

/// Every provider with a row that serves `class` bars, linked or not: what a
/// refusal names when nothing linked can answer an ask.
#[must_use]
pub fn serving(class: InstrumentClass) -> Vec<ProviderId> {
    (capped().into_iter())
        .filter(|(_, cap)| cap.classes.contains(&class))
        .map(|(p, _)| p)
        .collect()
}

/// `secs`'s UTC day, `2026-10-28`; one no date holds as it is.
pub(super) fn utc_day(secs: i64) -> String {
    chrono::DateTime::from_timestamp(secs, 0)
        .map_or_else(|| secs.to_string(), |t| t.format("%Y-%m-%d").to_string())
}

/// `AAPL 1m 2023-04-03..2024-04-01 raw`.
#[must_use]
pub fn spoken(req: &DataRequest) -> String {
    format!(
        "{} {} {}..{} {}",
        req.item.key(),
        req.interval.wire(),
        utc_day(req.start),
        utc_day(req.end),
        adjustment_word(req.adjustment)
    )
}

/// Why `provider` cannot serve `req` as `class`, in words that say what to change.
fn bars_why_not(req: &DataRequest, class: InstrumentClass, provider: ProviderId) -> String {
    let Some(cap) = bars_cap(provider) else {
        return format!("{} is not in the table", provider.wire());
    };
    let name = provider.wire();
    if cap.classes.is_empty() {
        return format!("{name} serves no bars");
    }
    if !cap.classes.contains(&class) {
        let served: Vec<&str> = cap.classes.iter().map(|c| c.wire()).collect();
        return format!(
            "{name} serves {}, not {}",
            served.join(" and "),
            class.wire()
        );
    }
    if !cap.intervals_of(class).contains(&req.interval) {
        let served: Vec<&str> = cap.intervals_of(class).iter().map(|i| i.wire()).collect();
        return format!("{name} serves {}", served.join(" and "));
    }
    if let Some(why) = bases_why_not(provider, cap, req.adjustment) {
        return why;
    }
    format!("{name} serves {}", spoken(req))
}

/// A span of `req`'s bars of `asked` (its symbol's item) as a [`Get`], on its
/// basis and its tape ([`EquitySession::tape`]).
#[must_use]
pub fn bars_span(asked: &Subject, req: &DataRequest) -> Get {
    let tf = req.interval.timeframe();
    Get {
        timeframe: Some(tf),
        adjustment: Some(req.adjustment),
        session: Some(
            asked
                .class()
                .map_or(req.session, |class| req.session.tape(class, tf)),
        ),
        from: Some(req.start),
        ..Get::new(DataProduct::Bars, vec![asked.clone()], req.end)
    }
}

/// The default `HistoryPlane::source`'s answer: a plane with no hub links nothing.
pub(super) fn unlinked(product: DataProduct, class: Option<InstrumentClass>) -> ReadError {
    not_served(product, class, Vec::new())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use taji_plugin::vendor::VendorError;

    use super::*;
    use InstrumentClass::{Crypto, Equity, Forex, Future};
    use taji_brokerage::data_request::{Access, Depth};
    use taji_types::Timeframe;

    use crate::hub::grants::ClassGrant;
    use taji_open_ties::BUILD;

    const JAN_2_2024: i64 = 1_704_153_600;
    const JAN_2_2020: i64 = 1_577_923_200;
    fn all() -> [ProviderId; 4] {
        [
            taji_alpaca::provider(),
            taji_tradestation::provider(),
            taji_databento::provider(),
            taji_robinhood::provider(),
        ]
    }

    const DAY: i64 = 86_400;

    fn it(text: &str) -> Subject {
        text.parse().expect("an item")
    }

    fn req(start: i64, adjustment: Adjustment) -> DataRequest {
        DataRequest::new(
            &it("equity:aapl"),
            Interval::OneMinute,
            start,
            start + DAY,
            adjustment,
        )
        .unwrap()
    }

    #[test]
    fn rank_orders_capable_linked_providers() {
        assert_eq!(
            bars_rank(&req(JAN_2_2024, Adjustment::SplitSpinoff), &all(), &BUILD),
            [
                taji_robinhood::provider(),
                taji_tradestation::provider(),
                taji_alpaca::provider()
            ]
        );
        let daily = DataRequest::new(
            &it("equity:aapl"),
            Interval::Daily,
            JAN_2_2024,
            JAN_2_2024 + DAY,
            Adjustment::SplitSpinoff,
        )
        .unwrap();
        assert_eq!(
            bars_rank(&daily, &all(), &BUILD),
            [
                // 960/min measured, ahead of TradeStation's 100; Alpaca by place.
                taji_robinhood::provider(),
                taji_tradestation::provider(),
                taji_alpaca::provider()
            ]
        );
        assert_eq!(
            bars_rank(&req(JAN_2_2024, Adjustment::Raw), &all(), &BUILD),
            [taji_alpaca::provider(), taji_databento::provider()]
        );
        assert!(bars_rank(&req(JAN_2_2024, Adjustment::Raw), &[], &BUILD).is_empty());
        assert!(
            !bars_rank(&req(JAN_2_2020, Adjustment::SplitSpinoff), &all(), &BUILD)
                .contains(&taji_databento::provider())
        );
        assert!(
            capable(
                &req(JAN_2_2024, Adjustment::Raw),
                taji_databento::provider()
            )
            .is_some()
        );
    }

    /// Massive states split and not split-spinoff: a split-spinoff ask never
    /// reaches it, named or not.
    #[test]
    fn a_split_only_provider_never_answers_a_split_spinoff_ask() {
        let daily = DataRequest::new(
            &it("equity:aapl"),
            Interval::Daily,
            JAN_2_2024,
            JAN_2_2024 + DAY,
            Adjustment::SplitSpinoff,
        )
        .unwrap();
        let (alpaca, massive) = (taji_alpaca::provider(), taji_massive::provider());
        assert_eq!(bars_rank(&daily, &[massive, alpaca], &BUILD), [alpaca]);
        assert!(bars_rank(&daily, &[massive], &BUILD).is_empty());
        assert!(capable(&daily, massive).is_none());
        let dividends = DataRequest {
            adjustment: Adjustment::SplitDividendSpinoff,
            ..daily
        };
        assert!(capable(&dividends, massive).is_none());
    }

    /// Alpaca's 1h first paint is two extended sessions' bars (`plugins/alpaca/README.md`).
    #[test]
    fn alpacas_hour_first_paint_is_32_bars() {
        let alpaca = bars_cap(taji_alpaca::provider()).expect("an Alpaca row");
        assert_eq!(alpaca.first(Interval::Hour), Some(32));
    }

    fn depth(provider: ProviderId, class: InstrumentClass, interval: Interval) -> Option<Depth> {
        bars_cap(provider).and_then(|cap| cap.depth(class, interval))
    }

    /// Databento's daily bar is `EQUS.SUMMARY`'s, which starts 2024-07-01, a
    /// year after the minute series.
    #[test]
    fn depth_is_per_class_and_interval() {
        use InstrumentClass::{Equity, Future, Index, Option as Opt};
        let db = taji_databento::provider();
        assert_eq!(
            depth(db, Equity, Interval::Daily),
            Some(Depth::Since(1_719_792_000))
        );
        assert_eq!(
            depth(db, Equity, Interval::OneMinute),
            Some(Depth::Since(1_679_961_600))
        );
        assert_eq!(
            depth(db, Future, Interval::OneMinute),
            Some(Depth::Since(1_275_782_400))
        );
        assert_eq!(
            depth(db, Opt, Interval::Daily),
            Some(Depth::Since(1_364_774_400))
        );
        let rh = taji_robinhood::provider();
        assert_eq!(
            depth(rh, Equity, Interval::OneMinute),
            Some(Depth::Rolling(41))
        );
        assert_eq!(
            depth(rh, Index, Interval::Daily),
            Some(Depth::Since(946_857_600))
        );
        assert_eq!(depth(rh, Index, Interval::OneMinute), None);
        assert_eq!(
            depth(rh, Equity, Interval::HalfHour),
            Some(Depth::Rolling(41)),
            "a coarse tier reaches as far as its minutes"
        );
        let alpaca = taji_alpaca::provider();
        assert_eq!(
            depth(alpaca, Opt, Interval::Daily),
            Some(Depth::Since(1_704_067_200))
        );
        assert_eq!(
            depth(alpaca, Opt, Interval::OneMinute),
            Some(Depth::Since(1_704_067_200))
        );
        assert_eq!(
            depth(taji_schwab::provider(), Equity, Interval::OneMinute),
            Some(Depth::Rolling(48))
        );
        let schwab = taji_schwab::provider();
        assert_eq!(
            depth(schwab, Equity, Interval::Daily),
            Some(Depth::Since(468_115_200))
        );
        assert_eq!(
            depth(schwab, Index, Interval::OneMinute),
            Some(Depth::Rolling(48))
        );
        assert_eq!(
            depth(schwab, Future, Interval::HalfHour),
            Some(Depth::Rolling(40)),
            "a future keeps its last 40,000 candles"
        );
        assert_eq!(
            depth(schwab, Future, Interval::Daily),
            Some(Depth::Since(86_400))
        );
        assert_eq!(
            depth(schwab, Opt, Interval::Daily),
            Some(Depth::Since(1_636_329_600))
        );
        assert_eq!(depth(taji_ibkr::provider(), Equity, Interval::Daily), None);
    }

    /// Only an equity has a corporate-action basis: every other class's ask,
    /// at the default basis and an interval its row serves, reaches every
    /// provider whose row lists the class.
    #[test]
    fn a_class_without_corporate_actions_ignores_the_basis() {
        let _table = crate::hub::plugin::TABLE.blocking_read();
        let linked: Vec<ProviderId> = capped().into_iter().map(|(p, _)| p).collect();
        for (provider, cap) in capped() {
            for &class in cap
                .classes
                .iter()
                .filter(|c| **c != InstrumentClass::Equity)
            {
                let item = match class {
                    InstrumentClass::Index => "index:$SPX",
                    InstrumentClass::Future => "future:ESZ26",
                    InstrumentClass::Option => "option:SPY260925C00660000",
                    InstrumentClass::Crypto => "crypto:BTC/USD",
                    InstrumentClass::FutureOption => "future_option:NQZ26 C30750",
                    InstrumentClass::Forex => "forex:EUR/USD",
                    InstrumentClass::Equity => unreachable!(),
                };
                let served = cap.intervals_of(class);
                let interval = if served.contains(&Interval::Daily) {
                    Interval::Daily
                } else {
                    served[0]
                };
                let ask = DataRequest::new(
                    &it(item),
                    interval,
                    JAN_2_2024,
                    JAN_2_2024 + DAY,
                    Adjustment::SplitSpinoff,
                )
                .unwrap();
                assert!(
                    bars_rank(&ask, &linked, &BUILD).contains(&provider),
                    "{provider:?} serves {class:?} and is not ranked for it"
                );
                assert!(capable(&ask, provider).is_some());
            }
        }
    }

    /// A class a provider does not serve stops at the table: the ask never
    /// reaches that venue, and `serving` names who does. Crypto is Alpaca's
    /// (`CryptoBars`, `plugins/alpaca/README.md`), TradeStation's (`BTCUSD`),
    /// Robinhood's (the Legend window's chart, first on its rate), Massive's, IBKR's and Yahoo's, and an index
    /// TradeStation's (`$SPX.X`, `plugins/tradestation/README.md`).
    #[test]
    fn a_class_a_provider_does_not_serve_is_refused() {
        let _table = crate::hub::plugin::TABLE.blocking_read();
        let crypto = DataRequest::new(
            &it("crypto:BTC/USD"),
            Interval::Daily,
            JAN_2_2024,
            JAN_2_2024 + DAY,
            Adjustment::SplitSpinoff,
        )
        .unwrap();
        // The free three, the higher measured rate leading among equal places; Alpaca's place is after both.
        assert_eq!(
            bars_rank(&crypto, &all(), &BUILD),
            [
                taji_robinhood::provider(),
                taji_tradestation::provider(),
                taji_alpaca::provider()
            ]
        );
        assert!(capable(&crypto, taji_databento::provider()).is_none());
        let listed = [
            taji_alpaca::provider(),
            taji_tradestation::provider(),
            taji_robinhood::provider(),
            taji_massive::provider(),
            taji_fmp::provider(),
            taji_ibkr::provider(),
            taji_yahoo::provider(),
        ];
        assert_eq!(serving(InstrumentClass::Crypto), listed);

        let index = DataRequest::new(
            &it("index:$SPX.X"),
            Interval::Daily,
            JAN_2_2024,
            JAN_2_2024 + DAY,
            Adjustment::SplitSpinoff,
        )
        .unwrap();
        // The free two, the higher measured rate leading; Databento's `DBIX.CORE` is metered, so last.
        assert_eq!(
            bars_rank(&index, &all(), &BUILD),
            [
                taji_robinhood::provider(),
                taji_tradestation::provider(),
                taji_databento::provider()
            ]
        );
        assert!(capable(&index, taji_alpaca::provider()).is_none());
        let listed = [
            taji_tradestation::provider(),
            taji_databento::provider(),
            taji_robinhood::provider(),
            taji_massive::provider(),
            taji_fmp::provider(),
            taji_ibkr::provider(),
            taji_schwab::provider(),
            taji_yahoo::provider(),
        ];
        assert_eq!(serving(InstrumentClass::Index), listed);

        let future = DataRequest::new(
            &it("continuous:ES1!"),
            Interval::Daily,
            JAN_2_2024,
            JAN_2_2024 + DAY,
            Adjustment::SplitSpinoff,
        )
        .unwrap();
        // The free two, the higher measured rate leading; Databento's raw futures bars answer too, metered, so last.
        assert_eq!(
            bars_rank(&future, &all(), &BUILD),
            [
                taji_robinhood::provider(),
                taji_tradestation::provider(),
                taji_databento::provider()
            ]
        );
        let listed = [
            taji_alpaca::provider(),
            taji_tradestation::provider(),
            taji_databento::provider(),
            taji_robinhood::provider(),
            taji_massive::provider(),
            taji_fmp::provider(),
            taji_ibkr::provider(),
            taji_schwab::provider(),
            taji_yahoo::provider(),
        ];
        assert_eq!(serving(InstrumentClass::Equity), listed);
    }

    /// Yahoo answers split-adjusted bars alone, free, after every free
    /// provider by its place and before a metered one.
    #[test]
    fn yahoo_ranks_after_every_free_provider_on_split() {
        let linked = [
            taji_yahoo::provider(),
            taji_massive::provider(),
            taji_alpaca::provider(),
        ];
        assert_eq!(
            bars_rank(&req(JAN_2_2024, Adjustment::Split), &linked, &BUILD),
            [
                taji_massive::provider(),
                taji_alpaca::provider(),
                taji_yahoo::provider()
            ]
        );
        assert!(
            capable(
                &req(JAN_2_2024, Adjustment::SplitSpinoff),
                taji_yahoo::provider()
            )
            .is_none()
        );
        assert!(capable(&req(JAN_2_2024, Adjustment::Raw), taji_yahoo::provider()).is_none());
    }

    /// Yahoo's option charts run 1m, 2m and 1d: a native 5m or 30m ask answers
    /// empty, which the store would hold as the span's answer. Yahoo ranks out.
    #[test]
    fn yahoo_serves_option_bars_at_one_minute_and_daily_alone() {
        let ask = |text: &str, interval| {
            DataRequest::new(
                &it(text),
                interval,
                JAN_2_2024,
                JAN_2_2024 + DAY,
                Adjustment::Split,
            )
            .unwrap()
        };
        let option = "option:SPY260925C00660000";
        for interval in [Interval::FiveMinute, Interval::HalfHour] {
            let asked = ask(option, interval);
            assert!(
                capable(&asked, taji_yahoo::provider()).is_none(),
                "{interval:?}"
            );
            assert!(
                bars_rank(&asked, &[taji_yahoo::provider()], &BUILD).is_empty(),
                "{interval:?}"
            );
        }
        for interval in [Interval::OneMinute, Interval::Daily] {
            let served = ask(option, interval);
            assert!(
                capable(&served, taji_yahoo::provider()).is_some(),
                "{interval:?}"
            );
        }
        let equity = ask("equity:AAPL", Interval::FiveMinute);
        assert!(capable(&equity, taji_yahoo::provider()).is_some());
    }

    /// Yahoo serves a pair's bars (`EURUSD=X`, probed 2026-10-31).
    #[test]
    fn yahoo_serves_forex_bars() {
        let pair = DataRequest::new(
            &it("forex:EUR/USD"),
            Interval::Daily,
            JAN_2_2024,
            JAN_2_2024 + DAY,
            Adjustment::Split,
        )
        .unwrap();
        assert!(capable(&pair, taji_yahoo::provider()).is_some());
        assert!(serving(InstrumentClass::Forex).contains(&taji_yahoo::provider()));
    }

    /// Schwab's `pricehistory` serves equity, index, future and option bars,
    /// at split-spinoff for an equity, free, ranked by its rate ahead of
    /// TradeStation's, Alpaca after both by place; no forex or crypto.
    #[test]
    fn schwab_serves_its_bars_ahead_of_tradestation() {
        let schwab = taji_schwab::provider();
        assert_eq!(ProviderId::from_wire("schwab"), Some(schwab));
        assert_eq!(crate::venues::provider(taji_schwab::venue()), Some(schwab));
        let linked = [
            taji_tradestation::provider(),
            schwab,
            taji_alpaca::provider(),
        ];
        assert_eq!(
            bars_rank(&req(JAN_2_2024, Adjustment::SplitSpinoff), &linked, &BUILD),
            [
                schwab,
                taji_tradestation::provider(),
                taji_alpaca::provider()
            ]
        );
        let ask = |item, interval| {
            DataRequest::new(
                &it(item),
                interval,
                JAN_2_2024,
                JAN_2_2024 + DAY,
                Adjustment::SplitSpinoff,
            )
            .unwrap()
        };
        for item in [
            "index:$SPX",
            "future:ESZ26",
            "continuous:@ES",
            "option:AAPL261218C00250000",
        ] {
            for interval in Interval::FROM_MINUTE {
                assert!(capable(&ask(item, interval), schwab).is_some(), "{item}");
            }
        }
        for item in [
            "crypto:BTC/USD",
            "forex:EUR/USD",
            "future_option:NQZ26 C30750",
        ] {
            assert!(
                capable(&ask(item, Interval::Daily), schwab).is_none(),
                "{item}"
            );
        }
        assert!(capable(&req(JAN_2_2024, Adjustment::Raw), schwab).is_none());
    }

    /// An option ask reaches Alpaca, TradeStation, Robinhood (whose volumeless
    /// minute bars answer last), IBKR and Databento (metered, last): a basis
    /// is an equity's. Robinhood's `minute` reaches an index too.
    #[test]
    fn an_option_ask_reaches_the_option_bar_providers_alone() {
        let option = DataRequest::new(
            &it("option:SPY260925C00660000"),
            Interval::OneMinute,
            JAN_2_2024,
            JAN_2_2024 + DAY,
            Adjustment::SplitSpinoff,
        )
        .unwrap();
        assert_eq!(
            bars_rank(&option, &all(), &BUILD),
            [
                taji_tradestation::provider(),
                taji_alpaca::provider(),
                taji_robinhood::provider(),
                taji_databento::provider()
            ]
        );
        let index = DataRequest::new(
            &it("index:$SPX"),
            Interval::OneMinute,
            JAN_2_2024,
            JAN_2_2024 + DAY,
            Adjustment::SplitSpinoff,
        )
        .unwrap();
        assert!(capable(&index, taji_robinhood::provider()).is_some());
    }

    /// A provider with no bars row stands after every one with a row.
    #[test]
    fn a_provider_with_no_row_is_placed_last() {
        let toy = ProviderId::register("toy-x").expect("a provider id");
        assert_eq!(BUILD.place(toy.wire()), 9);
    }

    /// Crypto bars and quotes, history and live.
    const CRYPTO: &[(InstrumentClass, DataProduct, Span)] = &[
        (Crypto, DataProduct::Bars, Span::History),
        (Crypto, DataProduct::Quotes, Span::Live),
    ];

    const fn crypto_bars(cost: data_request::CostClass) -> ProviderCap {
        ProviderCap {
            classes: &[Crypto],
            intervals: &Interval::FROM_MINUTE,
            first: &[],
            narrowed: &[],
            depth: &[],
            adjustments: &[],
            volumeless: &[],
            cost,
            rate_per_min: 0,
            native: &[],
            clip_s: &[],
            basisless: false,
            forms_day: false,
        }
    }

    static METERED_BARS: ProviderCap = crypto_bars(data_request::CostClass::Metered);
    static FREE_BARS: ProviderCap = crypto_bars(data_request::CostClass::Free);

    /// The unnamed source wins every fact and plan key it is asked by: free
    /// bars, a real-time plan.
    static NAMED: crate::hub::plugin::Facts = crate::hub::plugin::Facts {
        id: "tie-named",
        reads: CRYPTO,
        bars_cap: Some(&METERED_BARS),
        ..crate::hub::plugin::Facts::NONE
    };
    static UNNAMED: crate::hub::plugin::Facts = crate::hub::plugin::Facts {
        id: "tie-unnamed",
        reads: CRYPTO,
        bars_cap: Some(&FREE_BARS),
        ..crate::hub::plugin::Facts::NONE
    };
    static NAMES_ONE: Ties = Ties {
        seat: &["tie-named"],
        stream: &[("tie-named", 0)],
        ..Ties::NONE
    };

    /// Facts a test put in the process's table, out again as it ends.
    struct Retract(&'static [&'static str]);
    impl Drop for Retract {
        fn drop(&mut self) {
            let _ = crate::hub::plugin::swap(self.0, &[]);
        }
    }

    #[test]
    fn an_unnamed_source_ranks_after_every_named_one() {
        let _table = crate::hub::plugin::TABLE.blocking_write();
        let _retract = Retract(&["tie-named", "tie-unnamed"]);
        crate::hub::plugin::admit(&[&NAMED, &UNNAMED]).expect("admitted");
        let named = ProviderId::register(NAMED.id).expect("an id");
        let unnamed = ProviderId::register(UNNAMED.id).expect("an id");
        let grants = seated(
            seated(
                Grants::default(),
                named,
                &[(Crypto, access(Access::Delayed { late_s: 900 }))],
            ),
            unnamed,
            &[(Crypto, access(Access::Realtime))],
        );
        let set = Held {
            grants,
            now: AT + 86_400,
            ties: &NAMES_ONE,
            ..Held::linked(vec![unnamed, named])
        };
        let btc: Subject = "crypto:BTC/USD".parse().expect("an item");
        let history = Get {
            timeframe: Some(Timeframe::OneMinute),
            from: Some(AT),
            ..Get::new(DataProduct::Bars, vec![btc.clone()], AT + 3_600)
        };
        let policy = Policy::default();
        assert_eq!(
            order(&history, Span::History, Crypto, &policy, &set),
            Ok(vec![named, unnamed])
        );
        let quotes = Get::new(DataProduct::Quotes, vec![btc], AT);
        assert_eq!(
            streamed(&quotes, Crypto, &policy, &set),
            Ok(vec![named, unnamed])
        );
    }

    const CRYPTO_DEPTH: &[(InstrumentClass, DataProduct, Span)] =
        &[(Crypto, DataProduct::Depth, Span::Live)];
    static BY_PRICE: crate::hub::plugin::Facts = crate::hub::plugin::Facts {
        id: "book-by-price",
        reads: CRYPTO_DEPTH,
        ..crate::hub::plugin::Facts::NONE
    };
    static BY_ORDER: crate::hub::plugin::Facts = crate::hub::plugin::Facts {
        id: "book-by-order",
        reads: CRYPTO_DEPTH,
        by_order: &[Crypto],
        ..crate::hub::plugin::Facts::NONE
    };
    static PRICE_FIRST: Ties = Ties {
        stream: &[("book-by-price", 0), ("book-by-order", 1)],
        ..Ties::NONE
    };

    /// A `by_order` ask passes over a provider ranked first that builds no
    /// book by order; with none left it is refused with why; without the word
    /// routing is unchanged.
    #[test]
    fn a_by_order_book_routes_past_a_provider_building_none() {
        let _table = crate::hub::plugin::TABLE.blocking_write();
        let _retract = Retract(&["book-by-price", "book-by-order"]);
        crate::hub::plugin::admit(&[&BY_PRICE, &BY_ORDER]).expect("admitted");
        let price = ProviderId::register(BY_PRICE.id).expect("an id");
        let by_order = ProviderId::register(BY_ORDER.id).expect("an id");
        let held = |linked: Vec<ProviderId>| Held {
            ties: &PRICE_FIRST,
            ..Held::linked(linked)
        };
        let depth = Get::new(
            DataProduct::Depth,
            vec!["crypto:BTC/USD".parse().expect("an item")],
            AT,
        );
        let asked = Policy {
            by_order: true,
            ..Policy::default()
        };
        let both = held(vec![price, by_order]);
        assert_eq!(
            streamed(&depth, Crypto, &Policy::default(), &both),
            Ok(vec![price, by_order])
        );
        assert_eq!(streamed(&depth, Crypto, &asked, &both), Ok(vec![by_order]));
        let refused = streamed(&depth, Crypto, &asked, &held(vec![price])).expect_err("refused");
        assert_eq!(
            reasons(&refused),
            vec![(price, "builds no crypto book by order".to_string())]
        );
    }

    /// Forex bars and quotes, history and live.
    const FOREX: &[(InstrumentClass, DataProduct, Span)] = &[
        (Forex, DataProduct::Bars, Span::History),
        (Forex, DataProduct::Quotes, Span::Live),
    ];

    static FOREX_BARS: ProviderCap = ProviderCap {
        classes: &[Forex],
        ..crypto_bars(data_request::CostClass::Free)
    };

    static LIST_A: crate::hub::plugin::Facts = crate::hub::plugin::Facts {
        id: "list-a",
        reads: FOREX,
        bars_cap: Some(&FOREX_BARS),
        ..crate::hub::plugin::Facts::NONE
    };
    static LIST_B: crate::hub::plugin::Facts = crate::hub::plugin::Facts {
        id: "list-b",
        ..LIST_A
    };
    static LIST_C: crate::hub::plugin::Facts = crate::hub::plugin::Facts {
        id: "list-c",
        ..LIST_A
    };
    /// Names `list-a` before `list-b`, and not `list-c`.
    static NAMES_TWO: Ties = Ties {
        seat: &["list-a", "list-b"],
        place: &[("list-a", 0), ("list-b", 1)],
        stream: &[("list-a", 0), ("list-b", 1)],
        ..Ties::NONE
    };

    /// Three equal sources on real-time plans, linked in reverse, and a state
    /// dir whose `prefer.json` lists `list` for forex.
    fn listed(list: &[&str]) -> (tempfile::TempDir, [ProviderId; 3], Held) {
        crate::hub::plugin::admit(&[&LIST_A, &LIST_B, &LIST_C]).expect("admitted");
        let ids = [LIST_A.id, LIST_B.id, LIST_C.id];
        let [a, b, c] = ids.map(|id| ProviderId::register(id).expect("an id"));
        let grants = [a, b, c].into_iter().fold(Grants::default(), |grants, p| {
            seated(grants, p, &[(Forex, access(Access::Realtime))])
        });
        let dir = tempfile::tempdir().expect("a state dir");
        std::fs::write(
            dir.path().join(crate::hub::PREFER_FILE),
            serde_json::json!({ "data": { "forex": list } }).to_string(),
        )
        .expect("prefer.json");
        let set = Held {
            preferred: crate::hub::preferred(dir.path(), DataProduct::Bars, Forex),
            grants,
            now: AT + 86_400,
            ties: &NAMES_TWO,
            ..Held::linked(vec![c, b, a])
        };
        (dir, [a, b, c], set)
    }

    fn pair_bars() -> Get {
        Get {
            timeframe: Some(Timeframe::OneMinute),
            from: Some(AT),
            ..Get::new(
                DataProduct::Bars,
                vec!["forex:EUR/USD".parse().expect("an item")],
                AT + 3_600,
            )
        }
    }

    fn pair_quotes() -> Get {
        Get::new(
            DataProduct::Quotes,
            vec!["forex:EUR/USD".parse().expect("an item")],
            AT,
        )
    }

    /// The user's list leads in its order, an unnamed source first; the rest
    /// follow by the hub's rule, in a history read and a live open.
    #[test]
    fn the_users_list_orders_a_read() {
        let _table = crate::hub::plugin::TABLE.blocking_write();
        let _retract = Retract(&["list-a", "list-b", "list-c"]);
        let none = Policy::default();
        let (_dir, [a, b, c], unlisted) = listed(&[]);
        assert_eq!(
            order(&pair_bars(), Span::History, Forex, &none, &unlisted),
            Ok(vec![a, b, c])
        );
        assert_eq!(
            streamed(&pair_quotes(), Forex, &none, &unlisted),
            Ok(vec![a, b, c])
        );
        let (_dir, _, set) = listed(&["list-c", "list-b"]);
        assert_eq!(
            order(&pair_bars(), Span::History, Forex, &none, &set),
            Ok(vec![c, b, a])
        );
        assert_eq!(
            streamed(&pair_quotes(), Forex, &none, &set),
            Ok(vec![c, b, a])
        );
    }

    /// A listed source switched off is passed over, never a refusal; its word
    /// stays on disk, and on again it leads again.
    #[test]
    fn a_listed_source_that_is_off_is_skipped_and_kept() {
        let _table = crate::hub::plugin::TABLE.blocking_write();
        let _retract = Retract(&["list-a", "list-b", "list-c"]);
        let none = Policy::default();
        let (dir, [a, b, c], on) = listed(&["list-a", "list-b"]);
        let off = Held {
            linked: vec![c, b],
            off: vec![a],
            ..on.clone()
        };
        assert_eq!(
            order(&pair_bars(), Span::History, Forex, &none, &off),
            Ok(vec![b, c])
        );
        assert_eq!(streamed(&pair_quotes(), Forex, &none, &off), Ok(vec![b, c]));
        assert_eq!(
            crate::hub::preferred(dir.path(), DataProduct::Bars, Forex),
            vec![a, b]
        );
        assert_eq!(
            order(&pair_bars(), Span::History, Forex, &none, &on),
            Ok(vec![a, b, c])
        );
    }

    /// A read no linked provider serves names each switched-off provider that
    /// would serve it as tried, off; one that would not stays unnamed.
    #[test]
    fn a_switched_off_keyless_provider_is_tried_off() {
        let (yahoo, edgar) = (taji_yahoo::provider(), taji_edgar::provider());
        let off = Held {
            off: vec![yahoo, edgar],
            ..held(&[])
        };
        match order(
            &ask(DataProduct::Bars, Some(AT), AT + 3_600),
            Span::History,
            Equity,
            &Policy::default(),
            &off,
        ) {
            Err(ReadError::NotServed { tried, reason, .. }) => {
                assert_eq!(
                    tried,
                    vec![Tried {
                        provider: yahoo,
                        why: off_words(yahoo),
                    }],
                    "{reason}"
                );
                assert_eq!(reason, "yahoo: data is off: turn it on in Connections");
            }
            other => panic!("{other:?}"),
        }
    }

    /// A product only an option serves, refused by the plan, is passed over with the option's down reason while the
    /// option is on and down; off, with the option named to switch on.
    #[test]
    fn an_option_on_but_down_passes_over_with_its_down_reason() {
        crate::hub::plugin::seeded();
        let rh = taji_robinhood::provider();
        let refused = ClassGrant {
            products: BTreeMap::from([(DataProduct::Bars, Access::Refused)]),
            ..ClassGrant::default()
        };
        let off = Held {
            grants: seated(Grants::default(), rh, &[(Future, refused)]),
            ..held(&[rh])
        };
        let [window] = crate::hub::plugin::options(rh) else {
            panic!("one option");
        };
        let down = Held {
            option_down: vec![Down {
                provider: rh,
                state: crate::hub::plugin::DownState::Retrying,
                reason: "Robinhood's window closed".into(),
                reopen: true,
                products: Some(window.products),
            }],
            ..off.clone()
        };
        let mes = Get {
            timeframe: Some(Timeframe::OneMinute),
            ..live(DataProduct::Bars, "continuous:@MES")
        };
        let why =
            |held: &Held| reasons(&streamed(&mes, Future, &Policy::default(), held).unwrap_err());
        assert_eq!(
            why(&off),
            [(
                rh,
                "Robinhood serves this with Robinhood Legend on".to_string()
            )]
        );
        assert_eq!(why(&down), [(rh, "Robinhood's window closed".to_string())]);
    }

    /// A read one provider serves lists a switched-off provider that would
    /// serve it among the skipped, for a later failure's `tried`.
    #[test]
    fn a_switched_off_keyless_provider_is_skipped_beside_a_served_one() {
        let (alpaca, yahoo) = (taji_alpaca::provider(), taji_yahoo::provider());
        let off = Held {
            off: vec![yahoo],
            ..held(&[alpaca])
        };
        let (served, skipped) = judge(
            &ask(DataProduct::Bars, Some(AT), AT + 3_600),
            Span::History,
            Equity,
            &Policy::default(),
            &off,
        )
        .unwrap();
        assert_eq!(served, vec![alpaca]);
        assert_eq!(skipped, vec![(yahoo, off_words(yahoo))]);
    }

    /// Noon UTC on `y-m-d`.
    fn noon(y: i32, m: u32, d: u32) -> i64 {
        NaiveDate::from_ymd_opt(y, m, d)
            .and_then(|day| day.and_hms_opt(12, 0, 0))
            .expect("a date")
            .and_utc()
            .timestamp()
    }

    fn on(caev: Caev, y: i32, m: u32, d: u32) -> Action {
        (Some(caev), NaiveDate::from_ymd_opt(y, m, d))
    }

    /// AAPL's 4:1 split ex 2020-08-31: a Raw-only provider serves a
    /// split-spinoff read from 2021 on raw and refuses one from 2019; a split
    /// never tells Split from SplitSpinoff, so a Split-only one serves both.
    #[test]
    fn a_split_in_the_window_keeps_a_raw_provider_out() {
        let now = noon(2026, 10, 31);
        let split = [on(Caev::Splf, 2020, 8, 31)];
        let basis = |p, from| equity_basis(p, Adjustment::SplitSpinoff, (from, now), Some(&split));
        assert_eq!(
            basis(taji_databento::provider(), noon(2021, 1, 4)),
            Ok(Adjustment::Raw)
        );
        assert!(basis(taji_databento::provider(), noon(2019, 1, 2)).is_err());
        assert_eq!(
            basis(taji_yahoo::provider(), noon(2019, 1, 2)),
            Ok(Adjustment::Split)
        );
        // On its own ex-date the read's bars are all after it.
        assert_eq!(
            basis(taji_databento::provider(), noon(2020, 8, 31)),
            Ok(Adjustment::Raw)
        );
    }

    /// A dividend ex inside the window keeps a split-spinoff provider out of
    /// a split-dividend-spinoff read; one ex past now, declared, does not.
    #[test]
    fn a_dividend_in_the_window_keeps_a_split_spinoff_provider_out() {
        let now = noon(2024, 3, 1);
        let basis = |actions: &[Action], from| {
            equity_basis(
                taji_tradestation::provider(),
                Adjustment::SplitDividendSpinoff,
                (from, now),
                Some(actions),
            )
        };
        let paid = [on(Caev::Dvca, 2024, 2, 9)];
        assert!(basis(&paid, noon(2024, 1, 2)).is_err());
        assert_eq!(
            basis(&paid, noon(2024, 2, 12)),
            Ok(Adjustment::SplitSpinoff)
        );
        let declared = [on(Caev::Dvca, 2024, 5, 10)];
        assert_eq!(
            basis(&declared, noon(2024, 1, 2)),
            Ok(Adjustment::SplitSpinoff)
        );
    }

    /// Unknown is not equal: no held answer, or a row stating no type or no
    /// ex-date, keeps a provider off its own basis out; one stating the
    /// read's basis needs none.
    #[test]
    fn unknown_actions_keep_a_provider_out() {
        let window = (noon(2026, 1, 2), noon(2026, 10, 31));
        let split_spinoff = Adjustment::SplitSpinoff;
        assert!(equity_basis(taji_yahoo::provider(), split_spinoff, window, None).is_err());
        for unstated in [
            (None, NaiveDate::from_ymd_opt(2026, 3, 2)),
            (Some(Caev::Soff), None),
        ] {
            assert!(
                equity_basis(
                    taji_yahoo::provider(),
                    split_spinoff,
                    window,
                    Some(&[unstated])
                )
                .is_err()
            );
        }
        assert_eq!(
            equity_basis(taji_yahoo::provider(), split_spinoff, window, Some(&[])),
            Ok(Adjustment::Split)
        );
        assert_eq!(
            equity_basis(taji_alpaca::provider(), split_spinoff, window, None),
            Ok(split_spinoff)
        );
    }

    /// `p`'s plan granting each class its grant, beside a real-time Alpaca.
    fn granted_by(p: ProviderId, classes: &[(InstrumentClass, ClassGrant)]) -> Grants {
        seated(alpaca(true), p, classes)
    }

    /// `base` with `p`'s plan granting each class its grant.
    fn seated(base: Grants, p: ProviderId, classes: &[(InstrumentClass, ClassGrant)]) -> Grants {
        let held = std::sync::Mutex::new(base);
        let classes = classes.iter().map(|(c, g)| (*c, Some(g.clone()))).collect();
        grants::seat(&held, std::path::Path::new(""), p, classes);
        held.into_inner().expect("unpoisoned")
    }

    /// An Alpaca key on `atp` or on Basic, beside an entitled TradeStation
    /// ([`grants::tradestation_entitled`]).
    fn alpaca(atp: bool) -> Grants {
        let held = std::sync::Mutex::new(Grants::tier(
            taji_alpaca::provider(),
            if atp { "atp" } else { "basic" },
        ));
        grants::seat(
            &held,
            std::path::Path::new(""),
            taji_tradestation::provider(),
            grants::tradestation_entitled(),
        );
        held.into_inner().expect("unpoisoned")
    }

    /// Massive's plan granting each class its grant.
    fn granted(classes: &[(InstrumentClass, ClassGrant)]) -> Grants {
        granted_by(taji_massive::provider(), classes)
    }

    /// A Databento plan streaming equities.
    fn databento_plan() -> Grants {
        granted_by(
            taji_databento::provider(),
            &[(Equity, access(Access::Realtime))],
        )
    }

    fn access(access: Access) -> ClassGrant {
        ClassGrant {
            access: Some(access),
            ..ClassGrant::default()
        }
    }

    /// Massive's delayed socket: quotes and trades 15 minutes late, no bars.
    fn delayed() -> ClassGrant {
        ClassGrant {
            products: BTreeMap::from([(DataProduct::Bars, Access::History)]),
            ..access(Access::Delayed { late_s: 900 })
        }
    }

    /// 2025-01-02 14:30 UTC, inside every provider's reach.
    const AT: i64 = 1_735_828_200;

    fn held(linked: &[ProviderId]) -> Held {
        Held {
            grants: alpaca(true),
            now: AT + 86_400,
            ties: &BUILD,
            ..Held::linked(linked.to_vec())
        }
    }

    fn span_bars(symbol: &str) -> Get {
        Get {
            timeframe: Some(Timeframe::OneMinute),
            from: Some(AT),
            ..Get::new(
                DataProduct::Bars,
                crate::hub::untyped_item(symbol).into_iter().collect(),
                AT + 3_600,
            )
        }
    }

    /// AAPL's `product` from `from` to `to`; now where `from` is `None`.
    fn ask(product: DataProduct, from: Option<i64>, to: i64) -> Get {
        Get {
            from,
            ..Get::new(product, vec!["equity:AAPL".parse().unwrap()], to)
        }
    }

    /// A stream of `symbol`'s `product`, ordered at [`Span::Live`] ([`streamed`]).
    fn live(product: DataProduct, symbol: &str) -> Get {
        Get::new(
            product,
            crate::hub::untyped_item(symbol).into_iter().collect(),
            AT,
        )
    }

    /// [`order`] at `g`'s own span.
    fn ordered(
        g: &Get,
        class: InstrumentClass,
        policy: &Policy,
        held: &Held,
    ) -> Result<Vec<ProviderId>, ReadError> {
        order(g, span(g), class, policy, held)
    }

    /// [`order`] of a stream.
    fn streamed(
        g: &Get,
        class: InstrumentClass,
        policy: &Policy,
        held: &Held,
    ) -> Result<Vec<ProviderId>, ReadError> {
        order(g, Span::Live, class, policy, held)
    }

    fn reasons(e: &ReadError) -> Vec<(ProviderId, String)> {
        match e {
            ReadError::NotServed { skipped, .. } => skipped
                .iter()
                .map(|s| (s.provider, s.reason.clone()))
                .collect(),
            e => panic!("not not_served: {e:?}"),
        }
    }

    /// An unpinned quote now asks a real-time plan first and a delayed one
    /// last: TradeStation's, Robinhood's (ungated) and Schwab's, in linked
    /// order, before Alpaca's Basic, 15 minutes late.
    #[test]
    fn a_quote_now_asks_a_delayed_plan_last() {
        let mut set = held(&[
            taji_alpaca::provider(),
            taji_tradestation::provider(),
            taji_robinhood::provider(),
            taji_schwab::provider(),
        ]);
        set.grants = seated(
            alpaca(false),
            taji_schwab::provider(),
            &[(Equity, access(Access::Realtime))],
        );
        let quotes = ask(DataProduct::Quotes, None, AT);
        let order = ordered(&quotes, Equity, &Policy::default(), &set).expect("served");
        assert_eq!(
            order,
            [
                taji_tradestation::provider(),
                taji_robinhood::provider(),
                taji_schwab::provider(),
                taji_alpaca::provider()
            ]
        );
    }

    /// FMP's quote states no book and not how late it is, so it is asked after
    /// a venue's own on any plan, and before Yahoo's.
    #[test]
    fn a_quote_now_asks_fmp_after_every_venue_on_any_plan() {
        let mut set = held(&[
            taji_fmp::provider(),
            taji_yahoo::provider(),
            taji_alpaca::provider(),
        ]);
        set.grants = alpaca(false);
        let quotes = ask(DataProduct::Quotes, None, AT);
        assert_eq!(
            ordered(&quotes, Equity, &Policy::default(), &set),
            Ok(vec![
                taji_alpaca::provider(),
                taji_fmp::provider(),
                taji_yahoo::provider()
            ])
        );
        let lifted = Policy {
            prefer: Some(taji_fmp::provider()),
            ..Policy::default()
        };
        assert_eq!(
            ordered(&quotes, Equity, &lifted, &set).expect("served")[0],
            taji_fmp::provider()
        );
    }

    /// A quote history ask never names a provider of the now quote alone:
    /// Massive's crypto snapshot answers no span.
    #[test]
    fn a_quote_history_names_no_now_only_provider() {
        let set = held(&[taji_massive::provider(), taji_databento::provider()]);
        let pair = Get {
            from: Some(AT),
            ..Get::new(DataProduct::Quotes, vec![it("crypto:BTC/USD")], AT + 60)
        };
        assert!(
            !ordered(&pair, Crypto, &Policy::default(), &set)
                .unwrap_or_default()
                .contains(&taji_massive::provider())
        );
    }

    /// A quote now ask never names a provider of the history alone:
    /// Databento's has no snapshot.
    #[test]
    fn a_quote_now_names_no_history_only_provider() {
        let set = held(&[taji_massive::provider(), taji_databento::provider()]);
        let now = ask(DataProduct::Quotes, None, AT);
        assert_eq!(span(&now), Span::Now);
        assert_eq!(
            ordered(&now, Equity, &Policy::default(), &set),
            Ok(vec![taji_massive::provider()])
        );
    }

    /// A quote tail is read off history, not the now quote.
    #[test]
    fn a_quote_tail_is_history() {
        let tail = Get {
            limit: Some(1),
            ..ask(DataProduct::Quotes, None, AT)
        };
        assert_eq!(span(&tail), Span::History);
    }

    /// Alpaca stands after its equals: with TradeStation
    /// as real-time, every span of a pair asks TradeStation first.
    #[test]
    fn alpaca_stands_after_tradestation_among_equals() {
        let none = Policy::default();
        let set = held(&[taji_alpaca::provider(), taji_tradestation::provider()]);
        let pair = |product| Get::new(product, vec!["crypto:BTC/USD".parse().unwrap()], AT);
        assert_eq!(
            streamed(&pair(DataProduct::Bars), Crypto, &none, &set),
            Ok(vec![taji_tradestation::provider(), taji_alpaca::provider()])
        );
        assert_eq!(
            ordered(&span_bars("BTC/USD"), Crypto, &none, &set),
            Ok(vec![taji_tradestation::provider(), taji_alpaca::provider()])
        );
        assert_eq!(
            ordered(&pair(DataProduct::Quotes), Crypto, &none, &set),
            Ok(vec![taji_tradestation::provider(), taji_alpaca::provider()])
        );
    }

    /// TradeStation cannot trade crypto: its `instrument` facts come after
    /// every venue's, though it stands before Alpaca elsewhere.
    #[test]
    fn a_crypto_instrument_asks_tradestation_after_the_venues() {
        let pair = Get::new(
            DataProduct::Instrument,
            vec!["crypto:BTC/USD".parse().unwrap()],
            AT,
        );
        for linked in [
            [taji_alpaca::provider(), taji_tradestation::provider()],
            [taji_tradestation::provider(), taji_alpaca::provider()],
        ] {
            assert_eq!(
                ordered(&pair, Crypto, &Policy::default(), &held(&linked)),
                Ok(vec![taji_alpaca::provider(), taji_tradestation::provider()])
            );
        }
    }

    /// A market-data plan says nothing of contract facts: IBKR's unlearned, its
    /// `instrument` still comes before TradeStation's known one.
    #[test]
    fn an_unlearned_plan_keeps_the_reference_order() {
        let contract = Get::new(
            DataProduct::Instrument,
            vec!["future_option:ESZ26 C7600".parse().unwrap()],
            AT,
        );
        let mut set = held(&[taji_tradestation::provider(), taji_ibkr::provider()]);
        set.grants = seated(
            alpaca(true),
            taji_tradestation::provider(),
            &[(InstrumentClass::FutureOption, access(Access::Realtime))],
        );
        assert_eq!(
            ordered(
                &contract,
                InstrumentClass::FutureOption,
                &Policy::default(),
                &set
            ),
            Ok(vec![taji_ibkr::provider(), taji_tradestation::provider()]),
        );
    }

    /// TradeStation states a future option's multiplier and tick but no expiry
    /// or strike: IBKR's `instrument` comes first.
    #[test]
    fn a_future_option_instrument_asks_tradestation_after_ibkr() {
        let contract = Get::new(
            DataProduct::Instrument,
            vec!["future_option:ESZ26 C7600".parse().unwrap()],
            AT,
        );
        for linked in [
            [taji_ibkr::provider(), taji_tradestation::provider()],
            [taji_tradestation::provider(), taji_ibkr::provider()],
        ] {
            let mut set = held(&linked);
            set.grants = seated(
                alpaca(true),
                taji_ibkr::provider(),
                &[(InstrumentClass::FutureOption, access(Access::Realtime))],
            );
            assert_eq!(
                ordered(
                    &contract,
                    InstrumentClass::FutureOption,
                    &Policy::default(),
                    &set
                ),
                Ok(vec![taji_ibkr::provider(), taji_tradestation::provider()]),
                "{linked:?}"
            );
        }
    }

    /// The plan still wins: a delayed TradeStation stands after a real-time
    /// Alpaca.
    #[test]
    fn a_real_time_alpaca_leads_a_delayed_tradestation() {
        let none = Policy::default();
        let lagged = Policy {
            lagged: true,
            ..Policy::default()
        };
        let mut set = held(&[taji_tradestation::provider(), taji_alpaca::provider()]);
        let late = access(Access::Delayed { late_s: 900 });
        set.grants = seated(
            alpaca(true),
            taji_tradestation::provider(),
            &[(Crypto, late)],
        );
        let pair = |product| Get::new(product, vec!["crypto:BTC/USD".parse().unwrap()], AT);
        assert_eq!(
            streamed(&pair(DataProduct::Bars), Crypto, &lagged, &set),
            Ok(vec![taji_alpaca::provider(), taji_tradestation::provider()])
        );
        assert_eq!(
            ordered(&pair(DataProduct::Quotes), Crypto, &none, &set),
            Ok(vec![taji_alpaca::provider(), taji_tradestation::provider()])
        );
    }

    #[test]
    fn each_span_orders_one_linked_set() {
        let none = Policy::default();
        let mut set = held(&[
            taji_databento::provider(),
            taji_tradestation::provider(),
            taji_alpaca::provider(),
            taji_robinhood::provider(),
            taji_ibkr::provider(),
        ]);
        set.grants = seated(
            databento_plan(),
            taji_ibkr::provider(),
            &[(Equity, access(Access::Realtime))],
        );
        // Bars at an interval: free first, then place, then rate.
        assert_eq!(
            ordered(&span_bars("AAPL"), Equity, &none, &set),
            Ok(vec![
                taji_robinhood::provider(),
                taji_tradestation::provider(),
                taji_ibkr::provider(),
                taji_alpaca::provider(),
                taji_databento::provider()
            ])
        );
        // Any other span: metered last, else linked.
        let trades = ask(DataProduct::Trades, Some(AT), AT + 60);
        assert_eq!(
            ordered(&trades, Equity, &none, &set).map(|o| o.last().copied()),
            Ok(Some(taji_databento::provider()))
        );
        // A point: by place, IBKR then Alpaca last; Databento, history
        // alone, answers none.
        assert_eq!(
            ordered(&ask(DataProduct::Quotes, None, AT), Equity, &none, &set),
            Ok(vec![
                taji_tradestation::provider(),
                taji_robinhood::provider(),
                taji_ibkr::provider(),
                taji_alpaca::provider()
            ])
        );
        // Live: the stream rank, Databento on a plan first, then place.
        assert_eq!(
            streamed(&live(DataProduct::Bars, "AAPL"), Equity, &none, &set),
            Ok(vec![
                taji_databento::provider(),
                taji_tradestation::provider(),
                taji_robinhood::provider(),
                taji_ibkr::provider(),
                taji_alpaca::provider()
            ])
        );
    }

    /// IBKR's plan decides where it streams: delayed it ranks after every
    /// real-time streamer, streams quotes and no bars; unknown it still dials.
    #[test]
    fn ibkr_streams_as_its_plan_grants() {
        let none = Policy::default();
        let mut set = held(&[taji_ibkr::provider(), taji_tradestation::provider()]);
        let probed = BTreeMap::from([(Equity, Some(Access::Delayed { late_s: 900 }))]);
        let delayed = taji_ibkr::source::grants_of(&probed)[&Equity]
            .clone()
            .unwrap();
        set.grants = seated(alpaca(true), taji_ibkr::provider(), &[(Equity, delayed)]);
        assert_eq!(
            streamed(&live(DataProduct::Quotes, "AAPL"), Equity, &none, &set),
            Ok(vec![taji_tradestation::provider(), taji_ibkr::provider()])
        );
        assert_eq!(
            streamed(&live(DataProduct::Bars, "AAPL"), Equity, &none, &set),
            Ok(vec![taji_tradestation::provider()])
        );
        set.linked = vec![taji_ibkr::provider()];
        let refused = streamed(&live(DataProduct::Bars, "AAPL"), Equity, &none, &set).unwrap_err();
        assert_eq!(
            reasons(&refused),
            [(
                taji_ibkr::provider(),
                "your plan streams equity 15 min late, and no bars".to_string()
            )]
        );
        set.grants = alpaca(true);
        assert_eq!(
            streamed(&live(DataProduct::Bars, "AAPL"), Equity, &none, &set),
            Ok(vec![taji_ibkr::provider()]),
            "an unknown plan dials"
        );
    }

    /// IBKR serves no earnings: pinned it is `not_served`, unpinned it is
    /// passed over for the providers that do.
    #[test]
    fn ibkr_serves_no_earnings() {
        let set = held(&[taji_ibkr::provider(), taji_robinhood::provider()]);
        let g = ask(DataProduct::Earnings, Some(AT), AT + 86_400);
        let pinned = Policy {
            provider: Some(taji_ibkr::provider()),
            ..Policy::default()
        };
        let refused = ordered(&g, Equity, &pinned, &set).expect_err("ibkr serves no earnings");
        assert_eq!(reasons(&refused).len(), 1, "{refused:?}");
        assert!(matches!(refused, ReadError::NotServed { .. }));
        assert_eq!(
            ordered(&g, Equity, &Policy::default(), &set),
            Ok(vec![taji_robinhood::provider()])
        );
    }

    #[test]
    fn a_pin_is_served_not_linked_or_not_served() {
        let set = held(&[taji_alpaca::provider(), taji_tradestation::provider()]);
        let pin = |p| Policy {
            provider: Some(p),
            ..Policy::default()
        };
        assert_eq!(
            ordered(
                &span_bars("AAPL"),
                Equity,
                &pin(taji_tradestation::provider()),
                &set
            ),
            Ok(vec![taji_tradestation::provider()])
        );
        assert!(matches!(
            ordered(&span_bars("AAPL"), Equity, &pin(taji_schwab::provider()), &set),
            Err(ReadError::NotLinked {
                provider: p,
                ..
            }) if p == taji_schwab::provider()
        ));
        let refused = ordered(
            &span_bars("ESZ5"),
            Future,
            &pin(taji_alpaca::provider()),
            &set,
        )
        .unwrap_err();
        assert_eq!(
            reasons(&refused),
            [(
                taji_alpaca::provider(),
                "alpaca serves equity and option and crypto, not future".into()
            )]
        );
    }

    /// A series' candidates: the linked ones serving it in the walk's order,
    /// a linked one off the asked basis naming it, and every unlinked reader
    /// of the class's bars `not_linked`.
    #[test]
    fn candidates_rank_the_served_then_say_why_each_other_does_not() {
        let set = held(&[
            taji_alpaca::provider(),
            taji_tradestation::provider(),
            taji_databento::provider(),
        ]);
        let g = Get {
            adjustment: Some(Adjustment::SplitDividendSpinoff),
            ..span_bars("AAPL")
        };
        let said: Vec<(ProviderId, bool, Option<&str>)> = candidates(&g, Equity, &set)
            .iter()
            .map(|c| (c.provider, c.serves, c.reason))
            .collect();
        let ranked = order(&g, Span::History, Equity, &Policy::default(), &set).unwrap();
        assert_eq!(
            said[..ranked.len()].iter().map(|c| c.0).collect::<Vec<_>>(),
            ranked
        );
        assert!(said[..ranked.len()].iter().all(|c| c.1 && c.2.is_none()));
        assert!(said.contains(&(
            taji_databento::provider(),
            false,
            Some("split-dividend-spinoff")
        )));
        assert!(said.contains(&(taji_schwab::provider(), false, Some("not_linked"))));
        assert!(!said.iter().any(|c| c.0 == taji_edgar::provider()));
    }

    /// A read only a provider the vault holds back serves is `VaultLocked`,
    /// pinned or not; one a linked provider serves is that provider's.
    #[test]
    fn a_read_only_a_locked_provider_serves_says_the_vault_is_locked() {
        let set = Held {
            locked: vec![taji_alpaca::provider()],
            ..held(&[taji_yahoo::provider()])
        };
        let news = ask(DataProduct::Statistics, None, AT);
        let locked = |e: Result<Vec<ProviderId>, ReadError>| match e {
            Err(ReadError::VaultLocked { provider, reason }) => (provider, reason),
            e => panic!("not vault_locked: {e:?}"),
        };
        assert_eq!(
            locked(ordered(&news, Equity, &Policy::default(), &set)),
            (
                taji_alpaca::provider(),
                "alpaca: vault locked: unlock in Taji's window".into()
            )
        );
        let pinned = Policy {
            provider: Some(taji_alpaca::provider()),
            ..Policy::default()
        };
        assert_eq!(
            locked(ordered(&span_bars("AAPL"), Equity, &pinned, &set)).0,
            taji_alpaca::provider()
        );
        assert_eq!(
            ordered(&span_bars("AAPL"), Equity, &Policy::default(), &set),
            Ok(vec![taji_yahoo::provider()])
        );
        let unlocked = held(&[taji_yahoo::provider()]);
        assert!(matches!(
            ordered(&news, Equity, &Policy::default(), &unlocked),
            Err(ReadError::NotServed { .. })
        ));
    }

    /// An unpinned non-equity span is not refused on a basis, as a pin and a
    /// tail are not: only an equity has one.
    #[test]
    fn a_non_equity_span_is_not_refused_on_a_basis() {
        let span = Get {
            adjustment: Some(Adjustment::Raw),
            ..span_bars("ESZ5")
        };
        let tail = Get {
            from: None,
            ..span.clone()
        };
        let set = held(&[taji_ibkr::provider()]);
        let none = Policy::default();
        assert_eq!(
            ordered(&tail, Future, &none, &set),
            Ok(vec![taji_ibkr::provider()])
        );
        assert_eq!(
            ordered(&span, Future, &none, &set),
            Ok(vec![taji_ibkr::provider()])
        );
    }

    /// A provider stating no bar classes says it serves no bars.
    #[test]
    fn a_provider_with_no_bars_says_so() {
        let refused = ordered(
            &span_bars("AAPL"),
            Equity,
            &Policy::default(),
            &held(&[taji_tradovate::provider()]),
        )
        .unwrap_err();
        assert_eq!(
            reasons(&refused),
            [(
                taji_tradovate::provider(),
                "tradovate serves no bars".into()
            )]
        );
    }

    #[test]
    fn prefer_lifts_above_link_prefer_data() {
        let mut set = held(&[
            taji_alpaca::provider(),
            taji_tradestation::provider(),
            taji_robinhood::provider(),
        ]);
        set.preferred = vec![taji_alpaca::provider()];
        let lift = Policy {
            prefer: Some(taji_tradestation::provider()),
            ..Policy::default()
        };
        assert_eq!(
            ordered(&span_bars("AAPL"), Equity, &lift, &set),
            Ok(vec![
                taji_tradestation::provider(),
                taji_alpaca::provider(),
                taji_robinhood::provider()
            ])
        );
        assert_eq!(
            ordered(&span_bars("AAPL"), Equity, &Policy::default(), &set),
            Ok(vec![
                taji_alpaca::provider(),
                taji_robinhood::provider(),
                taji_tradestation::provider()
            ])
        );
    }

    /// The user's list outranks the build's live-first provider, live as in
    /// history; with no list that provider leads live.
    #[test]
    fn a_list_outranks_a_databento_plan_live_and_in_history() {
        let (tradestation, databento) = (taji_tradestation::provider(), taji_databento::provider());
        let mut set = held(&[tradestation, databento]);
        set.grants = databento_plan();
        let none = Policy::default();
        assert_eq!(
            streamed(&live(DataProduct::Bars, "AAPL"), Equity, &none, &set),
            Ok(vec![databento, tradestation]),
            "the build's order"
        );
        set.preferred = vec![tradestation];
        for got in [
            streamed(&live(DataProduct::Bars, "AAPL"), Equity, &none, &set),
            ordered(&span_bars("AAPL"), Equity, &none, &set),
        ] {
            assert_eq!(got, Ok(vec![tradestation, databento]));
        }
    }

    /// A product's list orders that product alone: news off one provider while
    /// equity bars stay on another. A class's list leads where no product list
    /// is, and follows one that is.
    #[test]
    fn a_product_list_leads_its_product_and_the_class_list_the_rest() {
        let (alpaca, massive, ibkr) = (
            taji_alpaca::provider(),
            taji_massive::provider(),
            taji_ibkr::provider(),
        );
        let dir = tempfile::tempdir().expect("a state dir");
        let first = |lists: serde_json::Value, g: &Get| {
            std::fs::write(dir.path().join(crate::hub::PREFER_FILE), lists.to_string())
                .expect("prefer.json");
            let set = Held {
                preferred: crate::hub::preferred(dir.path(), g.product, Equity),
                ..entitled_all(&[alpaca, massive, ibkr])
            };
            order(g, Span::History, Equity, &Policy::default(), &set).expect("an order")
        };
        let (news, bars) = (
            ask(DataProduct::News, Some(AT - 86_400), AT),
            span_bars("AAPL"),
        );
        let both = serde_json::json!({
            "products": { "news": [massive.wire()] },
            "data": { "equity": [alpaca.wire()] },
        });
        assert_eq!(first(both.clone(), &news)[..2], [massive, alpaca]);
        assert_eq!(first(both, &bars)[0], alpaca);
        let class = serde_json::json!({ "data": { "equity": [massive.wire()] } });
        assert_eq!(first(class.clone(), &news)[0], massive);
        assert_eq!(first(class, &bars)[0], massive);
        let unread = serde_json::json!({ "data": { "equity": "intelligent" } });
        assert_eq!(
            first(unread, &news),
            order(
                &news,
                Span::History,
                Equity,
                &Policy::default(),
                &entitled_all(&[alpaca, massive, ibkr])
            )
            .expect("an order"),
            "no list is the build's order"
        );
    }

    /// A listed provider this device cannot ask is named in `skipped` with
    /// why, one that does not read the product is not, and neither changes who
    /// answers.
    #[test]
    fn a_listed_provider_that_is_not_linked_is_said() {
        let (alpaca, massive, edgar) = (
            taji_alpaca::provider(),
            taji_massive::provider(),
            taji_edgar::provider(),
        );
        let set = Held {
            preferred: vec![massive, edgar],
            ..held(&[alpaca])
        };
        let none = Policy::default();
        let (served, skipped) =
            judge(&span_bars("AAPL"), Span::History, Equity, &none, &set).expect("served");
        assert_eq!(served, [alpaca]);
        assert_eq!(
            skipped,
            [(massive, "massive is not linked; run taji-link".to_string())]
        );
    }

    #[test]
    fn basic_alpaca_quotes_rank_after_a_realtime_streamer() {
        let mut set = held(&[taji_alpaca::provider(), taji_tradestation::provider()]);
        set.grants = alpaca(false);
        for policy in [
            Policy::default(),
            Policy {
                lagged: true,
                ..Policy::default()
            },
        ] {
            assert_eq!(
                streamed(&live(DataProduct::Quotes, "AAPL"), Equity, &policy, &set),
                Ok(vec![taji_tradestation::provider(), taji_alpaca::provider()])
            );
        }
        // On `atp` it is TradeStation's equal and stands after it.
        set.grants = alpaca(true);
        assert_eq!(
            streamed(
                &live(DataProduct::Quotes, "AAPL"),
                Equity,
                &Policy::default(),
                &set
            ),
            Ok(vec![taji_tradestation::provider(), taji_alpaca::provider()])
        );
    }

    #[test]
    fn basic_alpaca_crypto_bars_stream_without_lagged() {
        let mut set = held(&[taji_alpaca::provider()]);
        set.grants = alpaca(false);
        assert_eq!(
            streamed(
                &live(DataProduct::Bars, "BTC/USD"),
                InstrumentClass::Crypto,
                &Policy::default(),
                &set
            ),
            Ok(vec![taji_alpaca::provider()])
        );
    }

    #[test]
    fn alpaca_off_atp_streams_bars_only_lagged() {
        let mut set = held(&[taji_alpaca::provider()]);
        set.grants = alpaca(false);
        let refused = streamed(
            &live(DataProduct::Bars, "AAPL"),
            Equity,
            &Policy::default(),
            &set,
        )
        .unwrap_err();
        assert_eq!(
            reasons(&refused),
            [(
                taji_alpaca::provider(),
                "your plan streams equity bars 15 min late; pass lagged".to_string()
            )]
        );
        let lagged = Policy {
            lagged: true,
            ..Policy::default()
        };
        assert_eq!(
            streamed(&live(DataProduct::Bars, "AAPL"), Equity, &lagged, &set),
            Ok(vec![taji_alpaca::provider()])
        );
    }

    /// Before its plan probe lands, Massive's history is asked last, not
    /// refused; a refused class is skipped in the plan's words.
    #[test]
    fn an_unprobed_massive_routes_history_last() {
        let none = Policy::default();
        assert_eq!(
            ordered(
                &span_bars("AAPL"),
                Equity,
                &none,
                &held(&[taji_massive::provider(), taji_alpaca::provider()])
            ),
            Ok(vec![taji_alpaca::provider(), taji_massive::provider()])
        );
        let mut set = held(&[taji_massive::provider()]);
        assert_eq!(
            ordered(&span_bars("AAPL"), Equity, &none, &set),
            Ok(vec![taji_massive::provider()])
        );
        set.grants = granted(&[(Equity, access(Access::Refused))]);
        assert_eq!(
            reasons(&ordered(&span_bars("AAPL"), Equity, &none, &set).unwrap_err()),
            [(
                taji_massive::provider(),
                "your plan refuses equity bars".to_string()
            )]
        );
    }

    /// Behaviour change: Basic's two years narrow Massive's 2003 row, so an
    /// equity daily span in 2023 read in 2026 skips it in the plan's words.
    #[test]
    fn a_basic_plan_skips_massive_before_its_two_years() {
        const JUN_1_2023: i64 = 1_685_577_600;
        let mut set = held(&[taji_massive::provider(), taji_alpaca::provider()]);
        set.now = 1_793_000_000;
        set.grants = granted(&[(
            Equity,
            ClassGrant {
                depth: Some(Depth::Rolling(730)),
                ..access(Access::History)
            },
        )]);
        let g = bars_from("AAPL", Timeframe::Daily, JUN_1_2023);
        let (order, skipped) = judge(&g, Span::History, Equity, &Policy::default(), &set).unwrap();
        assert_eq!(order, [taji_alpaca::provider()]);
        assert_eq!(
            skipped,
            [(
                taji_massive::provider(),
                "massive serves daily bars for the last 730 days on your plan".to_string()
            )]
        );
        let inside = bars_from("AAPL", Timeframe::Daily, set.now - 365 * 86_400);
        assert_eq!(
            ordered(&inside, Equity, &Policy::default(), &set),
            Ok(vec![taji_massive::provider(), taji_alpaca::provider()])
        );
    }

    #[test]
    fn a_not_served_never_carries_an_empty_reason() {
        let refused = not_served(
            DataProduct::News,
            Some(Equity),
            vec![(taji_alpaca::provider(), " ".into())],
        );
        assert_eq!(
            reasons(&refused),
            [(taji_alpaca::provider(), "serves no equity news".to_string())]
        );
        assert!(
            matches!(&refused, ReadError::NotServed { reason, .. } if reason == "alpaca: serves no equity news")
        );
    }

    #[test]
    fn not_served_joins_each_reason() {
        let refused = ordered(
            &ask(DataProduct::Quotes, None, AT),
            Forex,
            &Policy::default(),
            &held(&[taji_alpaca::provider(), taji_tradestation::provider()]),
        )
        .unwrap_err();
        assert!(
            matches!(
                &refused,
                ReadError::NotServed { reason, .. }
                    if reason == "alpaca: reads no forex quotes; tradestation: reads no forex quotes"
            ),
            "{refused:?}"
        );
    }

    /// A kind neither serves, asked with Schwab and Robinhood linked, is
    /// `not_served` naming both; a pin names its own; Robinhood walks `float`.
    #[test]
    fn a_fundamentals_kind_walks_past_the_providers_that_serve_none() {
        let kind = |word: &str| Get {
            words: [("kind".to_string(), word.to_string())].into(),
            ..ask(DataProduct::Fundamentals, None, AT)
        };
        let linked = held(&[taji_schwab::provider(), taji_robinhood::provider()]);
        let refused = ordered(&kind("balance"), Equity, &Policy::default(), &linked).unwrap_err();
        assert_eq!(
            reasons(&refused),
            [
                (
                    taji_schwab::provider(),
                    "reads no equity fundamentals".to_string()
                ),
                (
                    taji_robinhood::provider(),
                    "serves no balance fundamentals".to_string()
                ),
            ]
        );
        let pinned = Policy {
            provider: Some(taji_schwab::provider()),
            ..Policy::default()
        };
        assert!(matches!(
            ordered(&kind("balance"), Equity, &pinned, &linked).unwrap_err(),
            ReadError::NotServed { .. }
        ));
        assert_eq!(
            ordered(&kind("float"), Equity, &Policy::default(), &linked),
            Ok(vec![taji_robinhood::provider()])
        );
    }

    /// EDGAR is first for the three statements, Massive second, and a kind
    /// EDGAR serves none of walks on to Massive; a pin to EDGAR refuses it.
    #[test]
    fn edgar_ranks_first_for_statements_and_serves_no_other_kind() {
        let kind = |word: &str| Get {
            words: [("kind".to_string(), word.to_string())].into(),
            ..ask(DataProduct::Fundamentals, None, AT)
        };
        let linked = held(&[
            taji_massive::provider(),
            taji_edgar::provider(),
            taji_robinhood::provider(),
        ]);
        assert_eq!(
            ordered(&kind("income"), Equity, &Policy::default(), &linked),
            Ok(vec![
                taji_edgar::provider(),
                taji_massive::provider(),
                taji_robinhood::provider()
            ])
        );
        for word in ["balance", "cash_flow"] {
            assert_eq!(
                ordered(&kind(word), Equity, &Policy::default(), &linked),
                Ok(vec![taji_edgar::provider(), taji_massive::provider()]),
                "{word}"
            );
        }
        assert_eq!(
            ordered(&kind("short_interest"), Equity, &Policy::default(), &linked),
            Ok(vec![taji_massive::provider()])
        );
        let pinned = Policy {
            provider: Some(taji_edgar::provider()),
            ..Policy::default()
        };
        assert!(matches!(
            ordered(&kind("short_interest"), Equity, &pinned, &linked).unwrap_err(),
            ReadError::NotServed { .. }
        ));
        assert!(!products::now_only(
            taji_edgar::provider(),
            Some(Equity),
            DataProduct::Fundamentals
        ));
    }

    /// A session refusal's why does not name the provider its reason already
    /// prefixes.
    #[test]
    fn a_session_refusal_names_its_provider_once() {
        let g = Get {
            session: Some(EquitySession::H24),
            ..span_bars("AAPL")
        };
        let refused = ordered(
            &g,
            Equity,
            &Policy::default(),
            &held(&[taji_schwab::provider()]),
        )
        .unwrap_err();
        assert!(
            matches!(
                &refused,
                ReadError::NotServed { reason, .. }
                    if reason == "schwab: does not serve 24h session bars"
            ),
            "{refused:?}"
        );
    }

    /// A live ask of several symbols takes a slot per new one: one more than
    /// Robinhood has left passes it over; joining held ones is free.
    #[test]
    fn a_capped_stream_counts_each_new_symbol_of_an_ask() {
        let cap = taji_robinhood::mcp::MAX_QUOTE_HOLDS;
        let held_symbols: BTreeSet<String> = (0..cap - 1).map(|i| format!("H{i}")).collect();
        let held = Held {
            streaming: HashMap::from([(taji_robinhood::provider(), held_symbols)]),
            ..held(&[taji_robinhood::provider(), taji_tradestation::provider()])
        };
        let asked = |symbols: &[&str]| Get {
            symbols: symbols
                .iter()
                .filter_map(|s| crate::hub::untyped_item(s))
                .collect(),
            ..live(DataProduct::Quotes, "")
        };
        let order = |symbols: &[&str]| streamed(&asked(symbols), Equity, &Policy::default(), &held);
        assert_eq!(
            order(&["NEW1"]),
            Ok(vec![
                taji_tradestation::provider(),
                taji_robinhood::provider()
            ])
        );
        assert_eq!(
            order(&["NEW1", "NEW2"]),
            Ok(vec![taji_tradestation::provider()])
        );
        assert_eq!(
            order(&["H0", "NEW1"]),
            Ok(vec![
                taji_tradestation::provider(),
                taji_robinhood::provider()
            ])
        );
        let full = Held {
            linked: vec![taji_robinhood::provider()],
            ..held.clone()
        };
        assert_eq!(
            reasons(
                &streamed(&asked(&["NEW1", "NEW2"]), Equity, &Policy::default(), &full)
                    .unwrap_err()
            ),
            [(
                taji_robinhood::provider(),
                format!("streams {cap} symbols at once, {} in use", cap - 1)
            )]
        );
    }

    /// A class's own cap is spent apart from its product's: a second future
    /// bars symbol passes a cap of one over, a second equity one takes a slot of 75.
    #[test]
    fn a_class_capacity_overrides_the_products() {
        static FACTS: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
            id: "class-capped",
            reads: &[
                (Equity, DataProduct::Bars, Span::Live),
                (Future, DataProduct::Bars, Span::Live),
            ],
            capacity: &[(DataProduct::Bars, 75)],
            class_capacity: &[(Future, DataProduct::Bars, 1)],
            ..taji_plugin::vendor::Facts::NONE
        };
        crate::hub::plugin::admit(&[&FACTS]).expect("admitted");
        let capped = ProviderId::register(FACTS.id).expect("an id");
        let next = taji_tradestation::provider();
        let subject = |symbol: &str| symbol.parse::<Subject>().expect(symbol);
        let holding = |symbol: &str| Held {
            streaming: HashMap::from([(capped, BTreeSet::from([subject(symbol).key()]))]),
            ..held(&[capped, next])
        };
        let order = |symbol: &str, class, held: &Held| {
            let g = Get {
                symbols: vec![subject(symbol)],
                ..live(DataProduct::Bars, "")
            };
            streamed(&g, class, &Policy::default(), held).expect("served")
        };
        assert!(!order("future:ESH27", Future, &holding("future:ESZ26")).contains(&capped));
        assert!(order("equity:MSFT", Equity, &holding("equity:AAPL")).contains(&capped));
        assert!(order("future:ESZ26", Future, &holding("future:ESZ26")).contains(&capped));
    }

    /// A tick stream ranks as bars do, not in linked order.
    #[test]
    fn a_tick_stream_ranks_by_stream_rank() {
        let lagged = Policy {
            lagged: true,
            ..Policy::default()
        };
        assert_eq!(
            streamed(
                &live(DataProduct::Quotes, "AAPL"),
                Equity,
                &lagged,
                &held(&[taji_alpaca::provider(), taji_tradestation::provider()])
            ),
            Ok(vec![taji_tradestation::provider(), taji_alpaca::provider()])
        );
    }

    /// Robinhood's polled book streams only where no streamed book serves.
    #[test]
    fn a_polled_book_streams_after_every_streamed_one() {
        assert_eq!(
            streamed(
                &live(DataProduct::Depth, "AAPL"),
                Equity,
                &Policy::default(),
                &held(&[taji_robinhood::provider(), taji_ibkr::provider()])
            ),
            Ok(vec![taji_ibkr::provider(), taji_robinhood::provider()])
        );
    }

    /// Yahoo streams last, behind a delayed Alpaca too.
    #[test]
    fn yahoo_streams_after_every_linked_provider() {
        let lagged = Policy {
            lagged: true,
            ..Policy::default()
        };
        let quotes = live(DataProduct::Quotes, "AAPL");
        let mut set = held(&[
            taji_yahoo::provider(),
            taji_tradestation::provider(),
            taji_alpaca::provider(),
        ]);
        set.grants = alpaca(false);
        assert_eq!(
            streamed(&quotes, Equity, &lagged, &set),
            Ok(vec![
                taji_tradestation::provider(),
                taji_alpaca::provider(),
                taji_yahoo::provider()
            ])
        );
        assert_eq!(
            streamed(&quotes, Equity, &lagged, &held(&[taji_yahoo::provider()])),
            Ok(vec![taji_yahoo::provider()])
        );
    }

    /// A delayed Massive socket takes no bars, so a lagged bars stream opens
    /// on Alpaca's delayed feed instead.
    #[test]
    fn a_lagged_bars_stream_passes_over_delayed_massive() {
        let mut set = held(&[taji_massive::provider(), taji_alpaca::provider()]);
        set.grants = seated(
            alpaca(false),
            taji_massive::provider(),
            &[(Equity, delayed())],
        );
        let lagged = Policy {
            lagged: true,
            ..Policy::default()
        };
        let (order, skipped) = judge(
            &live(DataProduct::Bars, "AAPL"),
            Span::Live,
            Equity,
            &lagged,
            &set,
        )
        .expect("an order");
        assert_eq!(order, [taji_alpaca::provider()]);
        assert_eq!(
            skipped,
            [(
                taji_massive::provider(),
                "your plan streams equity 15 min late, and no bars".to_string()
            )]
        );
    }

    /// Behaviour change: delayed Massive quotes and trades stream without
    /// `lagged`, ranked after every known streamer; its bars still refuse.
    #[test]
    fn a_delayed_massive_tick_stream_is_admitted_last() {
        let mut set = held(&[taji_massive::provider(), taji_tradestation::provider()]);
        set.grants = granted(&[(Equity, delayed())]);
        let lagged = Policy {
            lagged: true,
            ..Policy::default()
        };
        for product in [DataProduct::Trades, DataProduct::Quotes] {
            let ticks = live(product, "AAPL");
            for policy in [&lagged, &Policy::default()] {
                assert_eq!(
                    streamed(&ticks, Equity, policy, &set),
                    Ok(vec![
                        taji_tradestation::provider(),
                        taji_massive::provider()
                    ]),
                    "{product:?}"
                );
            }
        }
        let bars = judge(
            &live(DataProduct::Bars, "AAPL"),
            Span::Live,
            Equity,
            &lagged,
            &set,
        );
        assert_eq!(
            bars.map(|(_, skipped)| skipped),
            Ok(vec![(
                taji_massive::provider(),
                "your plan streams equity 15 min late, and no bars".to_string()
            )]),
        );
    }

    /// Behaviour change 3: a future's span bars rank among the providers
    /// that offer them; no TradeStation-then-Databento overrule.
    #[test]
    fn a_futures_span_ranks_among_its_providers() {
        let mut set = held(&[
            taji_alpaca::provider(),
            taji_databento::provider(),
            taji_tradestation::provider(),
        ]);
        let none = Policy::default();
        assert_eq!(
            ordered(&span_bars("NQH25"), Future, &none, &set),
            Ok(vec![
                taji_tradestation::provider(),
                taji_databento::provider()
            ])
        );
        set.preferred = vec![taji_databento::provider()];
        assert_eq!(
            ordered(&span_bars("NQH25"), Future, &none, &set),
            Ok(vec![
                taji_databento::provider(),
                taji_tradestation::provider()
            ])
        );
    }

    /// A future's bars stream from every provider that reads them, in stream
    /// rank, never TradeStation alone.
    #[test]
    fn a_futures_bars_stream_from_every_provider_that_reads_them() {
        let mut set = held(&[
            taji_ibkr::provider(),
            taji_massive::provider(),
            taji_schwab::provider(),
            taji_tradestation::provider(),
        ]);
        let realtime = [(Future, access(Access::Realtime))];
        for p in [
            taji_ibkr::provider(),
            taji_massive::provider(),
            taji_schwab::provider(),
            taji_tradestation::provider(),
        ] {
            set.grants = seated(set.grants, p, &realtime);
        }
        assert_eq!(
            streamed(
                &live(DataProduct::Bars, "NQH25"),
                Future,
                &Policy::default(),
                &set
            ),
            Ok(vec![
                taji_massive::provider(),
                taji_tradestation::provider(),
                taji_ibkr::provider(),
                taji_schwab::provider()
            ])
        );
    }

    /// A provider reading none of the class says so, never its (empty) bases.
    #[test]
    fn a_provider_reading_no_bars_says_so_before_any_basis() {
        let ask = Get {
            from: None,
            to: AT,
            limit: Some(5),
            adjustment: Some(Adjustment::SplitSpinoff),
            ..span_bars("AAPL")
        };
        let refused = ordered(
            &ask,
            Equity,
            &Policy::default(),
            &held(&[taji_tradovate::provider()]),
        )
        .expect_err("tradovate reads no bars");
        assert_eq!(
            reasons(&refused),
            [(
                taji_tradovate::provider(),
                "reads no equity bars".to_string()
            )]
        );
    }

    /// `p` linked, Massive's plan serving `class` history.
    fn entitled(p: ProviderId, class: InstrumentClass) -> Held {
        let mut set = held(&[p]);
        set.grants = granted(&[(class, access(Access::History))]);
        set
    }

    /// A past `at` is refused at judgement only on a read-through product a
    /// now-only provider serves (Robinhood's book, a search): nothing of it
    /// is stored. Every other product is judged as now; its store answers or
    /// refuses when served.
    #[test]
    fn only_a_read_through_product_refuses_a_past_at_at_judgement() {
        use DataProduct::{
            CorporateActions, Depth, Details, Fundamentals, Instrument, Screener, Search, Status,
        };
        let cells: &[(ProviderId, InstrumentClass, &[DataProduct])] = &[
            (
                taji_alpaca::provider(),
                Equity,
                &[Instrument, Search, Details, Screener],
            ),
            (
                taji_ibkr::provider(),
                Equity,
                &[
                    Instrument,
                    Search,
                    Details,
                    Screener,
                    CorporateActions,
                    Status,
                ],
            ),
            (taji_massive::provider(), Future, &[Status]),
            (
                taji_massive::provider(),
                Equity,
                &[Search, Details, Screener],
            ),
            (taji_robinhood::provider(), Equity, &[Depth]),
            (
                taji_schwab::provider(),
                Equity,
                &[Instrument, Search, Details, Screener, CorporateActions],
            ),
            (
                taji_tradestation::provider(),
                Equity,
                &[Instrument, Search, Details],
            ),
            (
                taji_tradovate::provider(),
                Future,
                &[Instrument, Search, Details],
            ),
            (
                taji_robinhood::provider(),
                Equity,
                &[
                    Instrument,
                    Search,
                    Details,
                    Fundamentals,
                    Screener,
                    CorporateActions,
                ],
            ),
        ];
        for &(p, class, products) in cells {
            let set = entitled(p, class);
            let pinned = Policy {
                provider: Some(p),
                ..Policy::default()
            };
            for &product in products {
                assert!(
                    products::now_only(p, Some(class), product),
                    "{p:?} {product:?}"
                );
                let at = BTreeMap::from([("to".to_string(), AT.to_string())]);
                let past = Get {
                    words: at,
                    ..ask(product, None, AT)
                };
                let why = products::now_only_why(product, p, AT);
                let judged = ordered(&past, class, &pinned, &set);
                if products::through(product) {
                    let refused = judged.unwrap_err();
                    assert_eq!(reasons(&refused), [(p, why)], "{p:?} {product:?}");
                } else {
                    assert!(
                        judged
                            .as_ref()
                            .err()
                            .is_none_or(|e| !reasons(e).iter().any(|(_, r)| *r == why)),
                        "{p:?} {product:?}: {judged:?}"
                    );
                }
            }
        }
    }

    /// News and corporate actions over a past span are history on
    /// Alpaca; IBKR's next dividend is now alone, judged as any ask is: its
    /// store answers or refuses when served (`products::serve_now`).
    #[test]
    fn a_past_span_is_history_on_alpaca_and_now_only_on_ibkr_dividends() {
        let past = (Some(AT - 86_400), AT);
        for product in [DataProduct::News, DataProduct::CorporateActions] {
            assert!(!products::now_only(
                taji_alpaca::provider(),
                Some(Equity),
                product
            ));
            let pinned = Policy {
                provider: Some(taji_alpaca::provider()),
                ..Policy::default()
            };
            assert!(
                ordered(
                    &ask(product, past.0, past.1),
                    Equity,
                    &pinned,
                    &held(&[taji_alpaca::provider()])
                )
                .is_ok(),
                "{product:?}"
            );
        }
        let pinned = Policy {
            provider: Some(taji_ibkr::provider()),
            ..Policy::default()
        };
        assert!(products::now_only(
            taji_ibkr::provider(),
            Some(Equity),
            DataProduct::CorporateActions
        ));
        assert_eq!(
            ordered(
                &ask(DataProduct::CorporateActions, past.0, past.1),
                Equity,
                &pinned,
                &held(&[taji_ibkr::provider()]),
            )
            .ok(),
            Some(vec![taji_ibkr::provider()])
        );
    }

    /// News without symbols is the market's feed: Alpaca then Massive, IBKR
    /// passed over; corporate actions ask Massive, Alpaca, then IBKR.
    #[test]
    fn reference_reads_ask_in_the_designs_order() {
        let mut feed = ask(DataProduct::News, Some(AT - 86_400), AT);
        feed.symbols.clear();
        let (served, skipped) = judge(
            &feed,
            Span::History,
            Equity,
            &Policy::default(),
            &entitled_all(&[
                taji_ibkr::provider(),
                taji_massive::provider(),
                taji_alpaca::provider(),
            ]),
        )
        .unwrap();
        assert_eq!(served, [taji_alpaca::provider(), taji_massive::provider()]);
        assert_eq!(
            skipped,
            [(
                taji_ibkr::provider(),
                "reads no market-wide news".to_string()
            )]
        );
        let actions = ask(
            DataProduct::CorporateActions,
            Some(AT - 86_400),
            AT + 86_400,
        );
        let set = entitled_all(&[
            taji_ibkr::provider(),
            taji_alpaca::provider(),
            taji_massive::provider(),
        ]);
        let (served, _) = judge(&actions, Span::History, Equity, &Policy::default(), &set).unwrap();
        assert_eq!(
            served,
            [
                taji_massive::provider(),
                taji_alpaca::provider(),
                taji_ibkr::provider()
            ]
        );
    }

    /// Without symbols, `news` is Alpaca's and Massive's and `earnings` is
    /// Robinhood's: any other provider is passed over with the product named.
    #[test]
    fn market_wide_reads_route_by_source() {
        let set = entitled_all(&[
            taji_alpaca::provider(),
            taji_massive::provider(),
            taji_robinhood::provider(),
        ]);
        let market = |product| {
            let mut g = ask(product, Some(AT - 86_400), AT);
            g.symbols.clear();
            judge(&g, Span::History, Equity, &Policy::default(), &set).unwrap()
        };
        let (served, skipped) = market(DataProduct::Earnings);
        assert_eq!(served, [taji_robinhood::provider()]);
        assert!(
            skipped.contains(&(
                taji_alpaca::provider(),
                "reads no market-wide earnings".to_string()
            )),
            "{skipped:?}"
        );
        let (served, skipped) = market(DataProduct::News);
        assert_eq!(served, [taji_alpaca::provider(), taji_massive::provider()]);
        assert_eq!(
            skipped,
            [(
                taji_robinhood::provider(),
                "reads no market-wide news".to_string()
            )]
        );
        // EDGAR and Yahoo link last (`entitlements/link.rs` `KEYLESS`).
        let set = entitled_all(&[
            taji_massive::provider(),
            taji_robinhood::provider(),
            taji_yahoo::provider(),
        ]);
        let market = |product| {
            let mut g = ask(product, Some(AT - 86_400), AT);
            g.symbols.clear();
            judge(&g, Span::History, Equity, &Policy::default(), &set).unwrap()
        };
        assert_eq!(
            market(DataProduct::Earnings).0,
            [taji_robinhood::provider(), taji_yahoo::provider()]
        );
        let (served, skipped) = market(DataProduct::CorporateActions);
        assert_eq!(served, [taji_yahoo::provider()]);
        assert!(
            skipped.contains(&(
                taji_massive::provider(),
                "reads no market-wide corporate_actions".to_string()
            )),
            "{skipped:?}"
        );
    }

    /// `ipos` is class-less: Massive's then Yahoo's, whatever the linked order.
    #[test]
    fn ipos_route_massive_then_yahoo() {
        let set = entitled_all(&[
            taji_yahoo::provider(),
            taji_massive::provider(),
            taji_alpaca::provider(),
        ]);
        let mut g = ask(DataProduct::Ipos, Some(AT - 86_400), AT);
        g.symbols.clear();
        let (served, _) = judge(&g, Span::History, Equity, &Policy::default(), &set).unwrap();
        assert_eq!(served, [taji_massive::provider(), taji_yahoo::provider()]);
    }

    /// Yahoo, linked first, answers after Massive on every product both
    /// answer, on a real-time, an unknown or a delayed plan.
    #[test]
    fn yahoo_ranks_after_massive_for_every_product_both_answer() {
        use DataProduct::{Chains, Earnings, News, Quotes, Search};
        use InstrumentClass::Option;
        let day = Some(AT - 86_400);
        let cases = [
            (News, Equity, day),
            (Quotes, Equity, None),
            (Quotes, Option, None),
            (Earnings, Equity, day),
            (Search, Equity, None),
            (Chains, Option, None),
        ];
        let plans = [Access::Realtime, Access::Delayed { late_s: 900 }];
        for (product, class, from) in cases {
            let symbol = if class == Option {
                "option:AAPL261030C00200000"
            } else {
                "equity:AAPL"
            };
            let words = if product == Search {
                BTreeMap::from([("search".to_string(), "apple".to_string())])
            } else {
                BTreeMap::new()
            };
            let g = Get {
                from,
                words,
                ..Get::new(product, vec![symbol.parse().unwrap()], AT)
            };
            let mut set = held(&[taji_yahoo::provider(), taji_massive::provider()]);
            assert_eq!(
                ordered(&g, class, &Policy::default(), &set),
                Ok(vec![taji_massive::provider(), taji_yahoo::provider()]),
                "{product:?} {class:?}"
            );
            for plan in plans {
                set.grants = granted(&[(class, access(plan))]);
                assert_eq!(
                    ordered(&g, class, &Policy::default(), &set),
                    Ok(vec![taji_massive::provider(), taji_yahoo::provider()]),
                    "{product:?} {class:?} {plan:?}"
                );
            }
        }
    }

    /// A bars ask of `symbol` at `timeframe` from `from`, an hour long.
    fn bars_from(symbol: &str, timeframe: Timeframe, from: i64) -> Get {
        Get {
            timeframe: Some(timeframe),
            from: Some(from),
            ..Get::new(
                DataProduct::Bars,
                crate::hub::untyped_item(symbol).into_iter().collect(),
                from + 3_600,
            )
        }
    }

    /// Robinhood's minute bars are real for 41 days: an older span skips it
    /// whole, in the window's words, and the walk moves on.
    #[test]
    fn a_span_before_a_rolling_window_skips_the_provider() {
        let set = held(&[taji_robinhood::provider(), taji_alpaca::provider()]);
        let g = bars_from("AAPL", Timeframe::OneMinute, set.now - 60 * 86_400);
        let none = Policy::default();
        assert_eq!(
            ordered(&g, Equity, &none, &set),
            Ok(vec![taji_alpaca::provider()])
        );
        let alone = held(&[taji_robinhood::provider()]);
        assert_eq!(
            reasons(&ordered(&g, Equity, &none, &alone).unwrap_err()),
            [(
                taji_robinhood::provider(),
                "robinhood-agentic serves 1-minute bars for the last 41 days".into()
            )]
        );
        let inside = bars_from("AAPL", Timeframe::OneMinute, set.now - 30 * 86_400);
        assert_eq!(
            ordered(&inside, Equity, &none, &alone),
            Ok(vec![taji_robinhood::provider()])
        );
    }

    /// `GLBX.MDP3` starts 2010-06-06: an ES minute span in 2015 is Databento's.
    #[test]
    fn databento_serves_future_minutes_from_its_dataset_start() {
        const JUN_1_2015: i64 = 1_433_116_800;
        let set = held(&[taji_databento::provider()]);
        let g = bars_from("ESZ5", Timeframe::OneMinute, JUN_1_2015);
        assert_eq!(
            ordered(&g, Future, &Policy::default(), &set),
            Ok(vec![taji_databento::provider()])
        );
    }

    /// Alpaca's option daily bars start 2024-01-01.
    #[test]
    fn alpaca_option_daily_before_2024_skips_alpaca() {
        const JUN_1_2023: i64 = 1_685_577_600;
        let set = held(&[taji_alpaca::provider()]);
        let g = bars_from("SPY240119C00470000", Timeframe::Daily, JUN_1_2023);
        let refused = ordered(&g, InstrumentClass::Option, &Policy::default(), &set).unwrap_err();
        assert_eq!(
            reasons(&refused),
            [(
                taji_alpaca::provider(),
                "alpaca has no daily bars before 2024-01-01".into()
            )]
        );
    }

    /// `linked`, Massive's plan serving equity history.
    fn entitled_all(linked: &[ProviderId]) -> Held {
        let mut set = held(linked);
        set.grants = granted(&[(Equity, access(Access::History))]);
        set
    }

    /// Yahoo's place in every read it serves, each of its hotlists and its
    /// market-wide and class-less reads among them, is the order rule's
    /// alone: linked first or last among every provider, each on a real-time
    /// plan, every read ranks alike.
    #[test]
    fn yahoo_ranks_alike_linked_first_or_last() {
        use InstrumentClass::{Index, Option};
        let _table = crate::hub::plugin::TABLE.blocking_read();
        let classes = [Equity, Index, Future, Crypto, Forex, Option];
        let mut grants = alpaca(true);
        for p in [
            taji_massive::provider(),
            taji_ibkr::provider(),
            taji_databento::provider(),
            taji_schwab::provider(),
        ] {
            let all: Vec<_> = classes
                .iter()
                .map(|c| (*c, access(Access::Realtime)))
                .collect();
            grants = seated(grants, p, &all);
        }
        let others = (capped().into_iter())
            .map(|(p, _)| p)
            .filter(|p| *p != taji_yahoo::provider());
        let last: Vec<ProviderId> = others.chain([taji_yahoo::provider()]).collect();
        let first: Vec<ProviderId> = [taji_yahoo::provider()]
            .into_iter()
            .chain(last[..last.len() - 1].iter().copied())
            .collect();
        let symbol = |class| match class {
            Equity => "equity:AAPL",
            Index => "index:$SPX",
            Future => "future:ESZ26",
            Crypto => "crypto:BTC/USD",
            Forex => "forex:EUR/USD",
            _ => "option:AAPL261030C00200000",
        };
        let mut cases: Vec<(InstrumentClass, Span, Get)> = Vec::new();
        for &(class, product, span) in products::reads(taji_yahoo::provider()) {
            let mut g = Get::new(product, vec![symbol(class).parse().unwrap()], AT);
            match (product, span) {
                (DataProduct::Bars, _) => {
                    g.timeframe = Some(Timeframe::OneMinute);
                    g.from = Some(AT - 3_600);
                }
                (DataProduct::Search, _) => {
                    g.words.insert("search".into(), "apple".into());
                }
                // Yahoo holds no past chain.
                (DataProduct::Chains, _) => {}
                (_, Span::History)
                    if !products::now_only(taji_yahoo::provider(), Some(class), product) =>
                {
                    g.from = Some(AT - 86_400);
                }
                _ => {}
            }
            cases.push((class, span, g));
        }
        let hotlists = products::HOTLISTS.iter();
        for list in hotlists.filter(|list| {
            products::hotlist(taji_yahoo::provider(), list, products::EVERY_US).is_some()
        }) {
            let mut g = Get::new(DataProduct::Screener, Vec::new(), AT);
            g.words.insert("list".into(), (*list).to_string());
            cases.push((Equity, Span::History, g));
        }
        for product in [
            DataProduct::Earnings,
            DataProduct::CorporateActions,
            DataProduct::Ipos,
        ] {
            let mut g = ask(product, Some(AT - 86_400), AT);
            g.symbols.clear();
            cases.push((Equity, Span::History, g));
        }
        for (class, span, g) in cases {
            let at = |linked: &[ProviderId]| {
                let set = Held {
                    grants: grants.clone(),
                    ..held(linked)
                };
                order(&g, span, class, &Policy::default(), &set)
            };
            let (yahoo_first, yahoo_last) = (at(&first), at(&last));
            let case = format!("{class:?} {:?} {span:?}", g.product);
            assert!(
                yahoo_last
                    .as_ref()
                    .is_ok_and(|order| order.contains(&taji_yahoo::provider())),
                "{case}: {yahoo_last:?}"
            );
            assert_eq!(yahoo_first, yahoo_last, "{case}");
        }
    }

    /// Estimates of one `period` are read from whoever reads estimates, Yahoo
    /// alone among them: a provider that keeps to the word declares it.
    #[test]
    fn estimates_of_one_period_are_read_from_every_provider_of_estimates() {
        let _table = crate::hub::plugin::TABLE.blocking_read();
        let (fmp, yahoo) = (taji_fmp::provider(), taji_yahoo::provider());
        let mut g = ask(DataProduct::Estimates, None, AT);
        for words in [None, Some("annual"), Some("quarterly")] {
            if let Some(period) = words {
                g.words.insert("period".into(), period.into());
            }
            for linked in [&[yahoo][..], &[fmp, yahoo]] {
                let got = order(&g, Span::History, Equity, &Policy::default(), &held(linked));
                assert_eq!(got.ok().as_deref(), Some(linked), "{words:?}");
            }
        }
    }

    static DOWN_SRC: crate::hub::plugin::Facts = crate::hub::plugin::Facts {
        id: "down-src",
        reads: &[
            (Forex, DataProduct::Details, Span::History),
            (Forex, DataProduct::Quotes, Span::Live),
        ],
        ..crate::hub::plugin::Facts::NONE
    };
    static UP_SRC: crate::hub::plugin::Facts = crate::hub::plugin::Facts {
        id: "up-src",
        ..DOWN_SRC
    };

    struct TestSource {
        facts: &'static crate::hub::plugin::Facts,
        down: Option<&'static str>,
        reopens: bool,
    }

    #[async_trait::async_trait]
    impl crate::hub::plugin::Source for TestSource {
        fn facts(&self) -> &'static crate::hub::plugin::Facts {
            self.facts
        }

        fn seat(&self, _: &crate::hub::plugin::Cx) -> Option<crate::hub::plugin::Seated> {
            Some(crate::hub::plugin::Seated {
                history: None,
                live: None,
                kept: true,
            })
        }

        async fn probe(&self, _: &crate::hub::plugin::Cx) -> Option<crate::hub::plugin::Plan> {
            None
        }

        async fn read(
            &self,
            _: &crate::hub::plugin::Cx,
            _: &taji_plugin::vendor::Unit,
        ) -> Result<serde_json::Value, VendorError> {
            Err(VendorError::Vendor("unused".into()))
        }

        fn down(&self) -> Option<taji_plugin::vendor::Downed> {
            self.down.map(|reason| taji_plugin::vendor::Downed {
                state: crate::hub::plugin::DownState::Stopped,
                reason: reason.into(),
            })
        }

        fn reopens(&self) -> bool {
            self.reopens
        }
    }

    /// A source reporting `Source::down` is passed over with its words when
    /// unpinned, and tried as today when pinned.
    #[tokio::test]
    async fn a_down_source_is_passed_over_unpinned_and_walked_pinned() {
        let down_p = ProviderId::register(DOWN_SRC.id).expect("down-src");
        let up_p = ProviderId::register(UP_SRC.id).expect("up-src");
        let why = "down-src stopped after 5th exit in 10 minutes";
        let hub = Hub::sourced(
            Vec::new(),
            vec![
                std::sync::Arc::new(TestSource {
                    facts: &DOWN_SRC,
                    down: Some(why),
                    reopens: false,
                }),
                std::sync::Arc::new(TestSource {
                    facts: &UP_SRC,
                    down: None,
                    reopens: false,
                }),
            ],
            tokio::runtime::Handle::current(),
            crate::hub::store::Store::temp(),
        );
        hub.reseat(down_p);
        hub.reseat(up_p);
        assert!(Held::linked(vec![down_p, up_p]).down.is_empty());

        let g = Get::new(DataProduct::Details, vec![it("forex:EUR/USD")], AT);
        let unpinned = Policy::default();
        assert_eq!(
            hub.judged(&g, Span::History, Forex, &unpinned),
            Ok((vec![up_p], vec![(down_p, why.into())]))
        );
        let live = Get::new(DataProduct::Quotes, vec![it("forex:EUR/USD")], AT);
        assert_eq!(
            hub.judged(&live, Span::Live, Forex, &unpinned),
            Ok((vec![up_p], vec![(down_p, why.into())]))
        );

        let pinned = Policy {
            provider: Some(down_p),
            ..Policy::default()
        };
        assert_eq!(
            hub.source(&g, Span::History, Forex, &pinned),
            Ok(vec![down_p])
        );
        assert_eq!(
            hub.source(&live, Span::Live, Forex, &pinned),
            Ok(vec![down_p])
        );

        let only_down = Hub::sourced(
            Vec::new(),
            vec![std::sync::Arc::new(TestSource {
                facts: &DOWN_SRC,
                down: Some(why),
                reopens: false,
            })],
            tokio::runtime::Handle::current(),
            crate::hub::store::Store::temp(),
        );
        only_down.reseat(down_p);
        let refused = only_down
            .source(&g, Span::History, Forex, &unpinned)
            .expect_err("refused when only down source linked");
        assert_eq!(reasons(&refused), [(down_p, why.into())]);
    }

    static BARS_DOWN_SRC: crate::hub::plugin::Facts = crate::hub::plugin::Facts {
        id: "bars-down-src",
        reads: &[(Equity, DataProduct::Bars, Span::Live)],
        ..crate::hub::plugin::Facts::NONE
    };
    static BARS_UP_SRC: crate::hub::plugin::Facts = crate::hub::plugin::Facts {
        id: "bars-up-src",
        reads: &[(Equity, DataProduct::Bars, Span::History)],
        ..crate::hub::plugin::Facts::NONE
    };

    /// `Hub::down` lists a down source that reads the class's bars, with its
    /// reason and whether it reopens; not one reading another class, nor one up.
    #[tokio::test]
    async fn a_down_source_is_named_with_its_reason_and_reopen_for_the_classes_it_reads() {
        let bars_down = ProviderId::register(BARS_DOWN_SRC.id).expect("bars-down-src");
        let bars_up = ProviderId::register(BARS_UP_SRC.id).expect("bars-up-src");
        let forex_down = ProviderId::register(DOWN_SRC.id).expect("down-src");
        let why = "Robinhood's window closed";
        let hub = Hub::sourced(
            Vec::new(),
            vec![
                std::sync::Arc::new(TestSource {
                    facts: &BARS_DOWN_SRC,
                    down: Some(why),
                    reopens: true,
                }),
                std::sync::Arc::new(TestSource {
                    facts: &BARS_UP_SRC,
                    down: None,
                    reopens: true,
                }),
                std::sync::Arc::new(TestSource {
                    facts: &DOWN_SRC,
                    down: Some("down-src stopped after 5th exit in 10 minutes"),
                    reopens: false,
                }),
            ],
            tokio::runtime::Handle::current(),
            crate::hub::store::Store::temp(),
        );
        for p in [bars_down, bars_up, forex_down] {
            hub.reseat(p);
        }

        assert_eq!(
            hub.down(Equity),
            [Down {
                provider: bars_down,
                state: crate::hub::plugin::DownState::Stopped,
                reason: why.into(),
                reopen: true,
                products: None,
            }]
        );
        assert_eq!(hub.down(Forex), []);
    }

    static LIVE_1M: ProviderCap = ProviderCap {
        intervals: &[Interval::OneMinute],
        classes: &[Equity],
        ..crypto_bars(data_request::CostClass::Free)
    };
    static LIVE_1M_DOWN: crate::hub::plugin::Facts = crate::hub::plugin::Facts {
        id: "live-1m-down",
        reads: &[(Equity, DataProduct::Bars, Span::Live)],
        bars_cap: Some(&LIVE_1M),
        ..crate::hub::plugin::Facts::NONE
    };

    /// A down source that streams 1m bars only is named on a 1m ask and not on a 1D one.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_down_source_is_named_only_where_it_would_serve_the_ask() {
        let _table = crate::hub::plugin::TABLE.write().await;
        let _retract = Retract(&["live-1m-down"]);
        crate::hub::plugin::admit(&[&LIVE_1M_DOWN]).expect("admitted");
        let p = ProviderId::register(LIVE_1M_DOWN.id).expect("an id");
        let hub = Hub::sourced(
            Vec::new(),
            vec![std::sync::Arc::new(TestSource {
                facts: &LIVE_1M_DOWN,
                down: Some("its window closed"),
                reopens: true,
            })],
            tokio::runtime::Handle::current(),
            crate::hub::store::Store::temp(),
        );
        hub.reseat(p);
        let spy: Subject = "equity:SPY".parse().expect("an item");
        let ask = |timeframe| Get {
            timeframe: Some(timeframe),
            ..Get::new(DataProduct::Bars, vec![spy.clone()], AT)
        };
        let named = |timeframe| {
            hub.down_serving(&ask(timeframe), Equity)
                .iter()
                .map(|down| down.provider)
                .collect::<Vec<_>>()
        };
        assert_eq!(named(Timeframe::OneMinute), [p]);
        assert_eq!(named(Timeframe::Daily), []);
    }

    static BARS_TWO_CLASSES: crate::hub::plugin::Facts = crate::hub::plugin::Facts {
        id: "downs-two-classes",
        reads: &[
            (Equity, DataProduct::Bars, Span::Live),
            (Crypto, DataProduct::Bars, Span::Live),
        ],
        ..crate::hub::plugin::Facts::NONE
    };
    static DOWNS_NO_BARS: crate::hub::plugin::Facts = crate::hub::plugin::Facts {
        id: "downs-no-bars",
        ..DOWN_SRC
    };
    static DOWNS_UP: crate::hub::plugin::Facts = crate::hub::plugin::Facts {
        id: "downs-up",
        ..BARS_TWO_CLASSES
    };

    /// `Hub::downs` lists each linked down source once, whatever classes and
    /// products it reads; not one up.
    #[tokio::test]
    async fn downs_lists_a_down_source_once_whatever_it_reads() {
        let two = ProviderId::register(BARS_TWO_CLASSES.id).expect("an id");
        let no_bars = ProviderId::register(DOWNS_NO_BARS.id).expect("an id");
        let up = ProviderId::register(DOWNS_UP.id).expect("an id");
        let source = |facts, down| -> std::sync::Arc<dyn crate::hub::plugin::Source> {
            std::sync::Arc::new(TestSource {
                facts,
                down,
                reopens: false,
            })
        };
        let hub = Hub::sourced(
            Vec::new(),
            vec![
                source(&BARS_TWO_CLASSES, Some("two down")),
                source(&DOWNS_NO_BARS, Some("no bars down")),
                source(&DOWNS_UP, None),
            ],
            tokio::runtime::Handle::current(),
            crate::hub::store::Store::temp(),
        );
        for p in [two, no_bars, up] {
            hub.reseat(p);
        }
        let mut downs = hub.downs();
        downs.sort_by_key(|down| down.provider.wire());
        let down = |provider, reason: &str| Down {
            provider,
            state: crate::hub::plugin::DownState::Stopped,
            reason: reason.into(),
            reopen: false,
            products: None,
        };
        assert_eq!(
            downs,
            [down(no_bars, "no bars down"), down(two, "two down")]
        );
    }

    static REOPENING: crate::hub::plugin::Facts = crate::hub::plugin::Facts {
        id: "reopen-read-only",
        ..BARS_DOWN_SRC
    };

    /// A down source that reopens, counting each `reopen` it is asked.
    struct Reopening(std::sync::atomic::AtomicUsize);

    #[async_trait::async_trait]
    impl crate::hub::plugin::Source for Reopening {
        fn facts(&self) -> &'static crate::hub::plugin::Facts {
            &REOPENING
        }

        fn seat(&self, _: &crate::hub::plugin::Cx) -> Option<crate::hub::plugin::Seated> {
            Some(crate::hub::plugin::Seated {
                history: None,
                live: None,
                kept: true,
            })
        }

        async fn probe(&self, _: &crate::hub::plugin::Cx) -> Option<crate::hub::plugin::Plan> {
            None
        }

        async fn read(
            &self,
            _: &crate::hub::plugin::Cx,
            _: &taji_plugin::vendor::Unit,
        ) -> Result<serde_json::Value, VendorError> {
            Err(VendorError::Vendor("unused".into()))
        }

        fn down(&self) -> Option<taji_plugin::vendor::Downed> {
            Some(taji_plugin::vendor::Downed {
                state: crate::hub::plugin::DownState::Stopped,
                reason: "closed".into(),
            })
        }

        fn reopens(&self) -> bool {
            true
        }

        fn reopen(&self) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    /// `Hub::reopen` refuses a provider it does not read, unseated or off,
    /// before asking its source; once read, it reopens.
    #[tokio::test]
    async fn reopen_refuses_a_provider_not_seated_or_off() {
        let p = ProviderId::register(REOPENING.id).expect("an id");
        let source = std::sync::Arc::new(Reopening(std::sync::atomic::AtomicUsize::new(0)));
        let reopened = || source.0.load(std::sync::atomic::Ordering::SeqCst);
        let hub = Hub::sourced(
            Vec::new(),
            vec![source.clone()],
            tokio::runtime::Handle::current(),
            crate::hub::store::Store::temp(),
        );
        assert!(!hub.reopen(p), "not seated");
        assert_eq!(reopened(), 0);
        hub.reseat(p);
        hub.data_off(vec![p]);
        assert!(!hub.reopen(p), "off");
        assert_eq!(reopened(), 0);
        hub.data_off(Vec::new());
        assert!(hub.reopen(p), "on");
        assert_eq!(reopened(), 1);
    }

    /// A source's `Cx::moved` runs the hub's `on_moved` hook once.
    #[tokio::test]
    async fn a_sources_moved_runs_the_hook_once() {
        let p = ProviderId::register(REOPENING.id).expect("an id");
        let hub = Hub::sourced(
            Vec::new(),
            vec![std::sync::Arc::new(Reopening(
                std::sync::atomic::AtomicUsize::new(0),
            ))],
            tokio::runtime::Handle::current(),
            crate::hub::store::Store::temp(),
        );
        let told = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = told.clone();
        hub.on_moved(std::sync::Arc::new(move || {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }));
        hub.cx(p).moved();
        assert_eq!(told.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    const EQUITY_TAPE: &[(InstrumentClass, DataProduct, Span)] =
        &[(Equity, DataProduct::Trades, Span::Live)];
    /// Ranked first of the three by its stream rank, it samples the tape.
    static SAMPLED_TAPE: crate::hub::plugin::Facts = crate::hub::plugin::Facts {
        id: "tape-sampled",
        reads: EQUITY_TAPE,
        sampled: &[(Equity, DataProduct::Trades)],
        ..crate::hub::plugin::Facts::NONE
    };
    static WHOLE_TAPE: crate::hub::plugin::Facts = crate::hub::plugin::Facts {
        id: "tape-whole",
        reads: EQUITY_TAPE,
        ..crate::hub::plugin::Facts::NONE
    };
    static POLLED_TAPE: crate::hub::plugin::Facts = crate::hub::plugin::Facts {
        id: "tape-polled",
        reads: EQUITY_TAPE,
        polled: &[DataProduct::Trades],
        ..crate::hub::plugin::Facts::NONE
    };
    static SAMPLED_FIRST: Ties = Ties {
        stream: &[("tape-sampled", 0), ("tape-polled", 0), ("tape-whole", 5)],
        ..Ties::NONE
    };

    /// A sampled tape streams after a whole one its stream rank trails and
    /// before a polled one; a pin or a caller's lift still chooses it.
    #[test]
    fn a_sampled_tape_streams_after_a_whole_one_and_first_when_pinned() {
        let _table = crate::hub::plugin::TABLE.blocking_write();
        let _retract = Retract(&["tape-sampled", "tape-whole", "tape-polled"]);
        crate::hub::plugin::admit(&[&SAMPLED_TAPE, &WHOLE_TAPE, &POLLED_TAPE]).expect("admitted");
        let [sampled, whole, polled] = [SAMPLED_TAPE.id, WHOLE_TAPE.id, POLLED_TAPE.id]
            .map(|id| ProviderId::register(id).expect("an id"));
        assert!(crate::hub::sampled(sampled, Equity, DataProduct::Trades));
        assert!(!crate::hub::sampled(sampled, Crypto, DataProduct::Trades));
        assert!(!crate::hub::sampled(whole, Equity, DataProduct::Trades));
        let set = Held {
            ties: &SAMPLED_FIRST,
            ..Held::linked(vec![polled, sampled, whole])
        };
        let tape = live(DataProduct::Trades, "AAPL");
        assert_eq!(
            streamed(&tape, Equity, &Policy::default(), &set),
            Ok(vec![whole, sampled, polled])
        );
        let pinned = Policy {
            provider: Some(sampled),
            ..Policy::default()
        };
        assert_eq!(streamed(&tape, Equity, &pinned, &set), Ok(vec![sampled]));
        let lifted = Policy {
            prefer: Some(sampled),
            ..Policy::default()
        };
        assert_eq!(
            streamed(&tape, Equity, &lifted, &set),
            Ok(vec![sampled, whole, polled])
        );
    }

    /// Coinbase as T2 declares it: crypto trades live and history, keyless.
    static COINBASE: crate::hub::plugin::Facts = crate::hub::plugin::Facts {
        id: "coinbase",
        reads: &[
            (Crypto, DataProduct::Trades, Span::Live),
            (Crypto, DataProduct::Trades, Span::History),
        ],
        ..crate::hub::plugin::Facts::NONE
    };

    /// A pair's unpinned trades history asks the venue its live trades stream
    /// from: Coinbase before Alpaca, linked either way, and IBKR, which
    /// streams the pair, before Massive, which does not on a plan unknown for
    /// crypto; a caller's lift or the user's list still leads, and pinned,
    /// Alpaca alone.
    #[test]
    fn crypto_trades_history_follows_the_live_order() {
        let _table = crate::hub::plugin::TABLE.blocking_write();
        let _retract = Retract(&["coinbase"]);
        crate::hub::plugin::admit(&[&COINBASE]).expect("admitted");
        let coinbase = ProviderId::register(COINBASE.id).expect("an id");
        let (alpaca, ibkr, massive) = (
            taji_alpaca::provider(),
            taji_ibkr::provider(),
            taji_massive::provider(),
        );
        let span = Get {
            from: Some(AT),
            ..Get::new(
                DataProduct::Trades,
                vec!["crypto:BTC/USD".parse().expect("an item")],
                AT + 300,
            )
        };
        let tape = live(DataProduct::Trades, "crypto:BTC/USD");
        let unpinned = Policy::default();
        for linked in [[alpaca, coinbase], [coinbase, alpaca]] {
            let set = held(&linked);
            assert_eq!(
                streamed(&tape, Crypto, &unpinned, &set),
                Ok(vec![coinbase, alpaca])
            );
            assert_eq!(
                order(&span, Span::History, Crypto, &unpinned, &set),
                Ok(vec![coinbase, alpaca])
            );
        }
        let set = held(&[massive, ibkr, alpaca, coinbase]);
        assert_eq!(
            streamed(&tape, Crypto, &unpinned, &set),
            Ok(vec![coinbase, alpaca, ibkr])
        );
        assert_eq!(
            order(&span, Span::History, Crypto, &unpinned, &set),
            Ok(vec![coinbase, alpaca, ibkr, massive])
        );
        let lifted = Policy {
            prefer: Some(massive),
            ..Policy::default()
        };
        assert_eq!(
            order(&span, Span::History, Crypto, &lifted, &set),
            Ok(vec![massive, coinbase, alpaca, ibkr])
        );
        let listed = Held {
            preferred: vec![massive],
            ..set.clone()
        };
        assert_eq!(
            order(&span, Span::History, Crypto, &unpinned, &listed),
            Ok(vec![massive, coinbase, alpaca, ibkr]),
            "the user's list leads the live order too"
        );
        let pinned = Policy {
            provider: Some(alpaca),
            ..Policy::default()
        };
        assert_eq!(
            order(&span, Span::History, Crypto, &pinned, &set),
            Ok(vec![alpaca])
        );
    }

    /// An equity's trades history does not follow its live order, an equity
    /// print being one consolidated tape: on a Massive real-time plan, and
    /// with no plan known, where live names no Massive.
    #[test]
    fn equity_trades_history_order_is_unchanged() {
        let linked = [
            taji_alpaca::provider(),
            taji_ibkr::provider(),
            taji_tradestation::provider(),
            taji_databento::provider(),
            taji_massive::provider(),
        ];
        let (massive, alpaca, ibkr, databento) = (
            taji_massive::provider(),
            taji_alpaca::provider(),
            taji_ibkr::provider(),
            taji_databento::provider(),
        );
        let span = ask(DataProduct::Trades, Some(AT), AT + 300);
        let ordered = |grants: Grants| {
            let set = Held {
                grants,
                ..held(&linked)
            };
            order(&span, Span::History, Equity, &Policy::default(), &set)
        };
        assert_eq!(
            ordered(granted(&[(Equity, access(Access::Realtime))])),
            Ok(vec![massive, alpaca, ibkr, databento])
        );
        let unknown = Held {
            grants: Grants::default(),
            ..held(&linked)
        };
        assert!(
            !streamed(
                &live(DataProduct::Trades, "AAPL"),
                Equity,
                &Policy::default(),
                &unknown
            )
            .expect("streamed")
            .contains(&massive)
        );
        assert_eq!(
            ordered(Grants::default()),
            Ok(vec![massive, ibkr, alpaca, databento])
        );
    }
}
