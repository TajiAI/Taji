//! [`IndicatorBinding`] — the [`ChartObject`] a pane holds per indicator.
//!
//! A record only: the kernel's instance store streams the values
//! (`taji::indicators`), so the binding computes and caches nothing. It lives
//! here, not in `taji-chart-objects`, because the dep direction is one-way
//! (`taji-indicators-host -> taji-chart-objects`); the substrate names it only
//! through [`IndicatorBindingSnapshot`].

use taji_chart_objects::{
    ChartAabb, ChartObject, ChartObjectSnapshot, ChartObjectSnapshotPayload, ChartObjectSource,
    IndicatorBindingSnapshot, ObjectId, Placement,
};
use taji_indicators::defs::{Def, Pane};

/// Held by `ChartObjectState::objects` as `Box<dyn ChartObject>`; built by the
/// host's `IndicatorRegistry::get_or_build` (`crate::registry`), since the
/// substrate cannot name this type.
#[derive(Clone, Debug)]
pub struct IndicatorBinding {
    pub id: ObjectId,
    pub source: ChartObjectSource,
    /// `Def::id()` (`name@version`): what a snapshot, a layout and the catalog
    /// name this indicator by.
    pub definition: String,
    /// Validated against the definition's schema; rewritten in place by
    /// `UpdateIndicator` through `IndicatorRegistry::apply_update_params`.
    pub params: serde_json::Value,
    /// The native definition it bound; `None` for a script or a held record.
    pub def: Option<&'static Def>,
    pub z_index: i16,
    pub visible: bool,
    pub locked: bool,
}

impl IndicatorBinding {
    #[must_use]
    pub fn new(
        id: ObjectId,
        source: ChartObjectSource,
        definition: String,
        params: serde_json::Value,
    ) -> Self {
        Self {
            id,
            source,
            definition,
            params,
            def: None,
            z_index: 0,
            visible: true,
            locked: false,
        }
    }
}

impl ChartObject for IndicatorBinding {
    fn id(&self) -> ObjectId {
        self.id
    }

    fn source(&self) -> &ChartObjectSource {
        &self.source
    }

    /// Indicators span the whole chart: the AABB is infinite so the R-tree
    /// always returns them and culling is the visibility toggle's.
    fn aabb(&self) -> ChartAabb {
        ChartAabb {
            time_min: f64::NEG_INFINITY,
            time_max: f64::INFINITY,
            price_min: f64::NEG_INFINITY,
            price_max: f64::INFINITY,
        }
    }

    fn as_any_mut(&mut self) -> &mut dyn core::any::Any {
        self
    }

    fn as_any(&self) -> &dyn core::any::Any {
        self
    }

    fn snapshot(&self) -> ChartObjectSnapshot {
        ChartObjectSnapshot {
            id: self.id,
            source: self.source.clone(),
            z_index: self.z_index,
            visible: self.visible,
            locked: self.locked,
            aabb: self.aabb(),
            kind_payload: ChartObjectSnapshotPayload::Indicator(IndicatorBindingSnapshot {
                definition: self.definition.clone(),
                params: self.params.clone(),
            }),
        }
    }

    fn display_label(&self) -> String {
        let name = self.def.map_or(self.definition.as_str(), |d| d.short);
        format!("{name}({})", format_params_summary(&self.params))
    }

    fn visible(&self) -> bool {
        self.visible
    }

    fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    fn locked(&self) -> bool {
        self.locked
    }

    fn set_locked(&mut self, locked: bool) {
        self.locked = locked;
    }

    fn z_index(&self) -> i16 {
        self.z_index
    }

    fn set_z_index(&mut self, z_index: i16) {
        self.z_index = z_index;
    }

    fn clone_with(&self, new_id: ObjectId) -> Box<dyn ChartObject> {
        Box::new(Self {
            id: new_id,
            ..self.clone()
        })
    }

    fn pane_kind(&self) -> Placement {
        match self.def.map(|d| d.pane) {
            Some(Pane::Own) => Placement::Subplot,
            _ => Placement::Overlay,
        }
    }
}

/// A params object as a compact legend summary (e.g. `"20"`, `"20, 2.0"`).
fn format_params_summary(params: &serde_json::Value) -> String {
    match params {
        serde_json::Value::Object(map) => {
            let values: Vec<String> = map
                .values()
                .map(|v| match v {
                    serde_json::Value::Number(n) => n.to_string(),
                    serde_json::Value::String(s) => s.clone(),
                    other => other.to_string(),
                })
                .collect();
            values.join(", ")
        }
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    }
}
