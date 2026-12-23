//! What a plugin's layer, pane or indicator, or a study or playbook, needs on
//! each class it reads, and which of its needs no linked, on provider serves
//! there, each naming the providers that would: `readiness` on
//! `GET /read/plugins`, its index's offers, the catalog's rows and
//! `GET /read/playbooks`, each worded by [`words`].
//!
//! One function, [`World::plan`], resolves a need on a class: the linked, on
//! providers a read asks, and those unlinked or switched off that would serve
//! it. Readiness and a read's gap both take it, so a gap names who would serve
//! even where a linked provider serves and failed.
//!
//! A core need is served by a provider whose `Facts.reads` holds its class,
//! product and span and, where it names fields, whose `Facts.fills` for that
//! class and product holds each one or the inputs [`DERIVED`] computes it from
//! (a provider that declares no fills there serves no field); a need on a
//! product read with no class (`economic`), by one whose `UNCLASSED` holds
//! it. A `statistics` need's `implied_move` is one provider's option chain,
//! so it is served as `chains` on `option` with `bid` and `ask` at `history`.
//! A need on a
//! plugin's product `<id>.<name>` is served while that plugin is enabled, its
//! sources read the product at the class and span, and the product's own
//! needs are served; a cycle never is. A metered provider never serves a
//! product `fetch` does not buy, since nothing else buys off it. Readiness is
//! linkage: a linked plan that refuses the read is ready here. An
//! `optional` need, an input its product computes without, is left out.
//!
//! A written plugin's product names its seated `<id>@N` (Fault1, Data1): it
//! reads `checking` while a write of its id checks, and `waiting for you`
//! while its `[sign_in]` is unlinked, its own source then missing it.

use schemars::JsonSchema;
use serde::Serialize;
use taji_brokerage::derived::DERIVED;
use taji_brokerage::read::class_read;
use taji_brokerage::reference::Stat;
use taji_brokerage::{DataProduct, InstrumentClass, ProviderId};
use taji_plugin::vendor::Span;
use taji_plugin::{IndicatorDecl, Manifest, Need, ProductDecl, SignInKind, UiLayer, UiPane};
use taji_trading::hub::products;

/// One class a plugin reads, and its needs no linked, on provider serves there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(inline)]
pub struct Readiness {
    /// The chart's instrument class.
    pub class: &'static str,
    /// Each need no linked, on provider serves at its span; empty, it is ready.
    pub missing: Vec<Missing>,
    /// What it says to a person: `Ready: bars from Yahoo`, or
    /// `Needs order book on equities: link Schwab or turn on Alpaca`. A
    /// written plugin's product leads with its seated `<id>@N`
    /// (`mine@2: Ready: bars from Yahoo`), and reads `mine@2: checking` while
    /// a write of its id checks, and `mine@2: waiting for you to type its key`
    /// (or `to sign in`) while its `[sign_in]` is unlinked.
    pub sentence: String,
    /// The same in a list's few words: `Ready · Yahoo Finance`,
    /// `Needs a source · Alpaca, Databento +2` or `Not available`; a written
    /// plugin's product checking or waiting for you, its `sentence`.
    pub short: String,
}

/// A need no linked, on provider serves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(inline)]
pub struct Missing {
    /// A core product's word, or a plugin's `<id>.<name>`.
    pub product: String,
    /// `history`, `live` or `now`.
    pub span: String,
    /// The providers that would serve it, unlinked or linked with their data off, by id; empty, none would.
    pub providers: Vec<&'static str>,
}

/// One need on one class, as a read would go: who it asks, and who would serve it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct NeedPlan {
    pub need: Need,
    /// The class it is judged on: the need's own, else the one asked; `None`, any.
    pub class: Option<&'static str>,
    /// The linked, on providers that serve it, by id; empty, a read finds none.
    pub asks: Vec<&'static str>,
    /// The providers unlinked or linked with their data off that would serve it, by id.
    pub would: Vec<&'static str>,
}

/// A data provider as readiness reads it: its source's facts and whether it is linked and its data on.
pub struct Server {
    pub id: &'static str,
    /// The name a person reads: its plugin's, else its id.
    pub name: String,
    pub reads: &'static [(InstrumentClass, DataProduct, Span)],
    pub fills: &'static [(InstrumentClass, DataProduct, &'static [&'static str])],
    /// What it reads with no class.
    pub unclassed: &'static [(DataProduct, Span)],
    pub metered: bool,
    pub linked: bool,
    /// Linked with its data on.
    pub on: bool,
}

/// A seated written plugin's product, as its readiness says it (Fault1, Data1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Writing {
    /// `<id>.<name>`.
    pub product: String,
    /// `<id>@N`, the version seated ([`super::Registry::written`]).
    pub name: String,
    /// The hosts it reaches, as [`crate::badge::reach`] words them: what a
    /// table column computed from its rows carries.
    pub reach: Option<String>,
    /// `<id>@N`, the version a write's check on its id would store, while
    /// it runs ([`super::Registry::checks`]).
    pub checking: Option<String>,
    /// Its own source, by id, and how it links, while its `[sign_in]` is unlinked.
    pub unlinked: Option<(&'static str, SignInKind)>,
}

impl Writing {
    /// `r`, its product's readiness on one class, as a written product's:
    /// its own source missing it at each span `m` reads it there while
    /// unlinked, and the sentence led by its `<id>@N`, `checking` while a
    /// write checks, else `waiting for you` while unlinked.
    fn said(&self, m: &Manifest, mut r: Readiness) -> Readiness {
        let short = !r.missing.is_empty();
        if let Some((own, _)) = self.unlinked {
            let mut mine: Vec<Missing> = Vec::new();
            for read in (m.sources.iter().flat_map(|s| s.reads.iter().flatten()))
                .filter(|read| read.product == self.product && read.class == r.class)
            {
                let one = Missing {
                    product: self.product.clone(),
                    span: read.span.clone(),
                    providers: vec![own],
                };
                if !mine.contains(&one) {
                    mine.push(one);
                }
            }
            r.missing.splice(0..0, mine);
        }
        r.sentence = match (&self.checking, self.unlinked, short) {
            (Some(next), _, _) => words::checking(next),
            (None, Some((_, how)), false) => words::waiting(&self.name, how),
            (None, Some((_, how)), true) => {
                format!("{}; {}", words::waiting(&self.name, how), r.sentence)
            }
            (None, None, _) => words::written(&self.name, &r.sentence),
        };
        if self.checking.is_some() || self.unlinked.is_some() {
            r.short.clone_from(&r.sentence);
        }
        r
    }
}

/// What readiness is judged against: every data provider, the enabled
/// plugins and the written plugins' products among theirs.
#[derive(Default)]
pub struct World {
    pub servers: Vec<Server>,
    pub plugins: Vec<Manifest>,
    pub written: Vec<Writing>,
    /// The ids of the plugins this build added.
    pub shipped: Vec<String>,
}

impl World {
    /// This build's providers, as `GET /read/data/coverage` lists them, the
    /// device's links and switches now, `registry`'s enabled plugins and the
    /// products of those written.
    #[must_use]
    pub fn now(registry: &super::Registry) -> Self {
        Self::over(registry, &crate::entitlements::link::data_linked())
    }

    /// [`Self::now`] with `linked` the device's links, as the kernel holds them.
    #[must_use]
    pub fn over(registry: &super::Registry, linked: &[ProviderId]) -> Self {
        let off = crate::wire::settings::data_off(&taji_persist::state_dir());
        let manifests = registry.manifests();
        let servers = (taji_trading::hub::capped().into_iter())
            .map(|(p, _)| Server {
                id: p.wire(),
                name: (manifests.iter())
                    .find(|m| m.id == p.wire())
                    .map_or_else(|| p.wire().to_owned(), |m| m.name.clone()),
                reads: products::reads(p),
                fills: products::fills(p),
                unclassed: products::unclassed(p),
                metered: products::metered(p),
                linked: linked.contains(&p),
                on: linked.contains(&p) && !off.contains(&p),
            })
            .collect();
        let plugins = registry.enabled_manifests();
        let written = (plugins.iter())
            .flat_map(|m| (m.products.iter()).map(move |p| (m, format!("{}.{}", m.id, p.name))))
            .filter_map(|(m, product)| {
                let (name, hosts, added) = registry.written(&product)?;
                Some(Writing {
                    product,
                    reach: crate::badge::reach(&name, &hosts, &added),
                    checking: registry.checks(&m.id).map(|n| format!("{}@{n}", m.id)),
                    name,
                    unlinked: unlinked(m, linked),
                })
            })
            .collect();
        Self {
            servers,
            plugins,
            written,
            shipped: registry.shipped(),
        }
    }

    /// The enabled plugin `id`.
    #[must_use]
    pub fn plugin(&self, id: &str) -> Option<&Manifest> {
        self.plugins.iter().find(|m| m.id == id)
    }

    /// `layer` of `m`: its product's readiness.
    #[must_use]
    pub fn layer(&self, m: &Manifest, layer: &UiLayer) -> Vec<Readiness> {
        self.product(m, &layer.product)
    }

    /// Whether a stream of `product`, read by `m`, is served: a core product
    /// some provider reads `live`, a plugin's product its owner's sources read
    /// `live`. A history-only product's stream the hub refuses.
    #[must_use]
    pub fn streams(&self, m: &Manifest, product: &str) -> bool {
        match core(product) {
            Some(p) => {
                (self.servers.iter()).any(|s| s.reads.iter().any(|r| r.1 == p && r.2 == Span::Live))
            }
            None => (self.owner(Some(m), product)).is_some_and(|o| {
                (o.sources.iter().flat_map(|s| s.reads.iter().flatten()))
                    .any(|r| r.product == product && r.span == "live")
            }),
        }
    }

    /// `m`'s product `<id>.<name>`: on each class `m`'s sources read it at,
    /// what it needs; a written one's as [`Writing::said`] says it.
    #[must_use]
    pub fn product(&self, m: &Manifest, product: &str) -> Vec<Readiness> {
        let needs = product_of(m, product).map_or(&[][..], |p| &p.needs);
        let classes = (InstrumentClass::ALL.into_iter())
            .filter(|class| reads_at(m, product, *class, None))
            .collect();
        let judged = self.judged(Some(m), classes, needs, &[product]);
        match self.written.iter().find(|w| w.product == product) {
            Some(w) => (judged.into_iter()).map(|r| w.said(m, r)).collect(),
            None => judged,
        }
    }

    /// `pane` of `m`: what its `reads` routes' products need.
    #[must_use]
    pub fn pane(&self, m: &Manifest, pane: &UiPane) -> Vec<Readiness> {
        let needs: Vec<Need> = (pane.reads.iter())
            .filter_map(|route| self.routed(route))
            .collect();
        self.needing(m, &needs)
    }

    /// `decl` of `m` where it declares needs, an optional one aside.
    #[must_use]
    pub fn indicator(&self, m: &Manifest, decl: &IndicatorDecl) -> Option<Vec<Readiness>> {
        (decl.needs.iter().any(|need| !need.optional)).then(|| self.needing(m, &decl.needs))
    }

    /// `needs` no plugin states, a study's or a playbook's: on each class one
    /// of them names or is read at, those naming it or none.
    #[must_use]
    pub fn needs(&self, needs: &[Need]) -> Vec<Readiness> {
        (InstrumentClass::ALL.into_iter())
            .filter_map(|class| {
                let on: Vec<Need> = (needs.iter())
                    .filter(|need| !need.optional)
                    .filter(|need| match &need.class {
                        Some(named) => named == class.wire(),
                        None => true,
                    })
                    .cloned()
                    .collect();
                let read =
                    (on.iter()).any(|need| need.class.is_some() || self.read_on(None, need, class));
                read.then(|| self.judged(None, vec![class], &on, &[]).remove(0))
            })
            .collect()
    }

    /// `need` on its own class, else `class`, else any: the providers that
    /// serve every part of it, split into those a read asks and those that
    /// would serve once linked or turned on. A plugin's product names none.
    #[must_use]
    pub fn plan(&self, need: &Need, class: Option<InstrumentClass>) -> NeedPlan {
        let at = |need: &Need| {
            (need.class.as_deref())
                .and_then(InstrumentClass::of_wire)
                .or(class)
                .map(|class| read_at(&need.product, class))
        };
        let parts = parts(need);
        let (mut asks, mut would) = (Vec::new(), Vec::new());
        for s in &self.servers {
            if parts.iter().all(|part| served_by(s, at(part), part)) {
                let list = if s.on { &mut asks } else { &mut would };
                list.push(s.id);
            }
        }
        asks.sort_unstable();
        would.sort_unstable();
        NeedPlan {
            need: need.clone(),
            class: at(need).map(InstrumentClass::wire),
            asks,
            would,
        }
    }

    /// The plan of each core need `needs` of `m` come to, each on its own
    /// class, else `class`, else any: a plugin's product through its own needs.
    #[must_use]
    pub fn plans(
        &self,
        m: Option<&Manifest>,
        needs: &[Need],
        class: Option<InstrumentClass>,
    ) -> Vec<NeedPlan> {
        let mut plans = Vec::new();
        for need in needs {
            self.leaves(m, need, class, &[], &mut plans);
        }
        plans
    }

    /// `needs` on each class one of them, an optional one aside, is read at.
    fn needing(&self, m: &Manifest, needs: &[Need]) -> Vec<Readiness> {
        let classes = (InstrumentClass::ALL.into_iter())
            .filter(|class| {
                (needs.iter()).any(|need| !need.optional && self.read_on(Some(m), need, *class))
            })
            .collect();
        self.judged(Some(m), classes, needs, &[])
    }

    fn judged(
        &self,
        m: Option<&Manifest>,
        classes: Vec<InstrumentClass>,
        needs: &[Need],
        seen: &[&str],
    ) -> Vec<Readiness> {
        (classes.into_iter())
            .map(|class| {
                let mut plans = Vec::new();
                for need in needs {
                    self.leaves(m, need, Some(class), seen, &mut plans);
                }
                let mut missing: Vec<Missing> = Vec::new();
                for plan in plans.iter().filter(|plan| plan.asks.is_empty()) {
                    let one = Missing {
                        product: plan.need.product.clone(),
                        span: plan.need.span.clone(),
                        providers: plan.would.clone(),
                    };
                    if !missing.contains(&one) {
                        missing.push(one);
                    }
                }
                Readiness {
                    class: class.wire(),
                    missing,
                    sentence: self.sentence(&plans),
                    short: self.short(&plans),
                }
            })
            .collect()
    }

    /// What `plans` say: who is asked for each where every one asks someone,
    /// else what readies each that asks no one.
    #[must_use]
    pub fn sentence(&self, plans: &[NeedPlan]) -> String {
        let named = |ids: &[&str]| self.named(ids);
        let mut clauses: Vec<String> = Vec::new();
        let mut push = |clause: String| {
            if !clauses.contains(&clause) {
                clauses.push(clause);
            }
        };
        let short: Vec<&NeedPlan> = plans.iter().filter(|plan| plan.asks.is_empty()).collect();
        if short.is_empty() {
            let mut groups: Vec<(&[&str], Vec<&str>)> = Vec::new();
            for plan in plans {
                let product = words::product(&plan.need.product);
                match groups
                    .iter_mut()
                    .find(|(asks, _)| *asks == plan.asks.as_slice())
                {
                    Some((_, products)) if products.contains(&product) => {}
                    Some((_, products)) => products.push(product),
                    None => groups.push((&plan.asks, vec![product])),
                }
            }
            for (asks, products) in groups {
                push(words::from(&products, &named(asks)));
            }
            return words::ready(&clauses);
        }
        for plan in short {
            let (off, unlinked): (Vec<&str>, Vec<&str>) = (plan.would.iter().copied())
                .partition(|id| (self.servers.iter()).any(|s| s.id == *id && s.linked));
            push(words::no_data(
                words::product(&plan.need.product),
                plan.class.and_then(InstrumentClass::of_wire),
                &named(&unlinked),
                &named(&off),
            ));
        }
        clauses.join("; ")
    }

    /// What `plans` say in a list's few words ([`Readiness::short`]): who is
    /// asked where every one asks someone, else who would serve them.
    fn short(&self, plans: &[NeedPlan]) -> String {
        let mut ids: Vec<&str> = Vec::new();
        let short: Vec<&NeedPlan> = plans.iter().filter(|plan| plan.asks.is_empty()).collect();
        let (head, lists) = if short.is_empty() {
            (
                "Ready",
                plans.iter().map(|plan| &plan.asks).collect::<Vec<_>>(),
            )
        } else if short.iter().any(|plan| plan.would.is_empty()) {
            return words::NOT_AVAILABLE.to_owned();
        } else {
            (
                "Needs a source",
                short.iter().map(|plan| &plan.would).collect(),
            )
        };
        for id in lists.into_iter().flatten().copied() {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        words::few(head, &self.named(&ids))
    }

    /// Each provider of `ids` by its name.
    fn named(&self, ids: &[&str]) -> Vec<String> {
        (ids.iter())
            .map(|id| {
                (self.servers.iter())
                    .find(|s| s.id == *id)
                    .map_or_else(|| (*id).to_owned(), |s| s.name.clone())
            })
            .collect()
    }

    /// A `GET /get/<product>` route's need ([`Self::need`]).
    #[must_use]
    pub fn routed(&self, route: &str) -> Option<Need> {
        route
            .strip_prefix("/get/")
            .map(|product| self.need(product))
    }

    /// A read of `product`'s need: a core product's at `now` where a provider
    /// reads it as a snapshot of now, a plugin's at the span its sources read
    /// it at; else at `history`.
    #[must_use]
    pub fn need(&self, product: &str) -> Need {
        let now = core(product).is_some_and(|p| {
            (self.servers.iter()).any(|s| s.reads.iter().any(|r| r.1 == p && r.2 == Span::Now))
        });
        let read = (self.owner(None, product).into_iter())
            .flat_map(|m| m.sources.iter().flat_map(|s| s.reads.iter().flatten()))
            .find(|r| r.product == product);
        let span = match read {
            Some(read) => read.span.clone(),
            None if now => "now".into(),
            None => "history".into(),
        };
        Need {
            product: product.to_string(),
            span,
            class: None,
            fields: Vec::new(),
            back: None,
            fresh: None,
            optional: false,
        }
    }

    /// Whether `need`, on the chart's class `class`, is read there: a plugin
    /// product its sources read at it, a core product a provider serves at
    /// it. A need on a class of its own names none, nor one read with no class.
    fn read_on(&self, m: Option<&Manifest>, need: &Need, class: InstrumentClass) -> bool {
        if need.class.is_some() {
            return false;
        }
        match (core(&need.product), span_of(&need.span)) {
            (Some(product), Some(span)) => (self.servers.iter()).any(|s| {
                s.reads
                    .contains(&(read_at(&need.product, class), product, span))
                    && buys(s, product)
            }),
            _ => self
                .owner(m, &need.product)
                .is_some_and(|o| reads_at(o, &need.product, class, Some(&need.span))),
        }
    }

    /// Adds to `plans` the plan of each core need `need`, of `m` on the
    /// chart's class `class` (`None`, any), comes to; `seen` the plugin
    /// products above it. A plugin product no enabled plugin serves is a
    /// plan naming no one; an optional need comes to none.
    fn leaves(
        &self,
        m: Option<&Manifest>,
        need: &Need,
        class: Option<InstrumentClass>,
        seen: &[&str],
        plans: &mut Vec<NeedPlan>,
    ) {
        if need.optional {
            return;
        }
        for part in parts(need) {
            let at = (part.class.as_deref())
                .and_then(InstrumentClass::of_wire)
                .or(class);
            let owner = (self.owner(m, &part.product))
                .filter(|o| match at {
                    Some(at) => reads_at(o, &part.product, at, Some(&part.span)),
                    None => (InstrumentClass::ALL.into_iter())
                        .any(|at| reads_at(o, &part.product, at, Some(&part.span))),
                })
                .and_then(|o| Some((o, product_of(o, &part.product)?)));
            match owner {
                Some((o, decl))
                    if core(&part.product).is_none() && !seen.contains(&part.product.as_str()) =>
                {
                    let seen = [seen, &[part.product.as_str()]].concat();
                    for inner in &decl.needs {
                        self.leaves(Some(o), inner, at, &seen, plans);
                    }
                }
                _ => {
                    let plan = self.plan(&part, at);
                    if !plans.contains(&plan) {
                        plans.push(plan);
                    }
                }
            }
        }
    }

    /// The manifest whose product `product` is: `m`'s own, else an enabled plugin's.
    fn owner<'a>(&'a self, m: Option<&'a Manifest>, product: &str) -> Option<&'a Manifest> {
        let id = product.split_once('.')?.0;
        match m {
            Some(m) if m.id == id => Some(m),
            _ => self.plugin(id),
        }
    }
}

/// `need` as the needs it is served as: a `statistics` need's `implied_move`
/// is one provider's option chain quoted at `bid` and `ask`, its other fields
/// the statistics.
fn parts(need: &Need) -> Vec<Need> {
    let implied = (need.product == DataProduct::Statistics.wire())
        .then(|| (need.fields.iter()).position(|f| f == Stat::ImpliedMove.word()))
        .flatten();
    let Some(at) = implied else {
        return vec![need.clone()];
    };
    let chains = Need {
        product: DataProduct::Chains.wire().into(),
        span: "history".into(),
        class: Some(InstrumentClass::Option.wire().into()),
        fields: vec!["bid".into(), "ask".into()],
        back: need.back.clone(),
        fresh: need.fresh,
        optional: need.optional,
    };
    let mut rest = need.clone();
    rest.fields.remove(at);
    if rest.fields.is_empty() {
        vec![chains]
    } else {
        vec![chains, rest]
    }
}

/// `m`'s own source, by id, and how it links, while `m` signs in and
/// `linked` holds no link of it.
pub(crate) fn unlinked(m: &Manifest, linked: &[ProviderId]) -> Option<(&'static str, SignInKind)> {
    let how = m.sign_in.as_ref()?.kind;
    let own = ProviderId::from_wire(&m.id)?;
    (!linked.contains(&own)).then_some((own.wire(), how))
}

/// Whether `s` serves the core `need` on `at`, or on any class where `None`.
fn served_by(s: &Server, at: Option<InstrumentClass>, need: &Need) -> bool {
    let (Some(product), Some(span)) = (core(&need.product), span_of(&need.span)) else {
        return false;
    };
    match at {
        Some(class) => serves(s, class, product, span, &need.fields),
        None => (InstrumentClass::ALL.into_iter())
            .any(|class| serves(s, class, product, span, &need.fields)),
    }
}

/// The products read with no class, which `DataProduct::ALL` leaves out.
pub(crate) const UNCLASSED: [DataProduct; 3] = [
    DataProduct::Economic,
    DataProduct::Series,
    DataProduct::Ipos,
];

/// A core product's word read back; `None` for a plugin's.
fn core(word: &str) -> Option<DataProduct> {
    (DataProduct::ALL.into_iter().chain(UNCLASSED)).find(|p| p.wire() == word)
}

/// The class a core `product` is read at on a chart of `class`
/// ([`class_read`]); a plugin's product, `class`.
fn read_at(product: &str, class: InstrumentClass) -> InstrumentClass {
    core(product).map_or(class, |product| class_read(product, class))
}

fn span_of(word: &str) -> Option<Span> {
    match word {
        "history" => Some(Span::History),
        "live" => Some(Span::Live),
        "now" => Some(Span::Now),
        _ => None,
    }
}

/// `m`'s product `<id>.<name>`.
fn product_of<'a>(m: &'a Manifest, product: &str) -> Option<&'a ProductDecl> {
    let name = product.strip_prefix(&m.id)?.strip_prefix('.')?;
    m.products.iter().find(|p| p.name == name)
}

/// Whether `m`'s sources read `product` on `class`, at `span` where one is named.
fn reads_at(m: &Manifest, product: &str, class: InstrumentClass, span: Option<&str>) -> bool {
    (m.sources.iter().flat_map(|s| s.reads.iter().flatten())).any(|r| {
        r.product == product && r.class == class.wire() && span.is_none_or(|span| r.span == span)
    })
}

/// Whether `s` may serve `product` at all: a metered provider is bought off
/// only through `fetch`.
fn buys(s: &Server, product: DataProduct) -> bool {
    !s.metered || crate::wire::data::fetch_buys(product)
}

/// Whether `s` serves `product` on `class` at `span` with every one of `fields`.
fn serves(
    s: &Server,
    class: InstrumentClass,
    product: DataProduct,
    span: Span,
    fields: &[String],
) -> bool {
    (s.reads.contains(&(class, product, span)) || s.unclassed.contains(&(product, span)))
        && buys(s, product)
        && (fields.is_empty()
            || (s.fills.iter())
                .find(|(c, p, _)| *c == class && *p == product)
                .is_some_and(|(_, _, held)| fields.iter().all(|f| reached(product, f, held))))
}

/// Whether `field` of `product` is in `held` or [`DERIVED`] computes it from fields that are.
fn reached(product: DataProduct, field: &str, held: &[&str]) -> bool {
    held.contains(&field)
        || DERIVED.iter().any(|(p, f, inputs)| {
            *p == product && *f == field && inputs.iter().all(|i| reached(product, i, held))
        })
}

/// Every word readiness says, each state once.
pub mod words {
    use taji_brokerage::{DataProduct, InstrumentClass};
    use taji_plugin::SignInKind;

    /// A core product as a person says it; a plugin's product, its word.
    #[must_use]
    pub fn product(word: &str) -> &str {
        match super::core(word) {
            Some(core) => of(core),
            None => word,
        }
    }

    /// `product` as a person says it.
    #[must_use]
    pub const fn of(product: DataProduct) -> &'static str {
        match product {
            DataProduct::Bars => "bars",
            DataProduct::Trades => "trades",
            DataProduct::Quotes => "quotes",
            DataProduct::Depth => "order book",
            DataProduct::Chains => "option chains",
            DataProduct::CorporateActions => "corporate actions",
            DataProduct::News => "news",
            DataProduct::Screener => "screener",
            DataProduct::Fundamentals => "fundamentals",
            DataProduct::Earnings => "earnings",
            DataProduct::Filings => "SEC filings",
            DataProduct::FilingSections => "filing sections",
            DataProduct::InsiderTrades => "insider trades",
            DataProduct::Holdings => "13F holdings",
            DataProduct::OwnershipStakes => "ownership stakes",
            DataProduct::ExecutiveComp => "executive pay",
            DataProduct::PoliticalTrades => "politician trades",
            DataProduct::Estimates => "analysts' estimates",
            DataProduct::Ratings => "analysts' ratings",
            DataProduct::Transcripts => "earnings calls",
            DataProduct::Search => "symbol search",
            DataProduct::Statistics => "option statistics",
            DataProduct::Imbalance => "auction imbalance",
            DataProduct::Status => "trading status",
            DataProduct::Instrument => "instrument rules",
            DataProduct::Details => "instrument details",
            DataProduct::Series => "registered series",
            DataProduct::Economic => "economic calendar",
            DataProduct::Ipos => "IPOs",
            DataProduct::IndexDaily => "daily index history",
            DataProduct::Constituents => "index and fund members",
            DataProduct::OptionFlow => "option flow",
            DataProduct::Registered(_) => "a plugin's product",
        }
    }

    /// `class` as a person says it.
    #[must_use]
    pub const fn class(class: InstrumentClass) -> &'static str {
        match class {
            InstrumentClass::Equity => "equities",
            InstrumentClass::Index => "indexes",
            InstrumentClass::Future => "futures",
            InstrumentClass::Option => "options",
            InstrumentClass::Crypto => "crypto",
            InstrumentClass::FutureOption => "future options",
            InstrumentClass::Forex => "forex",
        }
    }

    /// `names` as a list: `a, b or c`.
    fn either<S: AsRef<str>>(names: &[S], last: &str) -> String {
        match names {
            [] => String::new(),
            [one] => one.as_ref().to_owned(),
            [head @ .., tail] => {
                let head: Vec<&str> = head.iter().map(AsRef::as_ref).collect();
                format!("{} {last} {}", head.join(", "), tail.as_ref())
            }
        }
    }

    /// `products` and who is asked for them: `bars and earnings from Yahoo or Nasdaq`.
    #[must_use]
    pub fn from(products: &[&str], asks: &[String]) -> String {
        format!("{} from {}", either(products, "and"), either(asks, "or"))
    }

    /// A need some class misses that no provider serves, in a list's words.
    pub const NOT_AVAILABLE: &str = "Not available";

    /// A pane whose stored props this Taji cannot read.
    pub const UNREAD: &str = "This Taji cannot read this pane as it was saved: it is kept as it was, and asking your agent to draw it again replaces it";

    /// `head` and at most two `names`, the rest counted:
    /// `Needs a source · Alpaca, Databento +2`; no names, `head` alone.
    #[must_use]
    pub fn few(head: &str, names: &[String]) -> String {
        match names {
            [] => head.to_owned(),
            [a] => format!("{head} · {a}"),
            [a, b] => format!("{head} · {a}, {b}"),
            [a, b, rest @ ..] => format!("{head} · {a}, {b} +{}", rest.len()),
        }
    }

    /// Every need asks someone: `Ready`, or `Ready: <from>; <from>`.
    #[must_use]
    pub fn ready(clauses: &[String]) -> String {
        if clauses.is_empty() {
            "Ready".to_owned()
        } else {
            format!("Ready: {}", clauses.join("; "))
        }
    }

    /// A need no one is asked for, and what readies it:
    /// `Needs order book on equities: link Schwab or TradeStation or turn on Alpaca`,
    /// or `…: no provider serves it`.
    #[must_use]
    pub fn no_data(
        product: &str,
        on: Option<InstrumentClass>,
        link: &[String],
        turn_on: &[String],
    ) -> String {
        let on = on.map_or_else(String::new, |c| format!(" on {}", class(c)));
        let fix = match (link.is_empty(), turn_on.is_empty()) {
            (true, true) => return format!("Needs {product}{on}: no provider serves it"),
            (false, true) => format!("link {}", either(link, "or")),
            (true, false) => format!("turn on {}", either(turn_on, "or")),
            (false, false) => format!(
                "link {} or turn on {}",
                either(link, "or"),
                either(turn_on, "or")
            ),
        };
        format!("Needs {product}{on}: {fix}")
    }

    /// A written product's sentence, led by its `<id>@N`:
    /// `mine@2: Ready: bars from Yahoo`.
    #[must_use]
    pub fn written(name: &str, said: &str) -> String {
        format!("{name}: {said}")
    }

    /// A written product while a write of its id checks: `mine@2: checking`.
    #[must_use]
    pub fn checking(name: &str) -> String {
        written(name, "checking")
    }

    /// A written product whose `[sign_in]` is unlinked, by `how` it links:
    /// `mine@2: waiting for you to type its key`, or `to sign in`.
    #[must_use]
    pub fn waiting(name: &str, how: SignInKind) -> String {
        written(
            name,
            match how {
                SignInKind::Key => "waiting for you to type its key",
                SignInKind::Oauth => "waiting for you to sign in",
            },
        )
    }

    /// A part nobody holds: `Not built: no indicator vwap2`.
    #[must_use]
    pub fn not_built(kind: &str, id: &str) -> String {
        format!("Not built: no {kind} {id}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use InstrumentClass::{Equity, Index, Option as Opt};

    const DEPTH: (InstrumentClass, DataProduct, Span) = (Equity, DataProduct::Depth, Span::Live);

    fn server(id: &'static str, on: bool) -> Server {
        Server {
            id,
            name: id.to_uppercase(),
            reads: &[DEPTH],
            fills: &[],
            unclassed: &[],
            metered: false,
            linked: on,
            on,
        }
    }

    fn manifest(id: &str, body: &str) -> Manifest {
        Manifest::parse(&format!(
            "id = \"{id}\"\nname = \"{id}\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[process]\nrun = [\"{id}\"]\n{body}"
        ))
    }

    /// One product `flow.p` read live on equity and future, needing `needs`, drawn by the layer `flow.l`.
    fn layered(needs: &str) -> (Manifest, UiLayer) {
        let m = manifest(
            "flow",
            &format!(
                "[[sources]]\nid = \"flow\"\nreads = [{{ class = [\"equity\", \"future\"], product = \"flow.p\", span = \"live\", delay_s = 0 }}]\n\n[[products]]\nname = \"p\"\ndescription = \"P.\"\nshape = \"values\"\nneeds = [{needs}]\ncolumns = [{{ name = \"ts_utc\", type = \"int\" }}, {{ name = \"v\", type = \"float\" }}]\n\n[[ui.layers]]\nid = \"flow.l\"\nlabel = \"L\"\nproduct = \"flow.p\"\nrenderer = \"taji.levels\"\n"
            ),
        );
        let layer = m.ui.as_ref().expect("[ui]").layers[0].clone();
        (m, layer)
    }

    fn missing(product: &str, span: &str, providers: &[&'static str]) -> Missing {
        Missing {
            product: product.into(),
            span: span.into(),
            providers: providers.to_vec(),
        }
    }

    fn world(servers: Vec<Server>) -> World {
        World {
            shipped: Vec::new(),
            servers,
            plugins: Vec::new(),
            written: Vec::new(),
        }
    }

    const DEPTH_LIVE: &str = "{ product = \"depth\", span = \"live\" }";

    #[test]
    fn a_need_a_linked_on_provider_serves_is_ready() {
        let (m, layer) = layered(DEPTH_LIVE);
        let ready = world(vec![server("a", true), server("b", false)]).layer(&m, &layer);
        assert_eq!(
            ready,
            [
                Readiness {
                    class: "equity",
                    missing: Vec::new(),
                    sentence: "Ready: order book from A".into(),
                    short: "Ready · A".into(),
                },
                Readiness {
                    class: "future",
                    missing: vec![missing("depth", "live", &[])],
                    sentence: "Needs order book on futures: no provider serves it".into(),
                    short: "Not available".into(),
                },
            ]
        );
    }

    #[test]
    fn a_need_only_unlinked_or_off_providers_serve_names_them() {
        let (m, layer) = layered(DEPTH_LIVE);
        let ready = world(vec![server("b", false), server("a", false)]).layer(&m, &layer);
        assert_eq!(ready[0].missing, [missing("depth", "live", &["a", "b"])]);
    }

    #[test]
    fn a_need_no_provider_serves_names_none_and_a_class_unread_is_absent() {
        let (m, layer) = layered("{ product = \"depth\", span = \"history\" }");
        let ready = world(vec![server("a", true)]).layer(&m, &layer);
        assert_eq!(ready[0].missing, [missing("depth", "history", &[])]);
        assert!(ready.iter().all(|r| r.class != "option"), "{ready:?}");
    }

    /// Order flow's heatmap reads its history off the kernel's book tape, never a provider's: a provider streaming a
    /// future's book live makes Liquidity ready there, as `taji plugin dev`'s replay does.
    #[test]
    fn the_heatmap_is_ready_on_a_live_book_alone() {
        static LIVE: [(InstrumentClass, DataProduct, Span); 1] =
            [(InstrumentClass::Future, DataProduct::Depth, Span::Live)];
        let flow = Manifest::parse(include_str!(
            "../../../../../plugins/taji-orderflow/taji-plugin.toml"
        ));
        let liquidity = (flow.ui.as_ref().expect("[ui]").layers.iter())
            .find(|l| l.id == "taji-orderflow.liquidity")
            .expect("Liquidity")
            .clone();
        let mut w = world(vec![Server {
            reads: &LIVE,
            ..server("live", true)
        }]);
        w.plugins = vec![flow.clone()];
        let ready = w.layer(&flow, &liquidity);
        let future = ready.iter().find(|r| r.class == "future").expect("future");
        assert_eq!(future.missing, [], "{}", future.sentence);
    }

    #[test]
    fn a_field_is_served_where_the_provider_fills_it_or_its_inputs() {
        static CHAINS: [(InstrumentClass, DataProduct, Span); 1] =
            [(Opt, DataProduct::Chains, Span::History)];
        let chains = |id, fills, on| Server {
            id,
            name: id.to_uppercase(),
            reads: &CHAINS,
            fills,
            unclassed: &[],
            metered: false,
            linked: on,
            on,
        };
        let (m, layer) = layered(
            "{ product = \"chains\", span = \"history\", class = \"option\", fields = [\"delta\", \"open_interest\"] }",
        );
        let judged = |servers| world(servers).layer(&m, &layer)[0].missing.clone();
        // Filled outright, and delta from iv from bid and ask.
        assert_eq!(
            judged(vec![chains(
                "a",
                &[(Opt, DataProduct::Chains, &["delta", "open_interest"])],
                true
            )]),
            []
        );
        assert_eq!(
            judged(vec![chains(
                "a",
                &[(Opt, DataProduct::Chains, &["bid", "ask", "open_interest"])],
                true
            )]),
            []
        );
        // No open interest, or no fills declared: serves no field.
        assert_eq!(
            judged(vec![
                chains("a", &[(Opt, DataProduct::Chains, &["bid", "ask"])], true),
                chains("b", &[], true),
                chains(
                    "c",
                    &[(Opt, DataProduct::Chains, &["iv", "open_interest"])],
                    false
                ),
            ]),
            [missing("chains", "history", &["c"])]
        );
    }

    /// `implied_move` is one provider's chain: a provider quoting option bids
    /// and asks serves it with no `statistics` read; one stating every other
    /// statistic but no chain does not, and the miss names `chains`.
    #[test]
    fn the_implied_move_is_served_by_a_quoted_chain() {
        static CHAINS: [(InstrumentClass, DataProduct, Span); 1] =
            [(Opt, DataProduct::Chains, Span::History)];
        static STATS: [(InstrumentClass, DataProduct, Span); 1] =
            [(Equity, DataProduct::Statistics, Span::History)];
        let server = |id, reads, fills| Server {
            id,
            name: id.to_uppercase(),
            reads,
            fills,
            unclassed: &[],
            metered: false,
            linked: true,
            on: true,
        };
        let (m, layer) = layered(
            "{ product = \"statistics\", span = \"history\", fields = [\"implied_move\"] }",
        );
        let judged = |servers| world(servers).layer(&m, &layer)[0].missing.clone();
        let quoted: &[(InstrumentClass, DataProduct, &[&str])] =
            &[(Opt, DataProduct::Chains, &["bid", "ask"])];
        assert_eq!(judged(vec![server("a", &CHAINS, quoted)]), []);
        let stated: &[(InstrumentClass, DataProduct, &[&str])] =
            &[(Equity, DataProduct::Statistics, Stat::WORDS)];
        assert_eq!(
            judged(vec![server("b", &STATS, stated)]),
            [missing("chains", "history", &[])]
        );
        let implied = Need {
            product: "statistics".into(),
            span: "history".into(),
            class: None,
            fields: vec!["implied_move".into()],
            back: None,
            fresh: None,
            optional: false,
        };
        let w = world(vec![
            server("a", &CHAINS, quoted),
            server("b", &STATS, stated),
        ]);
        assert_eq!(w.plan(&implied, Some(Equity)).asks, ["a"]);
    }

    /// The read ranks today's `iv` over the provider's daily `iv` where it states no 52-week IV range.
    #[test]
    fn iv_rank_and_percentile_are_served_by_a_stated_iv_alone() {
        for stat in ["iv_rank", "iv_percentile"] {
            assert!(reached(DataProduct::Statistics, stat, &["iv"]), "{stat}");
        }
    }

    #[test]
    fn a_plugin_product_is_served_by_its_enabled_plugin_and_its_own_needs() {
        let flow = layered(DEPTH_LIVE).0;
        let ind = |product: &str| {
            manifest(
                "ind",
                &format!(
                    "\n[[kernel.indicators]]\nname = \"cvd\"\nsource = \"cvd.rs\"\nneeds = [{{ product = \"{product}\", span = \"live\" }}]\n"
                ),
            )
        };
        let script = ind("flow.p");
        let decl = &script.indicators[0];
        let mut w = world(vec![server("a", false)]);
        // Not enabled: no class reads it.
        assert_eq!(w.indicator(&script, decl), Some(Vec::new()));
        w.plugins.push(flow);
        let ready = w.indicator(&script, decl).expect("it declares needs");
        assert_eq!(
            ready.iter().map(|r| r.class).collect::<Vec<_>>(),
            ["equity", "future"]
        );
        assert_eq!(ready[0].missing, [missing("depth", "live", &["a"])]);
        w.servers[0].on = true;
        assert_eq!(w.indicator(&script, decl).expect("needs")[0].missing, []);
        // A product needing itself is never served.
        let (cycle, layer) = layered("{ product = \"flow.p\", span = \"live\" }");
        assert_eq!(
            w.layer(&cycle, &layer)[0].missing,
            [missing("flow.p", "live", &[])]
        );
        assert_eq!(
            w.indicator(&ind("flow.q"), &ind("flow.q").indicators[0]),
            Some(Vec::new())
        );
    }

    #[test]
    fn needs_no_plugin_states_are_judged_on_each_class_they_name_or_are_read_at() {
        static BARS: [(InstrumentClass, DataProduct, Span); 2] = [
            (Equity, DataProduct::Bars, Span::History),
            (Index, DataProduct::Bars, Span::History),
        ];
        static ECONOMIC: [(DataProduct, Span); 1] = [(DataProduct::Economic, Span::History)];
        let server = |id, reads, unclassed, on| Server {
            id,
            name: id.to_uppercase(),
            reads,
            fills: &[],
            unclassed,
            metered: false,
            linked: on,
            on,
        };
        let need = |product: &str, class: Option<&str>| Need {
            product: product.into(),
            span: "history".into(),
            class: class.map(Into::into),
            fields: Vec::new(),
            back: Some("2023-06-01".into()),
            fresh: Some(taji_plugin::Fresh::Close),
            optional: false,
        };
        let mut w = world(vec![
            server("a", &BARS, &[], true),
            server("e", &[], &ECONOMIC, false),
        ]);
        let study = [
            need("bars", Some("equity")),
            need("economic", Some("equity")),
        ];
        assert_eq!(
            w.needs(&study),
            [Readiness {
                class: "equity",
                missing: vec![missing("economic", "history", &["e"])],
                sentence: "Needs economic calendar on equities: link E".into(),
                short: "Needs a source · E".into(),
            }]
        );
        assert_eq!(w.plan(&study[1], None).would, ["e"]);
        assert_eq!(w.plan(&study[0], None).asks, ["a"]);
        assert_eq!(w.plan(&study[0], None).would, Vec::<&str>::new());
        // A need on no class is judged on each class it is read at.
        let classes = |w: &World| {
            (w.needs(&[need("bars", None), need("economic", None)])
                .into_iter())
            .map(|r| (r.class, r.missing.len()))
            .collect::<Vec<_>>()
        };
        assert_eq!(classes(&w), [("equity", 1), ("index", 1)]);
        w.servers[1].on = true;
        assert_eq!(classes(&w), [("equity", 0), ("index", 0)]);
    }

    /// A provider linked with its data off is worded apart from one unlinked;
    /// every ready need names who is asked.
    #[test]
    fn the_sentence_says_link_or_turn_on_and_who_is_asked_and_short_names_two() {
        let (m, layer) = layered(DEPTH_LIVE);
        let mut off = server("off", false);
        off.linked = true;
        let w = world(vec![server("b", false), server("a", false), off]);
        let ready = w.layer(&m, &layer);
        assert_eq!(
            ready[0].sentence,
            "Needs order book on equities: link A or B or turn on OFF"
        );
        assert_eq!(
            ready[0].missing,
            [missing("depth", "live", &["a", "b", "off"])]
        );
        assert_eq!(ready[0].short, "Needs a source · A, B +1");
        let w = world(vec![server("a", true), server("b", true)]);
        assert_eq!(
            w.layer(&m, &layer)[0].sentence,
            "Ready: order book from A or B"
        );
        assert_eq!(w.layer(&m, &layer)[0].short, "Ready · A, B");
        assert_eq!(words::ready(&[]), "Ready");
        assert_eq!(words::few("Ready", &[]), "Ready");
    }

    /// Every core product has words of its own.
    #[test]
    fn every_data_product_has_words() {
        let all: Vec<DataProduct> = DataProduct::ALL.into_iter().chain(UNCLASSED).collect();
        let mut said: Vec<&str> = all.iter().map(|p| words::of(*p)).collect();
        assert!(said.iter().all(|w| !w.is_empty()), "{said:?}");
        said.sort_unstable();
        said.dedup();
        assert_eq!(said.len(), all.len());
    }

    /// A read gap's `would` names the unlinked providers that serve the need
    /// even where a linked one serves it too and failed.
    #[test]
    fn a_gap_names_who_would_serve_beside_a_linked_provider_that_failed() {
        let need = Need {
            product: "depth".into(),
            span: "live".into(),
            class: Some("equity".into()),
            fields: Vec::new(),
            back: None,
            fresh: None,
            optional: false,
        };
        let w = world(vec![server("failed", true), server("unlinked", false)]);
        assert_eq!(w.plan(&need, None).would, ["unlinked"]);
    }

    #[test]
    fn a_metered_provider_never_serves_a_product_fetch_does_not_buy() {
        static FLOW: [(InstrumentClass, DataProduct, Span); 1] =
            [(Opt, DataProduct::OptionFlow, Span::History)];
        let metered = |metered| Server {
            id: "m",
            name: "M".into(),
            reads: &FLOW,
            fills: &[],
            unclassed: &[],
            metered,
            linked: false,
            on: false,
        };
        let (m, layer) =
            layered("{ product = \"option_flow\", span = \"history\", class = \"option\" }");
        assert_eq!(
            world(vec![metered(true)]).layer(&m, &layer)[0].missing,
            [missing("option_flow", "history", &[])]
        );
        assert_eq!(
            world(vec![metered(false)]).layer(&m, &layer)[0].missing,
            [missing("option_flow", "history", &["m"])]
        );
    }

    /// A plugin's product is read at the span its sources read it at, not `history`.
    #[test]
    fn a_pane_reading_a_plugin_product_is_judged_at_its_span() {
        let (flow, _) = layered(DEPTH_LIVE);
        let pane = UiPane {
            kind: "flow.map".into(),
            label: "Map".into(),
            description: None,
            reads: vec!["/get/flow.p".into()],
            icon: None,
            page: false,
        };
        let mut w = world(vec![server("a", false)]);
        w.plugins.push(flow.clone());
        let ready = w.pane(&flow, &pane);
        assert_eq!(ready[0].class, "equity", "{ready:?}");
        assert_eq!(ready[0].missing, [missing("depth", "live", &["a"])]);
    }

    /// GEX levels read a future's chain as future options and an equity's or
    /// an index's as options, so who would serve it follows the chart.
    #[test]
    fn gex_levels_read_the_charts_option_class() {
        use InstrumentClass::FutureOption;
        static OPTION: [(InstrumentClass, DataProduct, Span); 1] =
            [(Opt, DataProduct::Chains, Span::History)];
        static FUTURE_OPTION: [(InstrumentClass, DataProduct, Span); 1] =
            [(FutureOption, DataProduct::Chains, Span::History)];
        let chains = |id, reads, class| Server {
            id,
            name: id.to_uppercase(),
            reads,
            fills: match class {
                Opt => &[(Opt, DataProduct::Chains, &["iv", "open_interest"])],
                _ => &[(FutureOption, DataProduct::Chains, &["iv", "open_interest"])],
            },
            unclassed: &[],
            metered: false,
            linked: false,
            on: false,
        };
        let gex = include_str!("../../../../../plugins/taji-gex/taji-plugin.toml");
        let w = World {
            shipped: Vec::new(),
            servers: vec![
                chains("opt", &OPTION, Opt),
                chains("fop", &FUTURE_OPTION, FutureOption),
            ],
            plugins: vec![Manifest::try_parse(gex).expect("parses")],
            written: Vec::new(),
        };
        for (symbol, class, would) in [
            ("future:NQZ26", "future_option", "fop"),
            ("equity:SPY", "option", "opt"),
            ("index:SPX", "option", "opt"),
        ] {
            let on = symbol
                .parse::<taji_brokerage::read::Subject>()
                .expect("a symbol");
            let plans = w.plans(None, &[w.need("taji-gex.levels")], on.class());
            assert_eq!(
                (plans.iter())
                    .map(|p| (p.need.product.as_str(), p.class, p.would.clone()))
                    .collect::<Vec<_>>(),
                [("chains", Some(class), vec![would])],
                "{symbol}"
            );
        }
    }

    /// `id`'s product `<id>.p`, read on equity at `history` by its own
    /// source and needing `needs`, with `rest` after it.
    fn sourced(id: &str, needs: &str, rest: &str) -> String {
        format!(
            "[[sources]]\nid = \"{id}\"\nreads = [{{ class = \"equity\", product = \"{id}.p\", span = \"history\" }}]\n\n[[products]]\nname = \"p\"\ndescription = \"P.\"\nshape = \"values\"\nneeds = [{needs}]\ncolumns = [{{ name = \"ts_utc\", type = \"int\" }}, {{ name = \"v\", type = \"float\" }}]\n{rest}"
        )
    }

    /// An `optional` need names its product for admission (Data5) and stays
    /// out of readiness: a product reading depth, and trades where served,
    /// is ready on depth alone, and missing depth names depth alone.
    #[test]
    fn an_optional_need_is_counted_and_not_in_readiness() {
        let m = manifest(
            "mine",
            &format!(
                "[grants]\nreads = [\"depth\", \"trades\"]\n\n{}",
                sourced(
                    "mine",
                    "{ product = \"depth\", span = \"live\" }, { product = \"trades\", span = \"live\", optional = true }",
                    ""
                )
            ),
        );
        assert_eq!(crate::plugin::process_admits(&m), Ok(()), "counted");
        let wire = serde_json::to_value(&m.products[0].needs).unwrap();
        assert_eq!(
            (wire[0].get("optional"), &wire[1]["optional"]),
            (None, &serde_json::json!(true)),
            "omitted when false"
        );
        let judged = |on: bool| {
            let ready = world(vec![server("a", on)]).product(&m, "mine.p");
            assert_eq!(ready.len(), 1, "{ready:?}");
            (ready[0].missing.clone(), ready[0].sentence.clone())
        };
        assert_eq!(judged(true), (vec![], "Ready: order book from A".into()));
        assert_eq!(judged(false).0, [missing("depth", "live", &["a"])]);
        assert!(!judged(false).1.contains("trades"), "{}", judged(false).1);
    }

    /// A written product leads with its `<id>@N`; it reads `<id>@N+1: checking`
    /// while a write of its id checks the version it would store, and `waiting for you`, to type its key or
    /// to sign in, while its `[sign_in]` is unlinked, its own source then
    /// missing it.
    #[test]
    fn a_written_product_names_its_version_and_reads_checking_and_waiting_for_you() {
        let m = manifest("mine", &sourced("mine", DEPTH_LIVE, ""));
        let writing = |checking: bool, unlinked| Writing {
            product: "mine.p".into(),
            name: "mine@2".into(),
            reach: None,
            checking: checking.then(|| "mine@3".into()),
            unlinked,
        };
        let judged = |on: bool, written: Vec<Writing>| {
            let w = World {
                written,
                ..world(vec![server("a", on)])
            };
            let ready = w.product(&m, "mine.p");
            assert_eq!(ready.len(), 1, "{ready:?}");
            (ready[0].missing.clone(), ready[0].sentence.clone())
        };
        let own = || missing("mine.p", "history", &["mine"]);
        let depth = || missing("depth", "live", &["a"]);
        assert_eq!(
            judged(true, vec![writing(false, None)]),
            (vec![], "mine@2: Ready: order book from A".into())
        );
        assert_eq!(
            judged(false, vec![writing(false, None)]),
            (
                vec![depth()],
                "mine@2: Needs order book on equities: link A".into()
            )
        );
        assert_eq!(
            judged(true, vec![writing(true, None)]),
            (vec![], "mine@3: checking".into())
        );
        assert_eq!(
            judged(true, vec![writing(false, Some(("mine", SignInKind::Key)))]),
            (
                vec![own()],
                "mine@2: waiting for you to type its key".into()
            )
        );
        assert_eq!(
            judged(false, vec![writing(false, Some(("mine", SignInKind::Key)))]),
            (
                vec![own(), depth()],
                "mine@2: waiting for you to type its key; Needs order book on equities: link A"
                    .into()
            )
        );
        assert_eq!(
            judged(true, vec![writing(true, Some(("mine", SignInKind::Key)))]),
            (vec![own()], "mine@3: checking".into())
        );
        // A product no written plugin seats says what it said.
        assert_eq!(
            judged(true, Vec::new()),
            (vec![], "Ready: order book from A".into())
        );
        // A browser sign-in has no key to type.
        let oauth = manifest(
            "mine",
            &sourced(
                "mine",
                DEPTH_LIVE,
                "\n[sign_in]\nkind = \"oauth\"\nhosts = [\"api.mine.example\"]\nauthorize = \"https://mine.example/authorize\"\ntoken = \"https://api.mine.example/token\"\ncallback = \"https://127.0.0.1:8182/cb\"\nclient_auth = \"basic\"\nseal = [{ url = \"https://api.mine.example/token\", fields = [\"/access_token\", \"/refresh_token\"] }]\n",
            ),
        );
        let w = World {
            written: vec![writing(false, Some(("mine", SignInKind::Oauth)))],
            ..world(vec![server("a", true)])
        };
        assert_eq!(
            w.product(&oauth, "mine.p")[0].sentence,
            "mine@2: waiting for you to sign in"
        );
    }

    /// `World::now` holds each seated written plugin's product with its
    /// `<id>@N`, the hosts it reaches and the version a write of its id checks.
    #[test]
    fn the_world_now_holds_each_written_product_its_version_and_its_check() {
        use crate::plugin::tests::{levels, of, written_at_two};
        let (wake, _) = crate::data::wake_lanes();
        let registry = super::super::Registry::new(&wake, None);
        let seat = |id: &str, origin| {
            (registry.seat(of(&levels(id)), None, None, origin)).expect("seated");
        };
        seat("mine", written_at_two());
        seat("bought", super::super::Origin::default());
        let now = || World::now(&registry).written;
        let mine = |checking: Option<&str>| Writing {
            product: "mine.levels".into(),
            name: "mine@2".into(),
            reach: Some(
                "Reaches a.example.com, b.example.com. New in mine@2: b.example.com.".into(),
            ),
            checking: checking.map(str::to_owned),
            unlinked: None,
        };
        assert_eq!(now(), [mine(None)]);
        let check = crate::written::Checking::on(&registry, "mine", 3);
        assert_eq!(
            now(),
            [mine(Some("mine@3"))],
            "it names the version it checks"
        );
        drop(check);
        assert_eq!(now(), [mine(None)]);
    }

    /// A plugin's own source is unlinked while its `[sign_in]` holds no key.
    #[test]
    fn a_keyed_plugins_own_source_is_unlinked_until_its_key_is_held() {
        let keyed = manifest(
            "waits",
            &sourced(
                "waits",
                "",
                "\n[sign_in]\nkind = \"key\"\nhosts = [\"api.waits.example\"]\n",
            ),
        );
        let own = ProviderId::register("waits").expect("a provider id");
        assert_eq!(unlinked(&keyed, &[]), Some(("waits", SignInKind::Key)));
        assert_eq!(unlinked(&keyed, &[own]), None);
        let keyless = manifest("waits", &sourced("waits", "", ""));
        assert_eq!(unlinked(&keyless, &[]), None);
    }

    #[test]
    fn a_pane_needs_its_routes_products_at_the_span_they_are_served() {
        static MEMBERS: [(InstrumentClass, DataProduct, Span); 1] =
            [(Index, DataProduct::Constituents, Span::Now)];
        let m = manifest("flow", "");
        let pane = UiPane {
            kind: "flow.map".into(),
            label: "Map".into(),
            description: None,
            reads: vec!["/get/constituents".into(), "/read/desks".into()],
            icon: None,
            page: false,
        };
        let members = |on| Server {
            id: "s",
            name: "S".into(),
            reads: &MEMBERS,
            fills: &[],
            unclassed: &[],
            metered: false,
            linked: on,
            on,
        };
        assert_eq!(
            world(vec![members(false)]).pane(&m, &pane),
            [Readiness {
                class: "index",
                missing: vec![missing("constituents", "now", &["s"])],
                sentence: "Needs index and fund members on indexes: link S".into(),
                short: "Needs a source · S".into(),
            }]
        );
        assert_eq!(world(vec![members(true)]).pane(&m, &pane)[0].missing, []);
    }
}
