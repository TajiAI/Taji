//! The catalog: every part a desk is composed of, one [`CatalogRow`] per
//! indicator, layer, pane, product, playbook and plugin, folded per read off
//! where each kind lives: the indicator host, the core pane table below, the
//! routes' product rows, the enabled plugins' manifests and the shipped
//! playbooks. Each row's `readiness` is [`World`]'s, the one resolver.
//! `GET /read/catalog` and a Desk's catalog answer it.

use std::path::Path;

use schemars::{JsonSchema, Schema};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use taji_brokerage::DataProduct;
use taji_indicators_host::IndicatorHost;
use taji_indicators_host::customs::Version;
use taji_pane_layout::persist::PaneKindRecord;
use taji_plugin::{Manifest, Need};

use crate::indicators::watch_columns;
use crate::playbooks::Parsed;
use crate::plugin::readiness::{Readiness, UNCLASSED, World, words};
use crate::plugin::{PluginSource, Registry};
use crate::wire::routes;

/// One part a desk can be composed of.
#[derive(Serialize, JsonSchema)]
pub struct CatalogRow {
    /// Unique within its kind: an indicator's `definition` (`name@<version>`,
    /// a plugin's script's bare `name`, a Desk custom's `name@<N>`), a layer's
    /// or plugin pane's `<plugin>.<word>`, a core pane's kind, a product's
    /// word, a playbook's id, a plugin's id.
    pub id: String,
    pub kind: Kind,
    /// The word a list shows.
    pub title: String,
    /// What it is, one sentence; empty where nothing says.
    pub about: String,
    pub origin: Origin,
    /// The id of the plugin that adds it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub plugin: Option<String>,
    /// That plugin's version.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub version: Option<String>,
    /// What data it reads.
    pub needs: Vec<Need>,
    /// What it also reads when served; readiness judges `needs` alone.
    pub uses: Vec<Need>,
    /// On each class `needs` are read at, those no linked, on provider serves; empty where it reads none.
    pub readiness: Vec<Readiness>,
    /// An indicator's or layer's settings, a pane's props, a product's query words, a playbook's params, as a JSON Schema.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Schema")]
    pub schema: Option<Schema>,
    /// Whether a study on the Desk tested it: an indicator or layer row of a Desk's catalog.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "crate::badge::Badge")]
    pub badge: Option<crate::badge::Badge>,
    /// An indicator's or layer's face, what `add_indicator` binds.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Indicator")]
    pub indicator: Option<Indicator>,
    /// A product's columns; `null` for a core product its route types none of.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<Vec<Column>>")]
    pub columns: Option<Option<Vec<Column>>>,
    /// A layer's: whether some source reads its product `live`; false, a history-only product, whose stream the hub refuses.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "bool")]
    pub streams: Option<bool>,
    /// A playbook's: whether it has a `## Desk`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "bool")]
    pub desk: Option<bool>,
    /// A pane's: whether `write {from: "<id>"}` starts a written plugin from it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "bool")]
    pub forkable: Option<bool>,
    /// A Desk's own indicator or saved playbook, on its one-row read: its source, a playbook's `null`.
    #[serde(flatten)]
    pub authored: Option<Authored>,
}

/// `GET /read/catalog`: the rows asked for.
#[derive(Serialize, JsonSchema)]
pub struct CatalogRows {
    pub rows: Vec<CatalogRow>,
}

/// What a row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(rename = "CatalogKind")]
pub enum Kind {
    Indicator,
    /// A plugin's chart layer, bound as an indicator.
    Layer,
    Pane,
    /// A data product, read at `GET /get/<id>`.
    Product,
    Playbook,
    Plugin,
}

impl Kind {
    /// In the order a catalog lists them.
    pub const ALL: [Self; 6] = [
        Self::Indicator,
        Self::Layer,
        Self::Pane,
        Self::Product,
        Self::Playbook,
        Self::Plugin,
    ];

    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Indicator => "indicator",
            Self::Layer => "layer",
            Self::Pane => "pane",
            Self::Product => "product",
            Self::Playbook => "playbook",
            Self::Plugin => "plugin",
        }
    }

    #[must_use]
    pub fn of(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.word() == word)
    }
}

/// Where a part comes from: a catalog row, a playbook, a figure a custom computed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    /// The kernel's, or a plugin's built into or shipped with this build.
    Taji,
    /// A plugin's from `TAJI_PLUGINS` or installed.
    Plugin,
    /// Written on this Desk, whoever typed it, or a written plugin's, on this machine.
    Yours,
}

/// One column of a product's rows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "CatalogColumn")]
pub struct Column {
    /// The column's name in each row.
    pub name: String,
    /// Its type's word.
    #[serde(rename = "type")]
    pub kind: String,
    /// Whether a row may hold no value there.
    pub nullable: bool,
    /// Whether a watchlist takes it as a column of this product.
    pub watch: bool,
}

/// An indicator or layer as `add_indicator` binds it.
#[derive(Serialize, JsonSchema)]
pub struct Indicator {
    /// The kernel's name, which a plugin keys on.
    pub name: String,
    /// The legend's name.
    pub short: String,
    /// The group the Indicators list files it under: `Plugins` for a layer, `My scripts` for a Desk's own.
    pub category: String,
    /// Whether it draws over the price or in its own pane.
    pub pane: IndicatorPane,
    /// Its parameters at their defaults, an object of the parameters' own values.
    pub defaults: Value,
    /// The outputs in column order.
    pub plots: Vec<IndicatorPlot>,
}

/// A Desk's own indicator or playbook as its author wrote it.
#[derive(Serialize, JsonSchema)]
pub struct Authored {
    /// The script's Rust source, a playbook's file text.
    pub source: String,
    /// The expected answers this version of an indicator was held to; absent with none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub expected: Vec<crate::expected::IndicatorAnswer>,
}

/// Where an indicator draws.
#[derive(Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum IndicatorPane {
    /// Over the price.
    Overlay,
    /// In a pane of its own.
    Subplot,
}

impl IndicatorPane {
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Overlay => "overlay",
            Self::Subplot => "subplot",
        }
    }
}

impl From<taji_indicators::defs::Pane> for IndicatorPane {
    fn from(pane: taji_indicators::defs::Pane) -> Self {
        match pane {
            taji_indicators::defs::Pane::Overlay => Self::Overlay,
            taji_indicators::defs::Pane::Own => Self::Subplot,
        }
    }
}

/// One output of an indicator.
#[derive(Serialize, JsonSchema)]
pub struct IndicatorPlot {
    /// The output's name, the stream's own.
    pub name: String,
    /// The word the Data window shows for it.
    pub title: String,
    /// What it draws as, a `get/indicators` kind.
    pub kind: PlotKind,
    /// Its colour, `#rrggbb` or `#rrggbbaa`.
    pub color: String,
    /// The palette of a painted output; absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub colors: Option<Vec<String>>,
    /// `true` where a script computes the colour, in place of `colors`; absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub computed: Option<bool>,
    /// A `char` plot's character; absent on any other.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub char: Option<String>,
    /// A `marker` plot's shape; absent on any other.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shape: Option<String>,
    /// A `char` or `marker` plot's place against its value; absent on any other.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
}

/// What an output draws as.
#[derive(Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlotKind {
    Line,
    LineBreaks,
    Step,
    StepBreaks,
    StepDiamonds,
    Histogram,
    Cross,
    Area,
    AreaBreaks,
    Columns,
    Circles,
    Char,
    Arrow,
    Candle,
    Bar,
    Bgcolor,
    Barcolor,
    Marker,
    Levels,
}

impl From<taji_indicators::defs::Kind> for PlotKind {
    fn from(kind: taji_indicators::defs::Kind) -> Self {
        use taji_indicators::defs::Kind;
        match kind {
            Kind::Line => Self::Line,
            Kind::LineBreaks => Self::LineBreaks,
            Kind::Step => Self::Step,
            Kind::StepBreaks => Self::StepBreaks,
            Kind::StepDiamonds => Self::StepDiamonds,
            Kind::Histogram => Self::Histogram,
            Kind::Cross => Self::Cross,
            Kind::Area => Self::Area,
            Kind::AreaBreaks => Self::AreaBreaks,
            Kind::Columns => Self::Columns,
            Kind::Circles => Self::Circles,
        }
    }
}

impl From<&taji_indicators::manifest::Plot> for PlotKind {
    fn from(plot: &taji_indicators::manifest::Plot) -> Self {
        use taji_indicators::manifest::Plot;
        match plot {
            Plot::Line(_) => Self::Line,
            Plot::LineBreaks(_) => Self::LineBreaks,
            Plot::Step(_) => Self::Step,
            Plot::StepBreaks(_) => Self::StepBreaks,
            Plot::StepDiamonds(_) => Self::StepDiamonds,
            Plot::Histogram(_) => Self::Histogram,
            Plot::Cross(_) => Self::Cross,
            Plot::Area(_) => Self::Area,
            Plot::AreaBreaks(_) => Self::AreaBreaks,
            Plot::Columns(_) => Self::Columns,
            Plot::Circles(_) => Self::Circles,
            Plot::Char(_) => Self::Char,
            Plot::Arrow(_) => Self::Arrow,
            Plot::Candle(_) => Self::Candle,
            Plot::Bar(_) => Self::Bar,
            Plot::Bgcolor(_) => Self::Bgcolor,
            Plot::Barcolor(_) => Self::Barcolor,
            Plot::Marker { .. } => Self::Marker,
            Plot::Levels { .. } => Self::Levels,
        }
    }
}

/// A catalog read's query: the kinds asked for and the words it is ranked by.
pub struct Asked {
    pub kinds: Vec<Kind>,
    pub q: String,
}

impl Asked {
    /// `kind=<k[,k]>&q=<words>`; no `kind` is every kind.
    ///
    /// # Errors
    /// The sentence naming a `kind` word that is none.
    pub fn of(query: &str) -> Result<Self, String> {
        let word = |key| {
            crate::tree::word(query, key).map(|v| taji_trading::unescape(&v.replace('+', " ")))
        };
        let kinds = match word("kind") {
            None => Kind::ALL.to_vec(),
            Some(list) => (list.split(','))
                .map(|k| {
                    Kind::of(k).ok_or_else(|| {
                        let all: Vec<&str> = Kind::ALL.iter().map(|k| k.word()).collect();
                        format!("kind {k} is none of {}", all.join(", "))
                    })
                })
                .collect::<Result<_, _>>()?,
        };
        Ok(Self {
            kinds,
            q: word("q").unwrap_or_default(),
        })
    }

    /// `rows` of the kinds asked for, kept in order; with `q`, those sharing a
    /// word with it, best ten first: 3 per query word in the id or title, 1
    /// per one in `about`, ties in catalog order.
    #[must_use]
    pub fn answer(&self, rows: Vec<CatalogRow>) -> Vec<CatalogRow> {
        let rows = rows
            .into_iter()
            .filter(|row| self.kinds.contains(&row.kind));
        let asked = crate::wire::words(&self.q);
        if asked.is_empty() {
            return rows.collect();
        }
        let found = |text: &str| {
            let have = crate::wire::words(text);
            asked.iter().filter(|word| have.contains(*word)).count()
        };
        let mut scored: Vec<(usize, CatalogRow)> = rows
            .filter_map(|row| {
                let score = 3 * found(&format!("{} {}", row.id, row.title)) + found(&row.about);
                (score > 0).then_some((score, row))
            })
            .collect();
        scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        scored.into_iter().take(10).map(|(_, row)| row).collect()
    }
}

/// What the rows are folded off.
pub struct Parts<'a> {
    pub host: &'a IndicatorHost,
    pub registry: &'a Registry,
    pub world: World,
}

impl Parts<'_> {
    /// Every row of `kinds`, in [`Kind::ALL`]'s order.
    #[must_use]
    pub fn rows(&self, kinds: &[Kind]) -> Vec<CatalogRow> {
        let seated = self.registry.seated();
        let mut rows = Vec::new();
        for kind in Kind::ALL.into_iter().filter(|k| kinds.contains(k)) {
            match kind {
                Kind::Indicator => rows.extend(self.indicators(&seated)),
                Kind::Layer => rows.extend(self.layers(&seated)),
                Kind::Pane => rows.extend(self.panes(&seated)),
                Kind::Product => rows.extend(self.products(&seated)),
                Kind::Playbook => rows.extend(playbooks(&self.world)),
                Kind::Plugin => rows.extend(self.plugins(&seated)),
            }
        }
        rows
    }

    /// The row of `kind` named `id`: an indicator by `name` or
    /// `name@<version>`, as `add_indicator` takes it; any other by its id.
    #[must_use]
    pub fn one(&self, kind: Kind, id: &str) -> Option<CatalogRow> {
        let seated = self.registry.seated();
        match kind {
            Kind::Indicator => (self.host.def(id))
                .and_then(|def| self.host.defs().find(|(d, _)| d.name == def.name))
                .map(|(def, plugin)| self.def_row(def, plugin, &seated))
                .or_else(|| {
                    let (version, plugin) = self.host.script(id)?;
                    self.script_row(&version, &plugin, &seated)
                }),
            Kind::Layer => (self.host.layer(id)).map(|layer| self.layer_row(&layer, &seated)),
            _ => self.rows(&[kind]).into_iter().find(|row| row.id == id),
        }
    }

    /// The native definitions' rows, then each plugin's script's.
    fn indicators(&self, seated: &Seated) -> Vec<CatalogRow> {
        let scripts = self.host.scripts();
        let defs: Vec<CatalogRow> = (self.host.defs())
            .map(|(def, plugin)| self.def_row(def, plugin, seated))
            .collect();
        defs.into_iter()
            .chain(
                (scripts.iter()).filter_map(|(v, owner)| self.script_row(v, &owner.plugin, seated)),
            )
            .collect()
    }

    /// Each enabled plugin's chart layers.
    fn layers(&self, seated: &Seated) -> Vec<CatalogRow> {
        (self.host.layers().iter())
            .filter(|(_, owner)| (owner.enabled)().is_ok())
            .map(|(layer, _)| self.layer_row(layer, seated))
            .collect()
    }

    /// The core kinds, then each enabled plugin's `[[ui.panes]]`.
    fn panes(&self, seated: &Seated) -> Vec<CatalogRow> {
        let core = CORE_PANES.iter().map(|kind| {
            let pane = core_pane(kind).expect("a core kind");
            let needs = pane.needs(&self.world);
            CatalogRow {
                readiness: self.world.needs(&needs),
                needs,
                uses: pane.uses(&self.world),
                schema: crate::stock_panes::schema(&crate::stock_panes::word(kind)),
                forkable: Some(
                    crate::written::builtin::builtin(&crate::stock_panes::word(kind)).is_some(),
                ),
                ..row(
                    crate::stock_panes::word(kind),
                    Kind::Pane,
                    pane.title,
                    pane.about,
                )
            }
        });
        let plugin = self.world.plugins.iter().flat_map(|m| {
            (m.ui.iter().flat_map(|ui| &ui.panes)).map(move |decl| CatalogRow {
                needs: (decl.reads.iter())
                    .filter_map(|route| self.world.routed(route))
                    .collect(),
                readiness: self.world.pane(m, decl),
                schema: crate::stock_panes::schema(&decl.kind),
                forkable: Some(false),
                ..owned(
                    seated,
                    &m.id,
                    row(
                        decl.kind.clone(),
                        Kind::Pane,
                        &decl.label,
                        decl.description.as_deref().unwrap_or_default(),
                    ),
                )
            })
        });
        core.chain(plugin).collect()
    }

    /// Each core product, then each enabled plugin's, off its route's row.
    fn products(&self, seated: &Seated) -> Vec<CatalogRow> {
        let core = (DataProduct::ALL.into_iter().chain(UNCLASSED)).filter_map(|product| {
            let route = routes::core_product(product.wire())?;
            let needs: Vec<Need> = self.world.routed(&route.route).into_iter().collect();
            Some(CatalogRow {
                readiness: self.world.needs(&needs),
                needs,
                schema: route.schema.clone(),
                columns: Some(routes::product_columns(product).map(|schema| {
                    let watch = watch_columns(product.wire());
                    (schema.fields().iter())
                        .map(|f| Column {
                            name: f.name().clone(),
                            kind: f.data_type().to_string(),
                            nullable: f.is_nullable(),
                            watch: watch.contains(f.name()),
                        })
                        .collect()
                })),
                ..row(
                    product.wire().to_owned(),
                    Kind::Product,
                    &titled(words::of(product)),
                    about(product),
                )
            })
        });
        let plugin = self.world.plugins.iter().flat_map(|m| {
            m.products.iter().map(move |decl| {
                let route = routes::plugin_product(m, decl);
                let id = format!("{}.{}", m.id, decl.name);
                let watch = watch_columns(&id);
                CatalogRow {
                    needs: decl.needs.clone(),
                    readiness: self.world.product(m, &id),
                    schema: route.schema,
                    columns: Some(Some(
                        (decl.columns.iter())
                            .map(|c| Column {
                                name: c.name.clone(),
                                kind: json!(c.r#type).as_str().unwrap_or_default().to_owned(),
                                nullable: c.nullable,
                                watch: watch.contains(&c.name),
                            })
                            .collect(),
                    )),
                    ..owned(
                        seated,
                        &m.id,
                        row(
                            id.clone(),
                            Kind::Product,
                            &titled(&decl.name),
                            &route.summary,
                        ),
                    )
                }
            })
        });
        core.chain(plugin).collect()
    }

    /// Each enabled plugin.
    fn plugins(&self, seated: &Seated) -> Vec<CatalogRow> {
        (self.world.plugins.iter())
            .map(|m: &Manifest| {
                owned(
                    seated,
                    &m.id,
                    row(
                        m.id.clone(),
                        Kind::Plugin,
                        &m.name,
                        m.about.as_deref().unwrap_or_default(),
                    ),
                )
            })
            .collect()
    }

    /// A native definition's row, its needs `plugin`'s manifest row's for it.
    fn def_row(
        &self,
        def: &'static taji_indicators::defs::Def,
        plugin: &str,
        seated: &Seated,
    ) -> CatalogRow {
        use taji_indicators::defs::Paint;
        let declared = self
            .world
            .plugin(plugin)
            .and_then(|m| Some((m, m.indicators.iter().find(|i| i.name == def.name)?)));
        let plots = (def.plots.iter().enumerate())
            .map(|(i, plot)| {
                let palette = def.paints.iter().find_map(|paint| match paint {
                    Paint::Plot { plot, colors, .. } if *plot == i => Some(colors),
                    _ => None,
                });
                IndicatorPlot {
                    name: plot.name.to_string(),
                    title: plot.title.to_string(),
                    kind: plot.kind.into(),
                    color: plot.color.to_string(),
                    colors: palette.map(|colors| colors.iter().map(|c| (*c).to_string()).collect()),
                    computed: None,
                    char: None,
                    shape: None,
                    at: None,
                }
            })
            .collect();
        CatalogRow {
            needs: declared.map_or_else(Vec::new, |(_, decl)| decl.needs.clone()),
            readiness: (declared.and_then(|(m, decl)| self.world.indicator(m, decl)))
                .unwrap_or_default(),
            schema: Some(schema(taji_indicators_host::settings::schema(def))),
            indicator: Some(Indicator {
                name: def.name.to_string(),
                short: def.short.to_string(),
                category: def.category.to_string(),
                pane: def.pane.into(),
                defaults: (def.defaults)(),
                plots,
            }),
            ..owned(
                seated,
                plugin,
                row(def.id(), Kind::Indicator, def.title, def.description),
            )
        }
    }

    /// A plugin's script's row, under its declared category, else its
    /// plugin, its id the bare name: a chart on it follows the plugin, never
    /// a Desk custom of its name.
    fn script_row(&self, version: &Version, plugin: &str, seated: &Seated) -> Option<CatalogRow> {
        let declared = (self.world.plugin(plugin))
            .and_then(|m| Some((m, m.indicators.iter().find(|i| *i.name == *version.name)?)));
        let category = (declared.and_then(|(_, decl)| decl.category.as_deref())).unwrap_or(plugin);
        version.manifest.as_ref()?;
        let row = custom_row(version, category)?;
        Some(CatalogRow {
            about: (declared.and_then(|(_, decl)| decl.description.clone())).unwrap_or_default(),
            needs: declared.map_or_else(Vec::new, |(_, decl)| decl.needs.clone()),
            readiness: (declared.and_then(|(m, decl)| self.world.indicator(m, decl)))
                .unwrap_or_default(),
            ..owned(seated, plugin, row)
        })
    }

    /// A plugin layer's row: its product's words, then its `style` rows.
    fn layer_row(&self, layer: &taji_indicators_host::Layer, seated: &Seated) -> CatalogRow {
        let id = &layer.decl.id;
        let plugin = id.split_once('.').map_or(id.as_str(), |(plugin, _)| plugin);
        let manifest = self.world.plugin(plugin);
        let model = layer.model.as_deref().unwrap_or_default();
        let first = model.find(". ").map_or(model, |end| &model[..=end]);
        CatalogRow {
            needs: (manifest.and_then(|m| {
                let name = layer.decl.product.strip_prefix(&format!("{}.", m.id))?;
                m.products.iter().find(|p| p.name == name)
            }))
            .map_or_else(Vec::new, |p| p.needs.clone()),
            readiness: manifest.map_or_else(Vec::new, |m| self.world.layer(m, &layer.decl)),
            streams: Some(manifest.is_some_and(|m| self.world.streams(m, &layer.decl.product))),
            schema: Some(schema(layer.schema())),
            indicator: Some(Indicator {
                name: id.clone(),
                short: layer.decl.label.clone(),
                category: "Plugins".into(),
                pane: IndicatorPane::Overlay,
                defaults: layer.defaults(),
                plots: Vec::new(),
            }),
            ..owned(
                seated,
                plugin,
                row(id.clone(), Kind::Layer, &layer.decl.label, first),
            )
        }
    }
}

/// A Desk's own script's row, or a plugin's script's under `category`, off
/// its manifest: `yours`, its id the bare name, so a binding on it follows the
/// seated version; one held on no manifest has neither `indicator` nor
/// `schema`, its `about` why it did not compile.
#[must_use]
pub fn custom_row(version: &Version, category: &str) -> Option<CatalogRow> {
    use taji_indicators::manifest::{ManifestPane, Plot};
    let Some(manifest) = version.manifest.as_ref() else {
        let about = (version.held.as_deref()).unwrap_or("Seated version did not compile.");
        return Some(CatalogRow {
            origin: Origin::Yours,
            ..row(version.name.clone(), Kind::Indicator, &version.name, about)
        });
    };
    let plots = (manifest.outputs())
        .map(|(name, plot)| {
            let output = crate::indicators::script_output(&name, plot);
            let mut row = IndicatorPlot {
                name: output.name,
                title: output.title,
                kind: PlotKind::from(plot),
                color: output.color,
                colors: None,
                computed: None,
                char: None,
                shape: None,
                at: None,
            };
            if output.computed {
                row.computed = Some(true);
            } else if output.painted {
                row.colors = Some(output.colors);
            }
            match plot {
                Plot::Char(glyph) => {
                    row.char = Some(glyph.char.clone());
                    row.at = Some(glyph.at.clone());
                }
                Plot::Marker { shape, at } => {
                    row.shape = Some(shape.clone());
                    row.at = Some(at.clone());
                }
                _ => {}
            }
            row
        })
        .collect();
    Some(CatalogRow {
        origin: Origin::Yours,
        schema: Some(schema(taji_indicators_host::settings::custom_schema(
            manifest,
        ))),
        indicator: Some(Indicator {
            name: version.name.clone(),
            short: manifest.name.clone(),
            category: category.to_owned(),
            pane: match manifest.pane {
                ManifestPane::Own => IndicatorPane::Subplot,
                ManifestPane::Price => IndicatorPane::Overlay,
            },
            defaults: manifest.params(&Value::Null).unwrap_or_default(),
            plots,
        }),
        ..row(version.name.clone(), Kind::Indicator, &manifest.name, "")
    })
}

/// Each shipped playbook.
fn playbooks(world: &World) -> Vec<CatalogRow> {
    (crate::playbooks::shipped())
        .map(|p| playbook_row(p, world, Origin::Taji))
        .collect()
}

/// A playbook's row: `about` its question, `schema` its params, `desk`
/// whether it has a `## Desk`.
fn playbook_row(p: &Parsed, world: &World, origin: Origin) -> CatalogRow {
    let entry = p.entry(world, origin);
    let properties: serde_json::Map<String, Value> = (entry.params.iter())
        .map(|(name, param)| {
            let mut property = serde_json::Map::new();
            if let Some(about) = &param.about {
                property.insert("description".into(), json!(about));
            }
            if let Some(default) = &param.default {
                property.insert("default".into(), default.clone());
            }
            (name.clone(), Value::Object(property))
        })
        .collect();
    let required: Vec<&String> = (entry.params.iter())
        .filter(|(_, param)| param.default.is_none())
        .map(|(name, _)| name)
        .collect();
    CatalogRow {
        origin,
        schema: Some(schema(json!({
            "type": "object",
            "additionalProperties": false,
            "properties": properties,
            "required": required,
        }))),
        desk: Some(p.prose.desk.is_some()),
        needs: entry.needs.clone(),
        readiness: entry.readiness.clone(),
        ..row(
            entry.id.clone(),
            Kind::Playbook,
            &titled(&entry.id),
            &entry.question,
        )
    }
}

/// The playbooks a Desk saved under `dir`, `yours`, by id.
#[must_use]
pub fn saved_playbooks(dir: &Path, world: &World) -> Vec<CatalogRow> {
    (crate::playbooks::saved(dir).iter())
        .map(|p| playbook_row(p, world, Origin::Yours))
        .collect()
}

/// The playbook `id` the Desk saved under `dir`, at its seated version, or
/// `<id>@<N>` at version `N`, with its file's text as `source`.
#[must_use]
pub fn saved_playbook(dir: &Path, id: &str, world: &World) -> Option<CatalogRow> {
    let (id, n) = match id.split_once('@') {
        Some((id, n)) => (
            id,
            Some(n.parse::<u32>().ok().filter(|v| v.to_string() == n)?),
        ),
        None => (id, None),
    };
    let p = crate::playbooks::saved_at(dir, id, n)?;
    Some(CatalogRow {
        authored: Some(Authored {
            source: p.written().text(),
            expected: Vec::new(),
        }),
        ..playbook_row(&p, world, Origin::Yours)
    })
}

/// A row of the kernel's with nothing but its words.
fn row(id: String, kind: Kind, title: &str, about: &str) -> CatalogRow {
    CatalogRow {
        id,
        kind,
        title: title.to_owned(),
        about: about.to_owned(),
        origin: Origin::Taji,
        plugin: None,
        version: None,
        needs: Vec::new(),
        uses: Vec::new(),
        readiness: Vec::new(),
        schema: None,
        badge: None,
        indicator: None,
        columns: None,
        streams: None,
        desk: None,
        forkable: None,
        authored: None,
    }
}

/// `need` streamed: `live`.
fn live(product: &str) -> Need {
    Need {
        product: product.to_owned(),
        span: "live".to_owned(),
        class: None,
        fields: Vec::new(),
        back: None,
        fresh: None,
        optional: false,
    }
}

/// `word` as a title: `_` and `-` as spaces, its first letter capital.
pub(crate) fn titled(word: &str) -> String {
    let spaced = word.replace(['_', '-'], " ");
    let mut chars = spaced.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

fn schema(schema: Value) -> Schema {
    Schema::try_from(schema).expect("a catalog schema is an object")
}

/// Each seated plugin's id, version and how it came.
type Seated = [(String, String, PluginSource)];

/// `row` as `plugin` adds it: `taji` where this build added it, `yours`
/// where it was written on this machine.
fn owned(seated: &Seated, plugin: &str, row: CatalogRow) -> CatalogRow {
    let seat = seated.iter().find(|(id, _, _)| id == plugin);
    CatalogRow {
        origin: match seat {
            Some((_, _, PluginSource::Build)) => Origin::Taji,
            Some((_, _, PluginSource::Written)) => Origin::Yours,
            _ => Origin::Plugin,
        },
        plugin: Some(plugin.to_owned()),
        version: seat.map(|(_, version, _)| version.clone()),
        ..row
    }
}

/// A core product as the catalog tells a person what it is; its route's
/// summary is the agent's.
const fn about(product: DataProduct) -> &'static str {
    match product {
        DataProduct::Bars => "Open, high, low, close and volume, bar by bar.",
        DataProduct::Trades => "Every trade printed, with its price, size and time.",
        DataProduct::Quotes => "The latest bid, ask and last price.",
        DataProduct::Depth => "Bid and ask sizes at each price.",
        DataProduct::Chains => {
            "Every option on an underlying by expiry and strike, with its quote."
        }
        DataProduct::CorporateActions => "Splits, dividends and other corporate actions.",
        DataProduct::News => "News stories for a symbol or the whole market.",
        DataProduct::Screener => "The day's top movers and ready-made scans.",
        DataProduct::Fundamentals => "A company's financial statements and key ratios.",
        DataProduct::Earnings => "Earnings dates and results.",
        DataProduct::Filings => "Every SEC filing a company made.",
        DataProduct::FilingSections => {
            "A filing's sections and text, and what changed since the last one."
        }
        DataProduct::InsiderTrades => {
            "Buys and sales by a company's officers, directors and large holders."
        }
        DataProduct::Holdings => "What each fund held at quarter end, from its 13F filings.",
        DataProduct::OwnershipStakes => "Stakes of 5% or more, from Schedule 13D and 13G filings.",
        DataProduct::ExecutiveComp => "What a company paid its top executives each year.",
        DataProduct::PoliticalTrades => "Trades members of Congress disclosed.",
        DataProduct::Estimates => {
            "Analysts' revenue, profit and EPS estimates for the quarters and years ahead."
        }
        DataProduct::Ratings => "Analysts' upgrades, downgrades and price target changes.",
        DataProduct::Transcripts => "A company's earnings calls, and what was said on each.",
        DataProduct::Search => "Find symbols by name, ticker or exchange.",
        DataProduct::Statistics => {
            "Open interest, settlement prices and other figures an exchange publishes."
        }
        DataProduct::Imbalance => "Shares waiting to trade at the opening or closing auction.",
        DataProduct::Status => "Halts, pauses and resumptions as the exchange announces them.",
        DataProduct::Instrument => {
            "Order rules for a symbol: tick size, point value and minimum quantity."
        }
        DataProduct::Details => "A symbol's profile, contract terms and key statistics.",
        DataProduct::Series => "Tables you or your agent registered, read like any other data.",
        DataProduct::Economic => "Economic releases like CPI and jobs, by date.",
        DataProduct::Ipos => "Upcoming and recent IPOs by listing day.",
        DataProduct::IndexDaily => "Daily history of SPX, VIX, VIX1D and VVIX.",
        DataProduct::Constituents => "An index's or a fund's members and their weights.",
        DataProduct::OptionFlow => {
            "Option trades on an underlying, each with the quote at the time."
        }
        DataProduct::Registered(_) => "",
    }
}

/// The core pane kinds as `kind` spells them, comma-separated.
#[must_use]
pub fn core_kinds() -> String {
    (CORE_PANES.iter())
        .map(crate::stock_panes::word)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The core pane kinds, each a row of [`core_pane`].
pub const CORE_PANES: [PaneKindRecord; 16] = [
    PaneKindRecord::Chart,
    PaneKindRecord::Ladder,
    PaneKindRecord::Book,
    PaneKindRecord::Watchlist,
    PaneKindRecord::Details,
    PaneKindRecord::Alerts,
    PaneKindRecord::Notes,
    PaneKindRecord::Chain,
    PaneKindRecord::Ticket,
    PaneKindRecord::Table,
    PaneKindRecord::News,
    PaneKindRecord::Financials,
    PaneKindRecord::Filings,
    PaneKindRecord::Calendar,
    PaneKindRecord::Screener,
    PaneKindRecord::Agent,
];

/// A core pane kind's row: the window's title for it, one sentence, and the
/// products it reads, each `get` at the span its route is read at and each
/// stream `live`.
pub struct CorePane {
    pub title: &'static str,
    pub about: &'static str,
    pub gets: &'static [&'static str],
    pub streams: &'static [&'static str],
    /// What it also reads when served and draws without when not.
    pub uses_gets: &'static [&'static str],
    pub uses_streams: &'static [&'static str],
}

impl CorePane {
    /// What it cannot draw without.
    #[must_use]
    pub fn needs(&self, world: &World) -> Vec<Need> {
        reads(world, self.gets, self.streams)
    }

    /// What it also reads when served.
    #[must_use]
    pub fn uses(&self, world: &World) -> Vec<Need> {
        reads(world, self.uses_gets, self.uses_streams)
    }
}

/// Each `get` at the span its route is read at, each stream `live`.
fn reads(world: &World, gets: &[&str], streams: &[&str]) -> Vec<Need> {
    (gets.iter())
        .map(|product| world.need(product))
        .chain(streams.iter().map(|product| live(product)))
        .collect()
}

/// `kind`'s row; `None` for a plugin's. A kernel node's reads on a pane's
/// behalf (the watchlist's quotes) are stated here by hand: core panes draw
/// in the window's realm with no manifest.
#[must_use]
pub fn core_pane(kind: &PaneKindRecord) -> Option<CorePane> {
    use PaneKindRecord as K;
    let (title, about, gets, streams): (_, _, &[&str], &[&str]) = match kind {
        K::Chart => (
            "Chart",
            "One symbol's candles at a timeframe, with its indicators, layers and drawings.",
            &["bars"],
            &[],
        ),
        K::Ladder => (
            "Ladder",
            "The order book by price, with prints and orders at each level.",
            &[],
            &["quotes"],
        ),
        K::Book => (
            "Positions and orders",
            "The linked accounts' positions, orders and fills.",
            &[],
            &[],
        ),
        K::Watchlist => (
            "Watchlist",
            "Symbols with their quote and the columns you pick.",
            &["quotes"],
            &[],
        ),
        K::Details => (
            "Details and news",
            "The picked symbol's profile, key statistics and headlines.",
            &["details", "news"],
            &[],
        ),
        K::Alerts => ("Alerts", "The Desk's alerts and what they fired.", &[], &[]),
        K::Notes => ("Notes", "The Desk's notes.", &[], &[]),
        K::Chain => (
            "Option chain",
            "An underlying's option chain by expiry and strike, with its statistics.",
            &["chains"],
            &[],
        ),
        K::Ticket => (
            "Order ticket",
            "An order on the chart's symbol, previewed before it is placed.",
            &["quotes"],
            &[],
        ),
        K::Table => (
            "Data table",
            "The chart's bars and indicator values as rows.",
            &["bars"],
            &[],
        ),
        K::News => ("News", "Headlines for a symbol.", &["news", "details"], &[]),
        K::Financials => (
            "Financials",
            "Statements, ratios and executive pay.",
            &["fundamentals", "executive_comp", "details"],
            &[],
        ),
        K::Filings => (
            "Filings",
            "SEC filings, 13F holdings, ownership stakes and insider trades.",
            &[
                "filings",
                "holdings",
                "ownership_stakes",
                "insider_trades",
                "details",
            ],
            &[],
        ),
        K::Calendar => (
            "Calendar",
            "Earnings, corporate actions, IPOs and economic releases by day.",
            &["earnings", "corporate_actions", "ipos", "economic"],
            &[],
        ),
        K::Screener => (
            "Screener",
            "A class's movers and scans, ranked.",
            &["screener"],
            &[],
        ),
        K::Agent => ("Agent", "The conversation with your agent.", &[], &[]),
        K::Plugin(_) => return None,
    };
    let (uses_gets, uses_streams): (&[&str], &[&str]) = match kind {
        K::Chart => (
            &["corporate_actions", "earnings", "news", "search"],
            &["quotes"],
        ),
        K::Chain => (&["statistics"], &["quotes"]),
        K::Ladder => (&["bars"], &["depth", "trades"]),
        K::Details => (&["quotes"], &[]),
        K::Ticket => (&["bars"], &["depth"]),
        _ => (&[], &[]),
    };
    Some(CorePane {
        title,
        about,
        gets,
        streams,
        uses_gets,
        uses_streams,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A core pane's or product's line is one plain sentence a person reads in a list.
    #[test]
    fn each_core_line_is_one_short_plain_sentence() {
        let lines = (CORE_PANES
            .iter()
            .map(|kind| core_pane(kind).expect("core").about))
        .chain((DataProduct::ALL.into_iter().chain(UNCLASSED)).map(about));
        for line in lines {
            assert!(
                line.starts_with(char::is_uppercase) && line.ends_with('.'),
                "{line}"
            );
            assert!(line.split_whitespace().count() <= 15, "{line}");
            assert!(!line.contains('`') && !line.contains("::"), "{line}");
        }
    }

    #[test]
    fn a_desk_customs_row_id_is_its_bare_name() {
        let version = Version {
            name: "pulse".into(),
            n: 2,
            source: "".into(),
            manifest: Some(crate::customs::tests::manifest()),
            held: None,
        };
        let row = custom_row(&version, "Mine").expect("a row");
        assert_eq!((row.id.as_str(), row.origin), ("pulse", Origin::Yours));
    }

    #[test]
    fn a_desk_custom_that_did_not_compile_keeps_a_row_with_no_indicator() {
        let version = Version {
            name: "broken".into(),
            n: 1,
            source: "".into(),
            manifest: None,
            held: Some("@1 did not compile".into()),
        };
        let row = custom_row(&version, "Mine").expect("a row");
        assert_eq!(
            (row.id.as_str(), row.origin, row.about.as_str()),
            ("broken", Origin::Yours, "@1 did not compile")
        );
        assert!(row.indicator.is_none() && row.schema.is_none());
    }

    /// The built-in indicators' plugin, judged against no provider.
    fn registry() -> (Registry, IndicatorHost) {
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.add(std::sync::Arc::new(::indicators::Indicators), &wake, None);
        let host = registry.indicators();
        (registry, host)
    }

    fn parts<'a>((registry, host): &'a (Registry, IndicatorHost)) -> Parts<'a> {
        Parts {
            host,
            registry,
            world: World {
                shipped: Vec::new(),
                servers: Vec::new(),
                plugins: registry.enabled_manifests(),
                written: Vec::new(),
            },
        }
    }

    /// Every string a schema's `enum` or `const` holds.
    fn words_of(schema: &Value, out: &mut Vec<String>) {
        match schema {
            Value::Object(map) => {
                for (key, value) in map {
                    match (key.as_str(), value) {
                        ("enum", Value::Array(words)) => {
                            out.extend(words.iter().filter_map(|w| w.as_str().map(str::to_owned)));
                        }
                        ("const", Value::String(word)) => out.push(word.clone()),
                        _ => words_of(value, out),
                    }
                }
            }
            Value::Array(items) => items.iter().for_each(|item| words_of(item, out)),
            _ => {}
        }
    }

    #[test]
    fn a_written_plugins_parts_are_yours_and_an_installed_ones_a_plugins() {
        use crate::plugin::tests::{levels, of, written_at_two};
        let (wake, _) = crate::data::wake_lanes();
        let registry = Registry::new(&wake, None);
        (registry.seat(of(&levels("mine")), None, None, written_at_two())).expect("seated");
        let installed = crate::plugin::Origin {
            source: PluginSource::Installed,
            ..Default::default()
        };
        (registry.seat(of(&levels("bought")), None, None, installed)).expect("seated");
        let host = registry.indicators();
        let rows = parts(&(registry, host)).rows(&[Kind::Product, Kind::Plugin]);
        let origin = |id: &str| {
            (rows.iter())
                .find(|row| row.id == id)
                .map(|row| row.origin)
                .expect(id)
        };
        assert_eq!(
            [
                origin("mine.levels"),
                origin("mine"),
                origin("bought.levels"),
                origin("bought")
            ],
            [Origin::Yours, Origin::Yours, Origin::Plugin, Origin::Plugin]
        );
    }

    #[test]
    fn every_core_kind_data_product_and_shipped_playbook_is_one_row_with_readiness() {
        let registry = registry();
        let rows = crate::wire::to_wire(CatalogRows {
            rows: parts(&registry).rows(&Kind::ALL),
        });
        let rows = rows["rows"].as_array().unwrap();
        let ids = |kind: &str| -> Vec<&str> {
            (rows.iter())
                .filter(|row| row["kind"] == kind)
                .map(|row| row["id"].as_str().unwrap())
                .collect()
        };
        for row in rows {
            assert!(row["readiness"].is_array(), "{row}");
        }

        let mut kinds = Vec::new();
        words_of(
            &serde_json::to_value(schemars::schema_for!(PaneKindRecord)).unwrap(),
            &mut kinds,
        );
        kinds.sort();
        let mut panes: Vec<&str> = ids("pane")
            .into_iter()
            .filter(|id| !id.contains('.'))
            .collect();
        panes.sort_unstable();
        assert_eq!(panes, kinds);

        let mut products: Vec<&str> = ids("product")
            .into_iter()
            .filter(|id| !id.contains('.'))
            .collect();
        products.sort_unstable();
        let mut words: Vec<&str> = (DataProduct::ALL.into_iter().chain(UNCLASSED))
            .map(DataProduct::wire)
            .collect();
        words.sort_unstable();
        assert_eq!(products, words);

        let shipped: Vec<String> = (crate::playbooks::shipped())
            .map(|p| p.id.clone())
            .collect();
        assert_eq!(ids("playbook"), shipped);
        let earnings = (rows.iter())
            .find(|row| row["kind"] == "playbook" && row["id"] == "earnings-season")
            .unwrap();
        assert!(
            !earnings["needs"].as_array().unwrap().is_empty(),
            "{earnings}"
        );
    }

    #[test]
    fn an_id_two_kinds_share_is_two_rows_each_read_alone() {
        let registry = registry();
        let parts = parts(&registry);
        let news: Vec<Kind> = (parts.rows(&Kind::ALL).into_iter())
            .filter(|row| row.id == "news")
            .map(|row| row.kind)
            .collect();
        assert_eq!(news, [Kind::Pane, Kind::Product]);
        for kind in [Kind::Pane, Kind::Product] {
            let one = parts.one(kind, "news").unwrap();
            assert_eq!((one.kind, one.id.as_str()), (kind, "news"));
        }
        assert!(parts.one(Kind::Playbook, "news").is_none());
        let pane = parts.one(Kind::Pane, "chart").unwrap();
        assert_eq!(pane.needs[0].product, "bars", "{:?}", pane.needs);
        let product = parts.one(Kind::Product, "bars").unwrap();
        assert!(product.columns.is_some_and(|c| c.is_some()));
    }

    #[test]
    fn a_core_panes_row_serves_its_props_schema() {
        let registry = registry();
        let parts = parts(&registry);
        let schema = parts.one(Kind::Pane, "calendar").unwrap().schema;
        let schema =
            serde_json::to_string(&schema.expect("calendar's row carries a schema")).unwrap();
        for prop in ["view", "symbols", "regime", "title"] {
            assert!(schema.contains(&format!("\"{prop}\"")), "{prop}: {schema}");
        }
    }

    /// A core pane's row says whether a write can fork it; a plugin's never.
    #[test]
    fn a_core_panes_row_says_whether_it_forks() {
        let registry = registry();
        let parts = parts(&registry);
        let forkable = |id: &str| parts.one(Kind::Pane, id).expect(id).forkable;
        assert_eq!(
            [forkable("chain"), forkable("ticket"), forkable("watchlist")],
            [Some(true), Some(false), Some(false)]
        );
        let rows = parts.rows(&[Kind::Product, Kind::Pane]);
        assert!(
            rows.iter()
                .all(|row| (row.kind == Kind::Pane) == row.forkable.is_some())
        );
    }

    #[test]
    fn a_product_column_is_offered_to_a_watchlist_exactly_where_it_takes_it() {
        let registry = registry();
        let parts = parts(&registry);
        let columns = |id: &str| {
            parts
                .one(Kind::Product, id)
                .unwrap()
                .columns
                .unwrap()
                .unwrap()
        };
        assert!(columns("bars").iter().all(|c| !c.watch));
        let quotes = columns("quotes");
        let watch = |name: &str| quotes.iter().find(|c| c.name == name).unwrap().watch;
        assert!(watch("bid"));
        assert!(!watch("provider"));
        for row in parts.rows(&[Kind::Product]) {
            for column in row.columns.into_iter().flatten().flatten() {
                let product = json!([{"product": {"name": row.id, "column": column.name}}]);
                let refusal = crate::watchlist::tests::labelled_as(&product, None).err();
                let said = refusal.map(|r| String::from_utf8_lossy(&r.body).into_owned());
                let said = said.unwrap_or_default();
                let refused = said.contains("no number or bool column")
                    || said.contains("is not one instant")
                    || said.contains("is a snapshot");
                assert_eq!(column.watch, !refused, "{} {}: {said}", row.id, column.name);
            }
        }
    }

    #[test]
    fn q_ranks_an_id_or_title_hit_above_an_about_one_and_kind_narrows() {
        let registry = registry();
        let parts = parts(&registry);
        let asked = Asked::of("q=earnings").unwrap();
        let found = asked.answer(parts.rows(&asked.kinds));
        assert!(found.len() <= 10);
        let first_about = (found.iter())
            .position(|row| {
                !crate::wire::words(&format!("{} {}", row.id, row.title)).contains("earnings")
            })
            .unwrap_or(found.len());
        assert!(first_about > 0, "an id or title hit first");
        assert!(
            found[first_about..]
                .iter()
                .all(
                    |row| !crate::wire::words(&format!("{} {}", row.id, row.title))
                        .contains("earnings")
                ),
            "every id or title hit before every about hit"
        );
        assert!(
            found
                .iter()
                .any(|row| row.kind == Kind::Product && row.id == "earnings")
        );

        let asked = Asked::of("kind=indicator,layer").unwrap();
        assert_eq!(asked.kinds, [Kind::Indicator, Kind::Layer]);
        let rows = asked.answer(parts.rows(&asked.kinds));
        assert!(rows.iter().all(|row| row.indicator.is_some()));
        assert!(Asked::of("kind=indicator,widget").is_err());
    }

    /// A plugin's script's row answers at its bare name and at its plugin's version,
    /// which reaches it on a Desk whose own custom has its name too.
    #[test]
    fn the_catalogs_plugin_script_row_is_reached_at_its_version_past_a_custom_of_its_name() {
        let host = taji_indicators_host::IndicatorHost::default();
        let script = || taji_indicators_host::customs::Version {
            name: "gex_net".into(),
            n: 1,
            source: "".into(),
            manifest: Some(
                serde_json::from_str(
                    r#"{"name":"Net","pane":"own","inputs":[],"plots":[["net",{"kind":"line"}]]}"#,
                )
                .unwrap(),
            ),
            held: None,
        };
        let owner = taji_indicators_host::Owner {
            plugin: "taji-gex".into(),
            version: "0.1.0".into(),
            enabled: std::sync::Arc::new(|| Ok(())),
        };
        host.replug(vec![(script(), owner)], Vec::new());
        let desk = taji_types::DeskId::new();
        host.customs.insert(Some(desk), script());
        let world = crate::plugin::readiness::World {
            shipped: Vec::new(),
            servers: Vec::new(),
            plugins: Vec::new(),
            written: Vec::new(),
        };
        let registry = Registry::default();
        let parts = Parts {
            host: &host,
            registry: &registry,
            world,
        };
        let rows = parts.rows(&[Kind::Indicator]);
        assert!(rows.iter().any(|r| r.id == "gex_net"));
        assert!(matches!(
            host.resolve(Some(desk), "gex_net@0.1.0"),
            Ok(taji_indicators_host::Found::Script(None, _))
        ));
        // An alert's pin, and a binding added at it, reads the same row.
        for definition in ["gex_net", "gex_net@0.1.0"] {
            let one = parts.one(Kind::Indicator, definition).map(|r| r.id);
            assert_eq!(one.as_deref(), Some("gex_net"), "{definition}");
        }
        assert!(parts.one(Kind::Indicator, "gex_net@0.2.0").is_none());
    }

    /// A plugin's script's catalog row takes its `[[kernel.indicators]]` row's
    /// category and description, and the plugin's id without them.
    #[test]
    fn the_catalogs_plugin_script_row_takes_its_declared_category_and_description() {
        let host = taji_indicators_host::IndicatorHost::default();
        let script = |name: &str| {
            taji_indicators_host::customs::Version {
            name: name.into(),
            n: 1,
            source: "".into(),
            manifest: Some(
                serde_json::from_str(
                    r#"{"name":"Rank","pane":"own","inputs":[],"plots":[["rank",{"kind":"line"}]]}"#,
                )
                .unwrap(),
            ),
            held: None,
        }
        };
        let owner = || taji_indicators_host::Owner {
            plugin: "toy".into(),
            version: "0.1.0".into(),
            enabled: std::sync::Arc::new(|| Ok(())),
        };
        host.replug(
            vec![(script("rank"), owner()), (script("bare"), owner())],
            Vec::new(),
        );
        let world = crate::plugin::readiness::World {
            shipped: Vec::new(),
            servers: Vec::new(),
            plugins: vec![taji_plugin::Manifest::parse(
                "id = \"toy\"\nname = \"Toy\"\nversion = \"0.1.0\"\n\n[[kernel.indicators]]\nname = \"rank\"\nsource = \"rank.rs\"\ncategory = \"Volatility\"\ndescription = \"Where it sits.\"\n\n[[kernel.indicators]]\nname = \"bare\"\nsource = \"bare.rs\"\n",
            )],
            written: Vec::new(),
        };
        let registry = Registry::default();
        let parts = Parts {
            host: &host,
            registry: &registry,
            world,
        };
        let rows = parts.rows(&[Kind::Indicator]);
        let of = |name: &str| {
            let row = rows.iter().find(|r| r.id == name).expect("listed");
            let face = row.indicator.as_ref().expect("a face");
            (face.category.as_str(), row.about.as_str())
        };
        assert_eq!(of("rank"), ("Volatility", "Where it sits."));
        assert_eq!(of("bare"), ("toy", ""));
    }

    /// A native's catalog row judges readiness off its plugin's manifest row's
    /// `needs`, by name or pinned; a row declaring none reads none.
    #[test]
    fn the_catalogs_native_row_reads_its_readiness_off_its_plugins_needs() {
        let owner = || taji_indicators_host::Owner {
            plugin: "indicators".into(),
            version: "0.1.0".into(),
            enabled: std::sync::Arc::new(|| Ok(())),
        };
        let def = |name| taji_indicators::defs::by_name(name).expect("a built-in");
        let host = taji_indicators_host::IndicatorHost::new(
            vec![(def("iv"), owner()), (def("hv"), owner())],
            Vec::new(),
            Vec::new(),
        );
        use taji_brokerage::{DataProduct::Statistics, InstrumentClass::Equity};
        let world = crate::plugin::readiness::World {
            shipped: Vec::new(),
            servers: vec![crate::plugin::readiness::Server {
                id: "toy",
                name: "Toy".into(),
                reads: &[(Equity, Statistics, taji_plugin::vendor::Span::History)],
                fills: &[(Equity, Statistics, &["iv"])],
                unclassed: &[],
                metered: false,
                linked: false,
                on: false,
            }],
            plugins: vec![taji_plugin::Plugin::manifest(&::indicators::Indicators)],
            written: Vec::new(),
        };
        let registry = Registry::default();
        let parts = Parts {
            host: &host,
            registry: &registry,
            world,
        };
        let rows = parts.rows(&[Kind::Indicator]);
        let readiness = |name: &str| {
            let row = rows.iter().find(|r| r.id == name).expect("listed");
            serde_json::to_value(&row.readiness).unwrap()
        };
        let iv = readiness("iv@1");
        assert_eq!(
            iv,
            json!([{
                "class": "equity",
                "missing": [{"product": "statistics", "providers": ["toy"], "span": "history"}],
                "sentence": "Needs option statistics on equities: link Toy",
                "short": "Needs a source · Toy",
            }])
        );
        assert_eq!(readiness("hv@1"), json!([]));
        let pinned = parts.one(Kind::Indicator, "iv@1").expect("a row");
        assert_eq!(serde_json::to_value(&pinned.readiness).unwrap(), iv);
    }

    /// A pane's `uses` are what it draws without: with only bars served, the chart is ready.
    #[test]
    fn a_chart_with_only_bars_served_is_ready_and_names_news_as_a_use() {
        use taji_brokerage::{DataProduct::Bars, InstrumentClass::Equity};
        let registry = registry();
        let (_, host) = &registry;
        let world = crate::plugin::readiness::World {
            shipped: Vec::new(),
            servers: vec![crate::plugin::readiness::Server {
                id: "toy",
                name: "Toy".into(),
                reads: &[(Equity, Bars, taji_plugin::vendor::Span::History)],
                fills: &[],
                unclassed: &[],
                metered: false,
                linked: true,
                on: true,
            }],
            plugins: Vec::new(),
            written: Vec::new(),
        };
        let parts = Parts {
            host,
            registry: &registry.0,
            world,
        };
        let chart = parts.one(Kind::Pane, "chart").unwrap();
        assert!(
            chart.uses.iter().any(|need| need.product == "news"),
            "{:?}",
            chart.uses
        );
        assert!(
            (chart.needs.iter()).all(|need| need.product == "bars"),
            "{:?}",
            chart.needs
        );
        let missing = serde_json::to_value(&chart.readiness).unwrap();
        assert!(
            missing[0]["missing"].as_array().is_some_and(Vec::is_empty),
            "{missing}"
        );
        assert_eq!(missing.as_array().unwrap().len(), 1, "{missing}");
    }

    /// The ladder draws a quote's best bid and ask sizes where no book is served.
    #[test]
    fn a_ladder_with_only_quotes_served_is_ready_and_names_the_book_a_use() {
        use taji_brokerage::{DataProduct::Quotes, InstrumentClass::Equity};
        let registry = registry();
        let world = crate::plugin::readiness::World {
            shipped: Vec::new(),
            servers: vec![crate::plugin::readiness::Server {
                id: "toy",
                name: "Toy".into(),
                reads: &[(Equity, Quotes, taji_plugin::vendor::Span::Live)],
                fills: &[],
                unclassed: &[],
                metered: false,
                linked: true,
                on: true,
            }],
            plugins: Vec::new(),
            written: Vec::new(),
        };
        let parts = Parts {
            host: &registry.1,
            registry: &registry.0,
            world,
        };
        let ladder = parts.one(Kind::Pane, "ladder").unwrap();
        for product in ["depth", "trades"] {
            assert!(
                (ladder.uses.iter()).any(|need| need.product == product && need.span == "live"),
                "{product}: {:?}",
                ladder.uses
            );
        }
        let equity = (ladder.readiness.iter())
            .find(|r| r.class == "equity")
            .expect("an equity row");
        assert!(equity.missing.is_empty(), "{}", equity.sentence);
    }

    /// The chain pane is judged on the class a chart is, but reads option chains.
    #[test]
    fn the_chain_pane_on_equity_is_ready_with_only_chains_served_and_names_statistics_a_use() {
        use taji_brokerage::{DataProduct::Chains, InstrumentClass::Option};
        let registry = registry();
        let world = crate::plugin::readiness::World {
            shipped: Vec::new(),
            servers: vec![crate::plugin::readiness::Server {
                id: "toy",
                name: "Toy".into(),
                reads: &[(Option, Chains, taji_plugin::vendor::Span::History)],
                fills: &[],
                unclassed: &[],
                metered: false,
                linked: true,
                on: true,
            }],
            plugins: Vec::new(),
            written: Vec::new(),
        };
        let parts = Parts {
            host: &registry.1,
            registry: &registry.0,
            world,
        };
        let chain = parts.one(Kind::Pane, "chain").unwrap();
        assert!(
            (chain.uses.iter()).any(|need| need.product == "statistics"),
            "{:?}",
            chain.uses
        );
        let equity = (chain.readiness.iter())
            .find(|r| r.class == "equity")
            .expect("an equity row");
        assert!(equity.missing.is_empty(), "{}", equity.sentence);
    }
}
