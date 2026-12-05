//! What a plugin's layer, pane or indicator needs on each class it reads, and
//! which of its needs no linked, on provider serves there, each naming the
//! providers that would: `readiness` on `GET /read/plugins`, its index's
//! offers and the catalog's rows.
//!
//! A core need is served by a provider whose `Facts.reads` holds its class,
//! product and span and, where it names fields, whose `Facts.fills` for that
//! class and product holds each one or the inputs [`DERIVED`] computes it from
//! (a provider that declares no fills there serves no field). A need on a
//! plugin's product `<id>.<name>` is served while that plugin is enabled, its
//! sources read the product at the class and span, and the product's own
//! needs are served; a cycle never is. A metered provider never serves a
//! product `fetch` does not buy, since nothing else buys off it. Readiness is
//! linkage: a linked plan that refuses the read is ready here.

use schemars::JsonSchema;
use serde::Serialize;
use taji_brokerage::derived::DERIVED;
use taji_brokerage::{DataProduct, InstrumentClass};
use taji_plugin::vendor::Span;
use taji_plugin::{IndicatorDecl, Manifest, Need, ProductDecl, UiLayer, UiPane};
use taji_trading::hub::products;

/// One class a plugin reads, and its needs no linked, on provider serves there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(inline)]
pub struct Readiness {
    /// The chart's instrument class.
    pub class: &'static str,
    /// Each need no linked, on provider serves at its span; empty, it is ready.
    pub missing: Vec<Missing>,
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

/// A data provider as readiness reads it: its source's facts and whether it is linked with its data on.
pub struct Server {
    pub id: &'static str,
    pub reads: &'static [(InstrumentClass, DataProduct, Span)],
    pub fills: &'static [(InstrumentClass, DataProduct, &'static [&'static str])],
    pub metered: bool,
    pub on: bool,
}

/// What readiness is judged against: every data provider and the enabled plugins.
pub struct World {
    pub servers: Vec<Server>,
    pub plugins: Vec<Manifest>,
}

impl World {
    /// This build's providers, as `GET /read/data/coverage` lists them, the
    /// device's links and switches now, and `registry`'s enabled plugins.
    #[must_use]
    pub fn now(registry: &super::Registry) -> Self {
        let on = crate::entitlements::link::data_providers();
        let servers = (taji_trading::hub::capped().into_iter())
            .map(|(p, _)| Server {
                id: p.wire(),
                reads: products::reads(p),
                fills: products::fills(p),
                metered: products::metered(p),
                on: on.contains(&p),
            })
            .collect();
        Self {
            servers,
            plugins: registry.enabled_manifests(),
        }
    }

    /// The enabled plugin `id`.
    #[must_use]
    pub fn plugin(&self, id: &str) -> Option<&Manifest> {
        self.plugins.iter().find(|m| m.id == id)
    }

    /// `layer` of `m`: on each class `m`'s sources read its product at, what
    /// that product needs.
    #[must_use]
    pub fn layer(&self, m: &Manifest, layer: &UiLayer) -> Vec<Readiness> {
        let needs = product_of(m, &layer.product).map_or(&[][..], |p| &p.needs);
        let classes = (InstrumentClass::ALL.into_iter())
            .filter(|class| reads_at(m, &layer.product, *class, None))
            .collect();
        self.judged(m, classes, needs, &[layer.product.as_str()])
    }

    /// `pane` of `m`: what its `reads` routes' products need.
    #[must_use]
    pub fn pane(&self, m: &Manifest, pane: &UiPane) -> Vec<Readiness> {
        let needs: Vec<Need> = (pane.reads.iter())
            .filter_map(|route| self.routed(route))
            .collect();
        self.needing(m, &needs)
    }

    /// `decl` of `m` where it declares needs.
    #[must_use]
    pub fn indicator(&self, m: &Manifest, decl: &IndicatorDecl) -> Option<Vec<Readiness>> {
        (!decl.needs.is_empty()).then(|| self.needing(m, &decl.needs))
    }

    /// `needs` on each class one of them is read at.
    fn needing(&self, m: &Manifest, needs: &[Need]) -> Vec<Readiness> {
        let classes = (InstrumentClass::ALL.into_iter())
            .filter(|class| needs.iter().any(|need| self.read_on(m, need, *class)))
            .collect();
        self.judged(m, classes, needs, &[])
    }

    fn judged(
        &self,
        m: &Manifest,
        classes: Vec<InstrumentClass>,
        needs: &[Need],
        seen: &[&str],
    ) -> Vec<Readiness> {
        (classes.into_iter())
            .map(|class| {
                let mut missing = Vec::new();
                for need in needs {
                    self.missing(m, need, class, seen, &mut missing);
                }
                Readiness {
                    class: class.wire(),
                    missing,
                }
            })
            .collect()
    }

    /// A `GET /get/<product>` route's need: at `now` where a provider reads
    /// the product as a snapshot of now, else at `history`.
    fn routed(&self, route: &str) -> Option<Need> {
        let product = route.strip_prefix("/get/")?;
        let now = core(product).is_some_and(|p| {
            (self.servers.iter()).any(|s| s.reads.iter().any(|r| r.1 == p && r.2 == Span::Now))
        });
        Some(Need {
            product: product.to_string(),
            span: if now { "now" } else { "history" }.to_string(),
            class: None,
            fields: Vec::new(),
        })
    }

    /// Whether `need`, on the chart's class `class`, is read there: a plugin
    /// product its sources read at it, a core product a provider serves at
    /// it. A need on a class of its own names none.
    fn read_on(&self, m: &Manifest, need: &Need, class: InstrumentClass) -> bool {
        if need.class.is_some() {
            return false;
        }
        match (core(&need.product), span_of(&need.span)) {
            (Some(product), Some(span)) => (self.servers.iter())
                .any(|s| s.reads.contains(&(class, product, span)) && buys(s, product)),
            _ => self
                .owner(m, &need.product)
                .is_some_and(|o| reads_at(o, &need.product, class, Some(&need.span))),
        }
    }

    /// Adds to `missing` what of `need`, of `m` on the chart's class `class`,
    /// no linked, on provider serves; `seen` the plugin products above it.
    fn missing(
        &self,
        m: &Manifest,
        need: &Need,
        class: InstrumentClass,
        seen: &[&str],
        missing: &mut Vec<Missing>,
    ) {
        let at = (need.class.as_deref())
            .and_then(InstrumentClass::of_wire)
            .unwrap_or(class);
        let mut push = |providers: Vec<&'static str>| {
            let one = Missing {
                product: need.product.clone(),
                span: need.span.clone(),
                providers,
            };
            if !missing.contains(&one) {
                missing.push(one);
            }
        };
        if let (Some(product), Some(span)) = (core(&need.product), span_of(&need.span)) {
            let serving: Vec<&Server> = (self.servers.iter())
                .filter(|s| serves(s, at, product, span, &need.fields))
                .collect();
            if !serving.iter().any(|s| s.on) {
                let mut providers: Vec<&'static str> = serving.iter().map(|s| s.id).collect();
                providers.sort_unstable();
                push(providers);
            }
            return;
        }
        let owner = (self.owner(m, &need.product))
            .filter(|o| reads_at(o, &need.product, at, Some(&need.span)));
        match owner.and_then(|o| Some((o, product_of(o, &need.product)?))) {
            Some((o, decl)) if !seen.contains(&need.product.as_str()) => {
                let seen = [seen, &[need.product.as_str()]].concat();
                for inner in &decl.needs {
                    self.missing(o, inner, at, &seen, missing);
                }
            }
            _ => push(Vec::new()),
        }
    }

    /// The manifest whose product `product` is: `m`'s own, else an enabled plugin's.
    fn owner<'a>(&'a self, m: &'a Manifest, product: &str) -> Option<&'a Manifest> {
        let id = product.split_once('.')?.0;
        if m.id == id {
            return Some(m);
        }
        self.plugin(id)
    }
}

/// A core product's word read back; `None` for a plugin's.
fn core(word: &str) -> Option<DataProduct> {
    DataProduct::ALL.into_iter().find(|p| p.wire() == word)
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
    s.reads.contains(&(class, product, span))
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

#[cfg(test)]
mod tests {
    use super::*;
    use InstrumentClass::{Equity, Index, Option as Opt};

    const DEPTH: (InstrumentClass, DataProduct, Span) = (Equity, DataProduct::Depth, Span::Live);

    fn server(id: &'static str, on: bool) -> Server {
        Server {
            id,
            reads: &[DEPTH],
            fills: &[],
            metered: false,
            on,
        }
    }

    fn manifest(id: &str, body: &str) -> Manifest {
        Manifest::parse(&format!(
            "id = \"{id}\"\nname = \"{id}\"\nversion = \"0.1.0\"\ntaji = \">=0.1, <0.2\"\n\n[process]\nrun = [\"{id}\"]\n{body}"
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
            servers,
            plugins: Vec::new(),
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
                    missing: Vec::new()
                },
                Readiness {
                    class: "future",
                    missing: vec![missing("depth", "live", &[])]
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

    #[test]
    fn a_field_is_served_where_the_provider_fills_it_or_its_inputs() {
        static CHAINS: [(InstrumentClass, DataProduct, Span); 1] =
            [(Opt, DataProduct::Chains, Span::History)];
        let chains = |id, fills, on| Server {
            id,
            reads: &CHAINS,
            fills,
            metered: false,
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
                    "\n[[kernel.indicators]]\nname = \"cvd\"\nsource = \"cvd.ts\"\nneeds = [{{ product = \"{product}\", span = \"live\" }}]\n"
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
    fn a_metered_provider_never_serves_a_product_fetch_does_not_buy() {
        static FLOW: [(InstrumentClass, DataProduct, Span); 1] =
            [(Opt, DataProduct::OptionFlow, Span::History)];
        let metered = |metered| Server {
            id: "m",
            reads: &FLOW,
            fills: &[],
            metered,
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

    #[test]
    fn a_pane_needs_its_routes_products_at_the_span_they_are_served() {
        static MEMBERS: [(InstrumentClass, DataProduct, Span); 1] =
            [(Index, DataProduct::Constituents, Span::Now)];
        let m = manifest("flow", "");
        let pane = UiPane {
            kind: "flow.map".into(),
            label: "Map".into(),
            reads: vec!["/get/constituents".into(), "/read/desks".into()],
            icon: None,
        };
        let members = |on| Server {
            id: "s",
            reads: &MEMBERS,
            fills: &[],
            metered: false,
            on,
        };
        assert_eq!(
            world(vec![members(false)]).pane(&m, &pane),
            [Readiness {
                class: "index",
                missing: vec![missing("constituents", "now", &["s"])]
            }]
        );
        assert_eq!(world(vec![members(true)]).pane(&m, &pane)[0].missing, []);
    }
}
