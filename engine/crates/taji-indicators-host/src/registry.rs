//! [`IndicatorHost`], the catalog every site resolves a definition through:
//! the definitions plugins registered, their layers, then a Desk's customs. Its
//! [`IndicatorRegistry`] impl lets `taji-chart-objects` apply
//! `ChartCommand::{AddIndicator, UpdateIndicator}` without inverting the
//! `taji-indicators-host → taji-chart-objects` dep direction: `get_or_build`
//! builds a binding, `apply_update_params` rewrites one through the
//! host-private `IndicatorBinding` downcast.

use std::collections::BTreeMap;
use std::sync::{Arc, PoisonError, RwLock};

use serde_json::{Value, json};
use taji_chart_objects::{
    ChartObject, ChartObjectSource, DeskId, IndicatorRegistry, ObjectId, RegistryError,
};
use taji_indicators::defs::Def;
use taji_plugin::{UiLayer, Word, WordType};

use crate::customs::{Customs, Version};
use crate::indicator_binding::IndicatorBinding;
use crate::settings::{bounded, check_manifest, split, validate};

/// The plugin that registered a definition, and whether it is enabled now.
#[derive(Clone)]
pub struct Owner {
    pub plugin: Arc<str>,
    /// Its manifest's `version`: a plugin script's pin (`name@<version>`).
    pub version: Arc<str>,
    pub enabled: Arc<dyn Fn() -> Result<(), String> + Send + Sync>,
}

/// What a definition resolves to.
pub enum Found {
    Def(&'static Def),
    /// `None`: a plugin's script; else the Desk's custom.
    Script(Option<DeskId>, Arc<Version>),
    Layer(Arc<Layer>),
}

/// Why a definition resolves to nothing.
#[derive(Debug, PartialEq, Eq)]
pub enum Missing {
    Unknown,
    /// Its name is held, and not at the `@<version>` asked: the ones it has.
    Version(Vec<String>),
    Disabled {
        plugin: Arc<str>,
        reason: String,
    },
    /// A layer's (a definition `<plugin>.<word>`), its plugin disabled or not
    /// installed.
    Off {
        plugin: Arc<str>,
    },
}

impl Missing {
    /// The sentence a binding of `definition` faults with.
    #[must_use]
    pub fn why(&self, definition: &str) -> String {
        match self {
            Self::Unknown => format!("no indicator {definition}"),
            Self::Version(has) => {
                let (name, at) = definition.split_once('@').unwrap_or((definition, ""));
                format!("{name} has no version {at}: it has {}", has.join(", "))
            }
            Self::Disabled { plugin, reason } => format!("{plugin} is disabled: {reason}"),
            Self::Off { plugin } => format!("{plugin} is not enabled"),
        }
    }
}

/// Each registered script's one version and its owner, in registration order.
pub type Scripts = Arc<[(Arc<Version>, Owner)]>;

/// Each seated plugin's layers and their owners, in registration order.
pub type Layers = Arc<[(Arc<Layer>, Owner)]>;

/// A plugin's `[[ui.layers]]` row with its product's typed words and model:
/// a definition the kernel computes nothing for, whose binding names the
/// product read its window draws.
#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    pub decl: UiLayer,
    pub words: Vec<Word>,
    pub model: Option<String>,
}

impl Layer {
    /// `params`' product words over their defaults, by name; its `style`
    /// held to the layer's rows and left out, since a style edit computes
    /// nothing.
    ///
    /// # Errors
    /// The sentence naming the word or style row refused.
    pub fn words(&self, params: &Value) -> Result<BTreeMap<String, Value>, String> {
        let none = serde_json::Map::new();
        let given = match params {
            Value::Null => &none,
            Value::Object(map) => map,
            _ => return Err("params: an object".into()),
        };
        for (key, v) in given {
            if key == "style" {
                let Value::Object(style) = v else {
                    return Err("style: an object".into());
                };
                for (name, v) in style {
                    let row = (self.decl.style.iter())
                        .find(|row| row.name == *name)
                        .ok_or_else(|| format!("style: no row {name}"))?;
                    taken(row, v).map_err(|e| format!("style: {name}: {e}"))?;
                }
            } else if !self.words.iter().any(|w| w.name == *key) {
                return Err(format!("{key}: no word of {}", self.decl.product));
            }
        }
        (self.words.iter())
            .map(|w| {
                let v = given.get(&w.name).unwrap_or(&w.default);
                taken(w, v)
                    .map(|()| (w.name.clone(), v.clone()))
                    .map_err(|e| format!("{}: {e}", w.name))
            })
            .collect()
    }

    /// Its words at their defaults.
    #[must_use]
    pub fn defaults(&self) -> Value {
        (self.words.iter())
            .map(|w| (w.name.clone(), w.default.clone()))
            .collect::<serde_json::Map<_, _>>()
            .into()
    }

    /// Its words, then `style` of its style rows, as a JSON Schema.
    #[must_use]
    pub fn schema(&self) -> Value {
        let properties = |words: &[Word]| -> serde_json::Map<String, Value> {
            (words.iter())
                .map(|w| (w.name.clone(), property(w)))
                .collect()
        };
        let mut all = properties(&self.words);
        all.insert(
            "style".into(),
            json!({
                "type": "object",
                "properties": properties(&self.decl.style),
                "x-order": self.decl.style.iter().map(|w| w.name.as_str()).collect::<Vec<_>>(),
                "additionalProperties": false,
            }),
        );
        let order: Vec<&str> = (self.words.iter().map(|w| w.name.as_str()))
            .chain(["style"])
            .collect();
        json!({"type": "object", "properties": all, "x-order": order})
    }
}

/// `word` as a JSON Schema property.
#[must_use]
pub fn property(word: &Word) -> Value {
    let bound = |n: &Option<serde_json::Number>| n.clone().map(Value::Number);
    let (min, max) = (bound(&word.min), bound(&word.max));
    let mut property = match word.r#type {
        WordType::Int => bounded("integer", word.default.clone(), min, max),
        WordType::Float => bounded("number", word.default.clone(), min, max),
        WordType::Bool => json!({"type": "boolean", "default": word.default}),
        WordType::String => json!({"type": "string", "default": word.default}),
    };
    if let Some(values) = &word.values {
        property["enum"] = json!(values);
    }
    if let Some(doc) = &word.doc {
        property["description"] = json!(doc);
    }
    property
}

/// `v` as plugin word `word` takes it: of its type, within its bounds, one of
/// its values.
///
/// # Errors
/// The sentence saying how `v` falls short.
pub fn taken(word: &Word, v: &Value) -> Result<(), String> {
    let (ok, a) = match word.r#type {
        WordType::Int => (v.is_i64() || v.is_u64(), "an int"),
        WordType::Float => (v.is_number(), "a float"),
        WordType::Bool => (v.is_boolean(), "a bool"),
        WordType::String => (v.is_string(), "a string"),
    };
    if !ok {
        return Err(format!("{v} is not {a}"));
    }
    let x = v.as_f64();
    if let Some(min) = &word.min
        && x.zip(min.as_f64()).is_some_and(|(x, min)| x < min)
    {
        return Err(format!("{v} is below its min {min}"));
    }
    if let Some(max) = &word.max
        && x.zip(max.as_f64()).is_some_and(|(x, max)| x > max)
    {
        return Err(format!("{v} is above its max {max}"));
    }
    if let (Some(values), Some(s)) = (&word.values, v.as_str())
        && !values.iter().any(|value| value == s)
    {
        return Err(format!("{v} is none of {}", values.join(", ")));
    }
    Ok(())
}

/// The registered definitions, in registration order, and the Desks' and
/// plugins' scripts. A name a Desk holds is its own there, else its
/// registration's ([`IndicatorHost::resolve`]).
#[derive(Clone, Default)]
pub struct IndicatorHost {
    defs: Arc<[(&'static Def, Owner)]>,
    /// Also held in `customs` under `None`; shared by every clone, so a
    /// [`Self::replug`] reaches each.
    scripts: Arc<RwLock<Scripts>>,
    /// Shared by every clone, as `scripts` is.
    layers: Arc<RwLock<Layers>>,
    pub customs: Arc<Customs>,
}

/// `definition`'s name, and the version it pins.
fn split_pin(definition: &str) -> (&str, Option<&str>) {
    definition
        .split_once('@')
        .map_or((definition, None), |(name, at)| (name, Some(at)))
}

fn enabled(owner: &Owner) -> Result<(), Missing> {
    (owner.enabled)().map_err(|reason| Missing::Disabled {
        plugin: owner.plugin.clone(),
        reason,
    })
}

impl IndicatorHost {
    /// `defs`, `scripts` and `layers` under their owners; the registry admits
    /// no name twice.
    #[must_use]
    pub fn new(
        defs: Vec<(&'static Def, Owner)>,
        scripts: Vec<(Version, Owner)>,
        layers: Vec<(Layer, Owner)>,
    ) -> Self {
        let host = Self {
            defs: defs.into(),
            ..Self::default()
        };
        host.replug(scripts, layers);
        host
    }

    /// `scripts` and `layers` in place of the registered ones, in this host
    /// and every clone.
    pub fn replug(&self, scripts: Vec<(Version, Owner)>, layers: Vec<(Layer, Owner)>) {
        self.customs.remove(None);
        let held = (scripts.into_iter())
            .map(|(version, owner)| (self.customs.insert(None, version), owner))
            .collect();
        *self.scripts.write().unwrap_or_else(PoisonError::into_inner) = held;
        *self.layers.write().unwrap_or_else(PoisonError::into_inner) = (layers.into_iter())
            .map(|(layer, owner)| (Arc::new(layer), owner))
            .collect();
    }

    /// Every row of `defs`, always enabled: the tests' catalog.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn of(defs: &'static [Def]) -> Self {
        let owner = Owner {
            plugin: Arc::from("indicators"),
            version: Arc::from("0.1.0"),
            enabled: Arc::new(|| Ok(())),
        };
        Self {
            defs: defs.iter().map(|d| (d, owner.clone())).collect(),
            ..Self::default()
        }
    }

    /// The registered native `definition` names (`name`, or `name@N` at its
    /// version), enablement not read.
    #[must_use]
    pub fn def(&self, definition: &str) -> Option<&'static Def> {
        let (name, at) = split_pin(definition);
        self.defs
            .iter()
            .find(|(d, _)| d.name == name && at.is_none_or(|at| at == d.version.to_string()))
            .map(|(d, _)| *d)
    }

    /// Every registered native definition and its plugin, in registration order.
    pub fn defs(&self) -> impl Iterator<Item = (&'static Def, &str)> + '_ {
        self.defs.iter().map(|(d, owner)| (*d, &*owner.plugin))
    }

    /// The registered script `definition` names and its plugin, enablement
    /// not read ([`Self::registered`]).
    #[must_use]
    pub fn script(&self, definition: &str) -> Option<(Arc<Version>, Arc<str>)> {
        self.registered(definition)
            .map(|(version, owner)| (version, owner.plugin))
    }

    /// The registered script by its bare name, or at its plugin's version
    /// (`name@<version>`), and its owner.
    fn registered(&self, definition: &str) -> Option<(Arc<Version>, Owner)> {
        let (name, at) = split_pin(definition);
        (self.scripts().iter())
            .find(|(v, owner)| v.name == name && at.is_none_or(|at| at == &*owner.version))
            .map(|(v, owner)| (v.clone(), owner.clone()))
    }

    /// Every registered script now.
    #[must_use]
    pub fn scripts(&self) -> Scripts {
        self.scripts
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Every registered layer now.
    #[must_use]
    pub fn layers(&self) -> Layers {
        self.layers
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The registered layer `definition` names, enablement not read.
    #[must_use]
    pub fn layer(&self, definition: &str) -> Option<Arc<Layer>> {
        (self.layers().iter())
            .find(|(layer, _)| layer.decl.id == definition)
            .map(|(layer, _)| layer.clone())
    }

    /// `desk`'s own custom of the name, bare or at an integer `@N`; else a
    /// registered script at its plugin's version (`name@<semver>`), which no
    /// custom's `@N` equals; else, where `desk` holds none of that name, a
    /// registered native or script; else a registered layer. So a name
    /// registered after a Desk wrote its own never takes the Desk's over.
    ///
    /// # Errors
    /// [`Missing::Version`] for a held name at a version it does not have, or
    /// one not written as it is (`@01`); [`Missing::Disabled`] for a
    /// registered name whose plugin is disabled now; [`Missing::Off`] for any
    /// `<plugin>.<word>` but an enabled layer's (no custom's name holds a `.`).
    pub fn resolve(&self, desk: Option<DeskId>, definition: &str) -> Result<Found, Missing> {
        let (name, at) = split_pin(definition);
        if let Some(version) = desk.and_then(|d| self.customs.resolve(Some(d), definition)) {
            return Ok(Found::Script(desk, version));
        }
        let mut has: Vec<String> = (desk.iter())
            .flat_map(|d| self.customs.versions(Some(*d), name))
            .map(|n| n.to_string())
            .collect();
        if has.is_empty()
            && let Some((def, owner)) = self.defs.iter().find(|(d, _)| d.name == name)
        {
            enabled(owner)?;
            let version = def.version.to_string();
            if at.is_none_or(|at| at == version) {
                return Ok(Found::Def(def));
            }
            has.push(version);
        }
        if let Some((version, owner)) = self.registered(definition) {
            enabled(&owner)?;
            return Ok(Found::Script(None, version));
        }
        if has.is_empty()
            && let Some((_, owner)) = self.registered(name)
        {
            has.push(owner.version.to_string());
        }
        if !has.is_empty() {
            return Err(Missing::Version(has));
        }
        if let Some((plugin, _)) = name.split_once('.') {
            let layers = self.layers();
            return match layers.iter().find(|(l, _)| l.decl.id == definition) {
                Some((layer, owner)) if (owner.enabled)().is_ok() => {
                    Ok(Found::Layer(layer.clone()))
                }
                _ => Err(Missing::Off {
                    plugin: plugin.into(),
                }),
            };
        }
        Err(Missing::Unknown)
    }

    /// The definition that resolves to `version` alone: a Desk custom's
    /// `name@N`, a plugin's script's `name@<its plugin's semver version>`,
    /// which no custom's integer `@N` equals; `None` for a plugin's script no
    /// longer registered.
    #[must_use]
    pub fn pinned(&self, desk: Option<DeskId>, version: &Arc<Version>) -> Option<String> {
        if desk.is_some() {
            return Some(version.definition());
        }
        (self.scripts().iter())
            .find(|(v, _)| Arc::ptr_eq(v, version))
            .map(|(v, owner)| format!("{}@{}", v.name, owner.version))
    }

    /// A binding built unvalidated, for a record whose definition `resolve` refuses.
    #[must_use]
    pub fn held(
        &self,
        id: ObjectId,
        source: ChartObjectSource,
        definition: String,
        params: serde_json::Value,
    ) -> Box<dyn ChartObject> {
        Box::new(IndicatorBinding::new(id, source, definition, params))
    }
}

impl IndicatorRegistry for IndicatorHost {
    /// Resolve `definition` (`name` or `name@version`) and wrap it in a
    /// fresh [`IndicatorBinding`], a native named `Def::id()`;
    /// [`RegistryError::HandleMissing`] when none matches,
    /// [`RegistryError::VersionMissing`] when its name has other versions, and
    /// [`RegistryError::InvalidParams`] naming a disabled plugin. Params are
    /// validated here, so a bad-params add is a structured rejection naming
    /// the field.
    fn get_or_build(
        &self,
        definition: &str,
        params: serde_json::Value,
        id: ObjectId,
        source: ChartObjectSource,
    ) -> Result<Box<dyn ChartObject>, RegistryError> {
        match self.resolve(Some(source.desk_id), definition) {
            Ok(Found::Def(def)) => {
                validate(def, &params)
                    .map_err(|message| RegistryError::InvalidParams { message })?;
                Ok(Box::new(IndicatorBinding {
                    def: Some(def),
                    ..IndicatorBinding::new(id, source, def.id(), params)
                }))
            }
            Ok(Found::Script(_, version)) => {
                custom_check(version.manifest.as_ref(), &params)
                    .map_err(|message| RegistryError::InvalidParams { message })?;
                Ok(self.held(id, source, definition.to_string(), params))
            }
            Ok(Found::Layer(layer)) => {
                (layer.words(&params))
                    .map_err(|message| RegistryError::InvalidParams { message })?;
                Ok(self.held(id, source, definition.to_string(), params))
            }
            Err(missing) => Err(refusal(missing, definition)),
        }
    }

    /// Downcast `obj` to the host-private [`IndicatorBinding`] type via
    /// `as_any_mut` and rewrite its `params`. Errors with
    /// [`RegistryError::TypeMismatch`] when the downcast fails: an
    /// `UpdateIndicator` was routed to a non-indicator `ChartObject`.
    fn apply_update_params(
        &self,
        obj: &mut dyn ChartObject,
        new_params: serde_json::Value,
    ) -> Result<(), RegistryError> {
        let binding = obj
            .as_any_mut()
            .downcast_mut::<IndicatorBinding>()
            .ok_or(RegistryError::TypeMismatch)?;
        // Validate before the write: a failed update leaves the live params
        // untouched and records no undo entry.
        match self.resolve(Some(binding.source.desk_id), &binding.definition) {
            Ok(Found::Def(def)) => validate(def, &new_params),
            Ok(Found::Script(_, version)) => custom_check(version.manifest.as_ref(), &new_params),
            Ok(Found::Layer(layer)) => layer.words(&new_params).map(drop),
            Err(missing) => return Err(refusal(missing, &binding.definition)),
        }
        .map_err(|message| RegistryError::InvalidParams { message })?;
        binding.params = new_params;
        Ok(())
    }
}

/// `missing` as the verb refuses it: a disabled plugin's definition is
/// refused as its verbs are, an unknown one or version is missing.
fn refusal(missing: Missing, definition: &str) -> RegistryError {
    match missing {
        Missing::Unknown => RegistryError::HandleMissing {
            definition: definition.to_string(),
        },
        Missing::Version(_) => RegistryError::VersionMissing {
            message: missing.why(definition),
        },
        Missing::Disabled { .. } | Missing::Off { .. } => RegistryError::InvalidParams {
            message: missing.why(definition),
        },
    }
}

/// A custom's params: its settings split off, the style against its
/// manifest, the rest against its inputs. One held on no manifest takes any:
/// its binding faults `compile` where it is bound.
fn custom_check(
    manifest: Option<&taji_indicators::manifest::Manifest>,
    params: &serde_json::Value,
) -> Result<(), String> {
    let Some(manifest) = manifest else {
        return Ok(());
    };
    let (rest, settings) = split(None, params)?;
    if let Some(style) = &settings.style {
        check_manifest(style, manifest)?;
    }
    manifest.bindable(&rest).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::customs::Version;
    use serde_json::json;
    use taji_chart_objects::{DeskId, ObjectOwner};

    fn source() -> ChartObjectSource {
        on(DeskId::new())
    }

    fn on(desk_id: DeskId) -> ChartObjectSource {
        ChartObjectSource {
            owner: ObjectOwner::Builtin,
            desk_id,
            model: None,
            turn_id: None,
        }
    }

    fn built(
        definition: &str,
        params: serde_json::Value,
    ) -> Result<Box<dyn ChartObject>, RegistryError> {
        IndicatorHost::of(taji_indicators::defs::DEFS).get_or_build(
            definition,
            params,
            ObjectId::new(),
            source(),
        )
    }

    #[test]
    fn a_layers_style_schema_orders_its_words_as_the_manifest_declares_them() {
        let word = |name: &str| Word {
            name: name.into(),
            r#type: WordType::Int,
            default: json!(1),
            min: None,
            max: None,
            values: None,
            doc: None,
        };
        let layer = Layer {
            decl: UiLayer {
                id: "p.heat".into(),
                label: "Heat".into(),
                product: "p.heat".into(),
                renderer: "taji.heatmap".into(),
                shader: None,
                slot: Default::default(),
                future: false,
                bars: false,
                height: None,
                marks: vec![],
                style: ["ramp", "scale", "upper_percentile", "lower_percentile"]
                    .map(word)
                    .into(),
            },
            words: vec![],
            model: None,
        };
        let style = &layer.schema()["properties"]["style"];
        assert_eq!(
            style["x-order"],
            json!(["ramp", "scale", "upper_percentile", "lower_percentile"])
        );
    }

    #[test]
    fn a_name_binds_the_current_version() {
        let obj = built("ema", json!({ "period": 9 })).expect("binds");
        let snap = obj.snapshot();
        let taji_chart_objects::ChartObjectSnapshotPayload::Indicator(i) = snap.kind_payload else {
            panic!("an indicator snapshot");
        };
        assert_eq!(i.definition, "ema@1");
    }

    #[test]
    fn an_unknown_definition_is_missing() {
        assert!(matches!(
            built("nope", json!({})),
            Err(RegistryError::HandleMissing { .. })
        ));
    }

    #[test]
    fn bad_params_are_refused_naming_the_field() {
        let Err(RegistryError::InvalidParams { message }) = built("ema", json!({ "period": "x" }))
        else {
            panic!("a refusal");
        };
        assert!(message.contains("period"), "{message}");
    }

    #[test]
    fn a_bad_update_leaves_the_params_and_a_good_one_sets_them() {
        let mut obj = built("ema", json!({ "period": 9 })).expect("binds");
        let host = IndicatorHost::of(taji_indicators::defs::DEFS);
        let err = host
            .apply_update_params(obj.as_mut(), json!({ "period": "x" }))
            .expect_err("refused");
        assert!(matches!(err, RegistryError::InvalidParams { .. }));
        host.apply_update_params(obj.as_mut(), json!({ "period": 20 }))
            .expect("applies");
        let binding = obj.as_any().downcast_ref::<IndicatorBinding>().unwrap();
        assert_eq!(binding.params, json!({ "period": 20 }));
    }

    fn version(n: u32, input: &str) -> Version {
        let manifest = format!(
            r#"{{"name":"Foo","pane":"own","inputs":[["{input}",{{"kind":"int","default":5,"min":2}}]],"plots":[["v",{{"kind":"line"}}]]}}"#
        );
        Version {
            name: "foo".into(),
            n,
            source: "".into(),
            manifest: Some(serde_json::from_str(&manifest).unwrap()),
            held: None,
        }
    }

    fn with_foo(desk: DeskId) -> IndicatorHost {
        let host = IndicatorHost::of(taji_indicators::defs::DEFS);
        host.customs.insert(Some(desk), version(1, "length"));
        host.customs.insert(Some(desk), version(2, "window"));
        host
    }

    fn bound(
        host: &IndicatorHost,
        desk: DeskId,
        definition: &str,
        params: serde_json::Value,
    ) -> Result<Box<dyn ChartObject>, RegistryError> {
        host.get_or_build(definition, params, ObjectId::new(), on(desk))
    }

    fn definition_of(obj: &dyn ChartObject) -> String {
        obj.as_any()
            .downcast_ref::<IndicatorBinding>()
            .unwrap()
            .definition
            .clone()
    }

    #[test]
    fn a_custom_binds_bare_and_pinned_keeping_the_definition() {
        let desk = DeskId::new();
        let host = with_foo(desk);
        let bare = bound(&host, desk, "foo", json!({ "window": 9 })).expect("binds");
        assert_eq!(definition_of(bare.as_ref()), "foo");
        let pinned = bound(&host, desk, "foo@1", json!({ "length": 9 })).expect("binds");
        assert_eq!(definition_of(pinned.as_ref()), "foo@1");
        let binding = pinned.as_any().downcast_ref::<IndicatorBinding>().unwrap();
        assert_eq!(binding.params, json!({ "length": 9 }));
    }

    #[test]
    fn a_custom_refuses_an_unknown_input_and_an_unknown_name() {
        let desk = DeskId::new();
        let host = with_foo(desk);
        let Err(RegistryError::InvalidParams { message }) =
            bound(&host, desk, "foo@2", json!({ "length": 9 }))
        else {
            panic!("a refusal");
        };
        assert!(message.contains("length"), "{message}");
        assert!(matches!(
            bound(&host, desk, "bar", json!({})),
            Err(RegistryError::HandleMissing { .. })
        ));
        assert!(matches!(
            bound(&host, DeskId::new(), "foo", json!({})),
            Err(RegistryError::HandleMissing { .. })
        ));
    }

    #[test]
    fn an_update_validates_against_the_version_the_binding_resolves_to() {
        let desk = DeskId::new();
        let host = with_foo(desk);
        let mut bare = bound(&host, desk, "foo", json!({})).expect("binds");
        let mut pinned = bound(&host, desk, "foo@1", json!({})).expect("binds");
        host.apply_update_params(bare.as_mut(), json!({ "window": 7 }))
            .expect("latest takes window");
        assert!(matches!(
            host.apply_update_params(bare.as_mut(), json!({ "length": 7 })),
            Err(RegistryError::InvalidParams { .. })
        ));
        host.apply_update_params(pinned.as_mut(), json!({ "length": 7 }))
            .expect("the pin takes length");
        assert!(matches!(
            host.apply_update_params(pinned.as_mut(), json!({ "length": 1 })),
            Err(RegistryError::InvalidParams { .. })
        ));
        let binding = pinned.as_any().downcast_ref::<IndicatorBinding>().unwrap();
        assert_eq!(binding.params, json!({ "length": 7 }));
    }

    /// A Desk that held `ema` before a built-in of that name existed keeps its
    /// own, bare and pinned; another Desk's `ema` is the built-in.
    #[test]
    fn a_desks_own_custom_wins_over_a_built_in_of_its_name_bare_and_pinned() {
        let desk = DeskId::new();
        let host = with_foo(desk);
        let ema = |n| Version {
            name: "ema".into(),
            ..version(n, "window")
        };
        host.customs.insert(Some(desk), ema(1));
        host.customs.insert(Some(desk), ema(2));
        for (definition, n) in [("ema", 2), ("ema@1", 1), ("ema@2", 2)] {
            let Ok(Found::Script(Some(held), own)) = host.resolve(Some(desk), definition) else {
                panic!("{definition}: the desk's own");
            };
            assert_eq!((held, own.n), (desk, n), "{definition}");
            let obj = bound(&host, desk, definition, json!({ "window": 9 })).expect("binds");
            assert_eq!(definition_of(obj.as_ref()), definition);
        }
        assert_eq!(
            why(&host, desk, "ema@3"),
            "ema has no version 3: it has 1, 2"
        );
        assert!(matches!(
            host.resolve(Some(DeskId::new()), "ema@1"),
            Ok(Found::Def(def)) if def.name == "ema"
        ));
        assert!(matches!(host.resolve(None, "ema"), Ok(Found::Def(_))));
    }

    /// Why `definition` resolves to nothing on `desk`.
    fn why(host: &IndicatorHost, desk: DeskId, definition: &str) -> String {
        match host.resolve(Some(desk), definition) {
            Ok(_) => format!("{definition} resolved"),
            Err(missing) => missing.why(definition),
        }
    }

    #[test]
    fn a_version_nothing_has_or_not_written_as_it_is_is_refused_naming_those_there_are() {
        let desk = DeskId::new();
        let host = with_foo(desk);
        plug(&host, "plug", "0.1.0");
        for (definition, name, at, has) in [
            ("ema@999", "ema", "999", "1"),
            ("ema@0", "ema", "0", "1"),
            ("ema@01", "ema", "01", "1"),
            ("ema@+1", "ema", "+1", "1"),
            ("ema@", "ema", "", "1"),
            ("foo@3", "foo", "3", "1, 2"),
            ("foo@01", "foo", "01", "1, 2"),
            ("plug@1", "plug", "1", "0.1.0"),
        ] {
            let said = format!("{name} has no version {at}: it has {has}");
            assert_eq!(why(&host, desk, definition), said);
            let refused = bound(&host, desk, definition, json!({})).err();
            assert_eq!(refused.map(|e| e.to_string()), Some(said), "{definition}");
            assert!(host.def(definition).is_none(), "{definition}");
        }
        for definition in [
            "ema",
            "ema@1",
            "foo",
            "foo@1",
            "foo@2",
            "plug",
            "plug@0.1.0",
        ] {
            assert!(host.resolve(Some(desk), definition).is_ok(), "{definition}");
        }
    }

    /// `host` with the plugin script `name` at `version`.
    fn plug(host: &IndicatorHost, name: &str, version_word: &str) {
        let owner = Owner {
            plugin: "p".into(),
            version: version_word.into(),
            enabled: Arc::new(|| Ok(())),
        };
        let script = Version {
            name: name.into(),
            ..version(1, "plug")
        };
        host.replug(vec![(script, owner)], Vec::new());
    }

    /// What `definition` resolves to on `desk`: `Ok(true)` the plugin's
    /// script, `Ok(false)` the Desk's custom, else why neither.
    fn reached(host: &IndicatorHost, desk: DeskId, definition: &str) -> Result<bool, String> {
        match host.resolve(Some(desk), definition) {
            Ok(Found::Script(desk, _)) => Ok(desk.is_none()),
            Ok(_) => panic!("a script"),
            Err(missing) => Err(missing.why(definition)),
        }
    }

    /// On a Desk holding its own `foo` at 1 and 2, a bare `foo` and an
    /// integer `@N` reach the custom alone, and the plugin's pin the plugin's
    /// script alone.
    #[test]
    fn a_desks_own_custom_wins_over_a_plugins_script_and_the_plugins_pin_reaches_the_script() {
        let desk = DeskId::new();
        let host = with_foo(desk);
        let pinned = |definition: &str| match host.resolve(Some(desk), definition) {
            Ok(Found::Script(desk, version)) => host.pinned(desk, &version),
            _ => None,
        };
        plug(&host, "foo", "2.0.0");
        for (definition, pin) in [
            ("foo", "foo@2"),
            ("foo@1", "foo@1"),
            ("foo@2.0.0", "foo@2.0.0"),
        ] {
            assert_eq!(pinned(definition).as_deref(), Some(pin), "{definition}");
        }
        assert_eq!(reached(&host, desk, "foo"), Ok(false));
        assert_eq!(reached(&host, desk, "foo@2"), Ok(false));
        assert_eq!(reached(&host, desk, "foo@2.0.0"), Ok(true));
        assert_eq!(reached(&host, DeskId::new(), "foo"), Ok(true));
        assert_eq!(
            reached(&host, desk, "foo@3"),
            Err("foo has no version 3: it has 1, 2".into())
        );
        plug(&host, "foo", "3.0.0");
        assert_eq!(
            reached(&host, desk, "foo@2.0.0"),
            Err("foo has no version 2.0.0: it has 1, 2".into())
        );
        assert_eq!(
            reached(&host, DeskId::new(), "foo@2.0.0"),
            Err("foo has no version 2.0.0: it has 3.0.0".into())
        );
    }

    #[test]
    fn settings_ride_params_on_add_and_update() {
        let mut obj = built("ema", json!({ "period": 9, "source": "hl2" })).expect("binds");
        let host = IndicatorHost::of(taji_indicators::defs::DEFS);
        let Err(RegistryError::InvalidParams { message }) =
            host.apply_update_params(obj.as_mut(), json!({ "period": 9, "calc": "7x" }))
        else {
            panic!("a refusal");
        };
        assert!(message.contains("calc"), "{message}");
        let binding = obj.as_any().downcast_ref::<IndicatorBinding>().unwrap();
        assert_eq!(binding.params, json!({ "period": 9, "source": "hl2" }));
    }

    #[test]
    fn a_custom_takes_calc() {
        let desk = DeskId::new();
        let host = with_foo(desk);
        bound(&host, desk, "foo", json!({ "window": 9, "calc": "1h" })).expect("binds");
    }

    #[test]
    fn a_style_is_checked_on_add_and_update_against_the_manifest() {
        let desk = DeskId::new();
        let host = with_foo(desk);
        let Err(RegistryError::InvalidParams { message }) =
            bound(&host, desk, "foo", json!({ "style": {"plots": {"w": {}}} }))
        else {
            panic!("a refusal");
        };
        assert_eq!(message, "style: no output w");
        let mut obj = bound(
            &host,
            desk,
            "foo",
            json!({ "style": {"plots": {"v": {"width": 2}}} }),
        )
        .expect("binds");
        assert!(matches!(
            host.apply_update_params(obj.as_mut(), json!({ "style": {"levels": [null]} })),
            Err(RegistryError::InvalidParams { .. })
        ));
        let mut ema = built(
            "ema",
            json!({ "period": 9, "style": {"plots": {"ema": {"width": 4}}} }),
        )
        .expect("binds");
        assert!(matches!(
            host.apply_update_params(
                ema.as_mut(),
                json!({ "style": {"plots": {"ema": {"colors": ["up"]}}} })
            ),
            Err(RegistryError::InvalidParams { .. })
        ));
    }
}
