//! Bridge trait that lets [`ChartCommand`][crate::command::ChartCommand]
//! `apply` reach into the indicator runtime without inverting the
//! `taji-indicators-host → taji-chart-objects` dep direction.
//!
//! `taji-indicators-host` owns the `IndicatorBinding` struct. The substrate
//! crate (this one) can't import it without cycling. Instead, the host
//! implements [`IndicatorRegistry`] and supplies the implementation to
//! `apply` via `Option<&dyn IndicatorRegistry>`. Indicator-shaped
//! `ChartCommand` variants short-circuit to
//! [`ChartCommandError::RegistryRequired`][crate::geometry::ChartCommandError::RegistryRequired]
//! when the registry is absent; non-indicator callers pass `None` and pay
//! nothing.
//!
//! The trait surface is the minimum the indicator-shaped variants need: a
//! constructor (`get_or_build`, used by `AddIndicator` forward + `Delete` /
//! `RemoveIndicator` inverse-synthesis paths) and a param-update hook
//! (`apply_update_params`, used by `UpdateIndicator` — owns the
//! `as_any_mut` downcast so `IndicatorBinding` stays a host-private type).

use thiserror::Error;

use crate::id::ObjectId;
use crate::object::ChartObject;
use crate::source::ChartObjectSource;

/// Indicator-runtime bridge implemented by `taji_indicators_host::IndicatorHost`
/// See module rustdoc for the dep-direction rationale.
pub trait IndicatorRegistry: Send {
    /// Construct a fresh `Box<dyn ChartObject>` for the indicator identified
    /// by `definition` (`name` or `name@version`). Used by [`ChartCommand::AddIndicator`][crate::command::ChartCommand::AddIndicator]
    /// forward apply and by `Delete` / `RemoveIndicator` inverse-synthesis
    /// (which rehydrate a binding from its captured snapshot).
    ///
    /// `id` is the engine-minted [`ObjectId`] the apply path keys the binding
    /// into [`ChartObjectState::objects`][crate::geometry::ChartObjectState];
    /// `source` is the provenance attribution.
    ///
    /// # Errors
    /// - [`RegistryError::HandleMissing`] — no registered indicator names `definition`.
    /// - [`RegistryError::VersionMissing`] — one does, at another version.
    fn get_or_build(
        &self,
        definition: &str,
        params: serde_json::Value,
        id: ObjectId,
        source: ChartObjectSource,
    ) -> Result<Box<dyn ChartObject>, RegistryError>;

    /// Rewrite the parameters of an existing indicator binding in place.
    /// The host impl owns the `as_any_mut` downcast so the concrete
    /// indicator-binding type stays private to `taji-indicators-host`.
    /// Used by [`ChartCommand::UpdateIndicator`][crate::command::ChartCommand::UpdateIndicator].
    ///
    /// # Errors
    /// [`RegistryError::TypeMismatch`] — `obj` is not the host's recognized
    /// indicator binding (command was misrouted to a non-indicator
    /// `ChartObject`).
    fn apply_update_params(
        &self,
        obj: &mut dyn ChartObject,
        new_params: serde_json::Value,
    ) -> Result<(), RegistryError>;
}

/// Errors returnable from [`IndicatorRegistry`] methods.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum RegistryError {
    /// No registered indicator is named `definition`. Caller should pick a
    /// definition from the catalog before retrying.
    #[error("indicator handle not found for definition={definition}")]
    HandleMissing { definition: String },

    /// The definition's name is registered or held, and not at the version
    /// asked: `message` names the ones it has.
    #[error("{message}")]
    VersionMissing { message: String },

    /// `obj` passed to [`IndicatorRegistry::apply_update_params`] is not the
    /// host's recognized indicator-binding type (downcast failed). Caller
    /// bug — an `UpdateIndicator` command was routed to a non-indicator
    /// `ChartObject`.
    #[error("ChartObject is not an indicator binding (downcast failed)")]
    TypeMismatch,

    /// `params` failed the indicator's own host-side param schema
    /// ("params validated host-side at apply"). Returned by
    /// [`IndicatorRegistry::get_or_build`] and
    /// [`IndicatorRegistry::apply_update_params`] BEFORE any state mutates,
    /// so a bad-params apply is a structured rejection — never a binding
    /// whose every `compute` silently fails per-frame.
    #[error("indicator params failed the param schema: {message}")]
    InvalidParams { message: String },
}
