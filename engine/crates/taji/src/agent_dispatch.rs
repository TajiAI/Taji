//! The unified agent chart-command dispatcher.
//!
//! [`dispatch_agent_chart_command`] is the engine-side seam between a decoded,
//! gate-validated [`AgentCommand`] and the same HLC-undo apply path the human
//! editor uses. The agent has **no cursor**, so unlike the human path (which
//! resolves one seam from the clicked pane) this resolves the target from the
//! envelope:
//!
//! - **Desk** comes from the authenticated channel — the App handler delivers
//!   the event already tagged with its `desk_id` (the per-Desk broadcast it
//!   arrived on). The agent never supplies it; it is never spoofable.
//! - **Pane** comes from the command's `pane_id` (the routing key the agent
//!   learned from the read model). The pane's binding selects the symbol, hence
//!   the annotation set — the **annotation seam**.
//!
//! # Provenance is engine-stamped, never trusted
//!
//! An applied object made with a turn is stamped [`ObjectOwner::Agent`] + the
//! desk it lands on + that `turn_id` and `model`; one made with none (the
//! window's, any token but the agent's) is [`ObjectOwner::User`] on the desk.
//! The caller derives the turn from the request's token, never its body: the
//! DTOs carry no `owner`/`turn_id`/`model` fields at all, so there is no wire
//! path to forge provenance.
//!
//! # Seam scope (annotation + indicator tracks)
//!
//! Two apply seams, selected per command:
//!
//! - **Annotation seam** — `add/update/delete-annotation` + `set_anchors`
//!   apply on the pane-resolved symbol's annotation set via
//!   [`apply_annotation_command_core`].
//! - **Pane-objects seam** — `add/update/remove_indicator` (catalog-bind by
//!   definition; no compile path)
//!   apply on the target pane's chart-objects state via
//!   [`ChartPane::record_chart_command`][taji_chart::ChartPane::record_chart_command]
//!   (`record_and_apply` with the indicator registry — record-on-Ok, same as
//!   the human path).
//!
//! `delete_object` peeks **both** seams — annotation set first, then pane
//! objects — and routes `Delete` vs `RemoveIndicator` accordingly (an indicator id is never hard-rejected as
//! `unknown_object`). The App's post-dispatch work forks on
//! [`DispatchOutcome::seam`] (re-encode sweep + `Annotations` journal scope
//! vs sub-pane/legend reconcile + `PaneObjects` journal scope).
//!
//! # Peek-before-apply (structured rejection quality)
//!
//! The dispatcher peeks the resolved set for the referenced id FIRST and
//! rejects an unresolved reference with a structured `unknown_object` +
//! `/id` JSON pointer — semantically richer than the bare
//! `ChartCommandError::UnknownObject` the apply core would surface, and
//! produced before lowering to the internal command. The agent is far more
//! exposed to stale / hallucinated ids than the human path. (Undo-stack
//! pollution is not part of the rationale:
//! [`apply_annotation_command_core`] routes through `record_and_apply`,
//! which records only on Ok — a failed apply can never strand a dud entry.
//! Do NOT remove the peek on that basis; the rejection quality is the point.)
//!
//! Re-encode (dirty-marking same-symbol panes) + the redraw request are the App
//! handler's job — this returns the resolved [`Subject`]
//! for that sweep. On any failure it returns a structured [`IngestRejection`]
//! that the App logs.

use taji_brokerage::{Subject, parse_item};
use taji_chart::{Pane, PaneBootstrapState, VisibleRangeError};
use taji_chart_objects::{
    AgentCommand, ChartCommand, ChartCommandError, ChartObjectSnapshotPayload, ChartObjectSource,
    IndicatorRegistry, IngestRejection, ObjectId, ObjectOwner, RegistryError, SchemaViolation,
    ViolationCode,
};
use taji_pane_layout::persist::PaneKindRecord;
use taji_pane_layout::{Desk, Desks};
use taji_types::DeskId;
use taji_types::{Timeframe, TurnId};

use crate::annotation_apply::apply_annotation_command_core;

/// Which apply seam a dispatch mutated (the nav class is
/// the third). The App's post-dispatch work forks on this: the
/// annotation seam needs the same-symbol re-encode sweep + an `Annotations`
/// journal scope; the pane-objects seam needs the derived-view
/// sub-pane/legend reconcile + a `PaneObjects` journal scope; the nav seam
/// needs NEITHER — no journal scope (view-state class).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchSeam {
    /// The per-(desk, symbol) annotation set (`Desk.annotations`).
    Annotations,
    /// The target pane's chart-objects state (`ChartEngine::chart_objects` —
    /// indicator bindings).
    PaneObjects,
    /// View state only: the pane's binding or viewport
    /// changed on the App's nav path — nothing entered any undo log.
    Nav,
}

/// What a successful dispatch produced (the wire's answer needs the
/// minted id; the App's re-encode sweep needs the symbol; the post-dispatch
/// work forks on the seam).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispatchOutcome {
    /// The resolved symbol — input to the App's same-symbol re-encode sweep.
    pub symbol: Subject,
    /// The engine-minted id for creates (`add_annotation` /
    /// `add_indicator`); `None` for mutations/deletes (the model already
    /// holds the id it targeted).
    pub object_id: Option<ObjectId>,
    /// Which seam the apply mutated (forks the App's post-dispatch work).
    pub seam: DispatchSeam,
}

/// Route a gate-validated [`AgentCommand`] to its apply seam, engine-stamping
/// provenance, recording undo, and applying on the resolved seam
/// (annotation set or pane objects). Returns the
/// [`DispatchOutcome`] (resolved symbol for the App's re-encode sweep + the
/// minted id for the wire's answer + the seam fork) or a structured
/// [`IngestRejection`].
///
/// `desk_id` is the authenticated channel's desk (App-supplied, never the
/// agent's). `turn_id` is the agent's turn, `None` for the user's own edit,
/// which is stamped `user` with no `model`. `model` is the agent's model id
/// (`None` when unknown — internal audit provenance only). `registry` is the indicator
/// runtime bridge (the App passes its `IndicatorHost`); annotation commands
/// never touch it, and an indicator command without one is a structured
/// `unsupported_command` (via `RegistryRequired`). `command` is consumed — it
/// is lowered into the internal `ChartCommand` here.
///
/// # Errors
///
/// - `additional_property` — an agent's turn set the window's
///   `update_indicator` fields (`preview`, `was`, `expect`, `client`).
/// - `unknown_desk` — `desk_id` is not live in this engine.
/// - `unknown_pane` — `command.pane_id()` is not a chart pane in that desk.
/// - `unknown_object` — an `update`/`delete` references an id that does not
///   resolve on its seam (annotation commands peek the annotation set;
///   indicator commands peek the pane objects; `delete_object` peeks BOTH —
///   all before any undo is recorded).
/// - `unknown_indicator` / `invalid_params` — catalog-bind failures from the
///   registry at apply (unknown/disabled definition; params failing the
///   indicator's own host-side schema).
/// - a folded `DtoConversionError` (bad color string —
///   defense-in-depth; the gate already validates both) or an apply-time
///   `ChartCommandError`.
pub fn dispatch_agent_chart_command(
    desks: &mut Desks,
    desk_id: DeskId,
    turn_id: Option<TurnId>,
    model: Option<String>,
    registry: Option<&dyn IndicatorRegistry>,
    command: AgentCommand,
) -> Result<DispatchOutcome, IngestRejection> {
    let kind = command.command_kind();
    // `pane_id()` is an `Option` (`chart.set_layout` targets the
    // desk's grid, not one pane). Pane-less commands never belong on this
    // dispatcher — the App's pane path forks them first; reaching here is a
    // routing bug, answered structurally like the nav/read arms below.
    let Some(pane_id) = command.pane_id() else {
        return Err(IngestRejection::single(
            kind,
            SchemaViolation::new(
                ViolationCode::UnsupportedCommand,
                "",
                format!(
                    "`{kind}` is a pane-structure command — routed on the App \
                     pane path, never this dispatcher"
                ),
            ),
        ));
    };
    if turn_id.is_some()
        && let AgentCommand::UpdateIndicator(cmd) = &command
    {
        let violations: Vec<_> = cmd
            .window_fields()
            .into_iter()
            .map(|name| {
                SchemaViolation::new(
                    ViolationCode::AdditionalProperty,
                    format!("/{name}"),
                    format!("`{name}` is the window's settings dialog's, not an agent's"),
                )
            })
            .collect();
        if !violations.is_empty() {
            return Err(IngestRejection {
                command_kind: Some(kind.to_string()),
                violations,
            });
        }
    }
    let target = command.target_object_id();

    let desk = desks
        .get_mut(desk_id)
        .ok_or_else(|| unknown_desk(kind, desk_id))?;

    // Resolve the target pane → its symbol (the annotation-seam key). The
    // immutable borrow of `layout` ends
    // as the symbol is cloned out. `Empty` (a bare desk) has no
    // `PaneLayout` — `as_grid()` naturally resolves to `None`, which the
    // existing `unknown_pane` rejection below already covers; no new
    // rejection class needed for a pane-structure command against a
    // pane-less desk.
    let symbol = desk
        .layout
        .as_grid()
        .and_then(|g| g.chart_pane(pane_id))
        .map(|cp| cp.binding().symbol.clone())
        .ok_or_else(|| unknown_chart_pane(kind, pane_id))?;
    let key = symbol.clone();

    let source = ChartObjectSource {
        owner: if turn_id.is_some() {
            ObjectOwner::Agent
        } else {
            ObjectOwner::User
        },
        desk_id,
        model: model.filter(|_| turn_id.is_some()),
        turn_id,
    };

    // Seam routing. `delete_object` is the dual-seam verb: peek
    // the annotation set FIRST, then the pane objects, and route `Delete` vs
    // `RemoveIndicator` by where the id lives.
    let seam = match &command {
        AgentCommand::AddAnnotation(_)
        | AgentCommand::UpdateAnnotation(_)
        | AgentCommand::SetAnchors(_) => DispatchSeam::Annotations,
        AgentCommand::AddIndicator(_)
        | AgentCommand::UpdateIndicator(_)
        | AgentCommand::RemoveIndicator(_) => DispatchSeam::PaneObjects,
        AgentCommand::DeleteObject(cmd) => {
            if annotation_present(desk, &key, cmd.id) {
                DispatchSeam::Annotations
            } else if pane_indicator_label(desk, pane_id, cmd.id).is_some() {
                DispatchSeam::PaneObjects
            } else {
                return Err(unknown_object_dual_seam(kind, cmd.id));
            }
        }
        // Nav commands NEVER route here: they are view
        // state — the App's `dispatch_agent_nav` (via [`plan_agent_nav`])
        // applies them on the apply_switch / explicit-navigation paths,
        // recording no undo. Reaching this arm is a routing bug in the
        // caller; answer structurally rather than panic.
        AgentCommand::SetSymbol(_)
        | AgentCommand::SetTimeframe(_)
        | AgentCommand::SetVisibleRange(_) => {
            return Err(IngestRejection::single(
                kind,
                SchemaViolation::new(
                    ViolationCode::UnsupportedCommand,
                    "",
                    format!(
                        "`{kind}` is a navigation command — routed on the App \
                         view-state path, never this dispatcher"
                    ),
                ),
            ));
        }
        // `AgentCommand` is #[non_exhaustive] from this crate's side: a
        // variant this build doesn't route is honestly unsupported (the
        // gate normally rejects it first — same-build gate + dispatcher
        // share the tool list).
        _ => {
            return Err(IngestRejection::single(
                kind,
                SchemaViolation::new(
                    ViolationCode::UnsupportedCommand,
                    "",
                    format!("`{kind}` is not routable by this engine build"),
                ),
            ));
        }
    };

    match seam {
        DispatchSeam::Annotations => {
            // Peek-before-apply: reject an unresolved update/delete reference
            // up front (rejection quality — see the module rustdoc; for the
            // delete routed here the peek already passed, and re-checking is
            // the same read).
            if let Some(id) = target
                && !annotation_present(desk, &key, id)
            {
                return Err(unknown_object(kind, id));
            }

            // Lower the agent DTOs → internal command (fold the one fallible
            // step — color-string parse — into a structured rejection).
            let mut internal = command
                .into_chart_command(source.clone())
                .map_err(|e| IngestRejection::single(kind, e.0))?;
            // A style replaces the whole style; one sent without `text` (a
            // colour or width restyle, a line tool's template) keeps the words'
            // rows, filled here so the forward patch and its undo stay whole.
            if let ChartCommand::UpdateAnnotation { id, patch } = &mut internal
                && let Some(style) = &mut patch.style
                && style.text.is_none()
            {
                style.text = desk
                    .annotations
                    .get(&key)
                    .and_then(|set| set.state.objects.get(id))
                    .and_then(|o| o.as_any().downcast_ref::<taji_chart_objects::Annotation>())
                    .and_then(|a| a.style.text.clone());
            }

            // A new drawing paints over the symbol's others, so a
            // Visual order move is one post rather than a renumbering of ties.
            if let ChartCommand::AddAnnotation { annotation } = &mut internal {
                annotation.z_index = desk
                    .annotations
                    .get(&key)
                    .into_iter()
                    .flat_map(|set| set.state.objects.values())
                    .map(|o| o.z_index())
                    .max()
                    .map_or(0, |z| z.saturating_add(1));
            }

            // The minted id for creates — `into_chart_command`
            // minted it inside `Annotation::from_primitive`; lift it BEFORE
            // apply consumes the command so the wire's answer can carry it
            // back to the model.
            let object_id = match &internal {
                ChartCommand::AddAnnotation { annotation } => Some(annotation.id),
                _ => None,
            };

            // Apply on the resolved annotation set: records undo (attributed
            // to the engine-stamped source) then applies.
            apply_annotation_command_core(&mut desk.annotations, &key, &internal, source)
                .map_err(|e| apply_error_rejection(kind, &e))?;

            Ok(DispatchOutcome {
                symbol: key,
                object_id,
                seam: DispatchSeam::Annotations,
            })
        }
        DispatchSeam::PaneObjects => {
            // Peek-before-apply on the pane-objects seam: an update/remove
            // (or a delete routed here) must reference a live INDICATOR in
            // the target pane.
            if let Some(id) = target
                && pane_indicator_label(desk, pane_id, id).is_none()
            {
                return Err(unknown_indicator_object(kind, id));
            }

            // The window's settings dialog: a preview applies with no undo
            // step; its Ok records one step back to the params kept at open.
            // Each says the params it believes the binding holds (`expect`):
            // another client's edit since refuses it, nothing applied.
            let (preview, was) = match &command {
                AgentCommand::UpdateIndicator(cmd) => {
                    if let (Some(expect), Some(id)) = (&cmd.expect, target)
                        && !indicator_params(desk, pane_id, id)
                            .is_some_and(|held| same_params(&held, expect))
                    {
                        return Err(IngestRejection::single(
                            kind,
                            SchemaViolation::new(
                                ViolationCode::Changed,
                                "/expect",
                                "the indicator's params changed elsewhere since".to_string(),
                            ),
                        ));
                    }
                    (cmd.preview, cmd.was.clone())
                }
                _ => (false, None),
            };

            // Lower. A `delete_object` routed here becomes the intent-equal
            // `RemoveIndicator` — its snapshot-based inverse
            // revives the binding; the generic `Delete` lowering is the
            // annotation seam's.
            let internal = match command {
                AgentCommand::DeleteObject(cmd) => ChartCommand::RemoveIndicator { id: cmd.id },
                other => other
                    .into_chart_command(source.clone())
                    .map_err(|e| IngestRejection::single(kind, e.0))?,
            };
            // The minted id for `add_indicator` (the lowering minted it) —
            // lifted BEFORE apply for the wire's answer.
            let object_id = match &internal {
                ChartCommand::AddIndicator { id, .. } => Some(*id),
                _ => None,
            };

            // Apply via the pane's canonical recording seam
            // (record_and_apply with the registry — record-on-Ok; scene cache
            // invalidated inside). Interior mutability: `&ChartPane` is
            // enough, so the `desk.annotations` borrow above is long gone.
            let pane = desk
                .layout
                .as_grid()
                .expect("invariant: pane resolved at routing (desk was Grid then); nothing removed it since")
                .chart_pane(pane_id)
                .expect("invariant: pane resolved at routing; nothing removed it since");
            match (preview, was) {
                (true, _) => pane.preview_chart_command(&internal, registry),
                (false, Some(was)) => {
                    pane.record_chart_command_from(&internal, source, registry, was)
                }
                (false, None) => pane.record_chart_command(&internal, source, registry),
            }
            .map_err(|e| apply_error_rejection(kind, &e))?;

            Ok(DispatchOutcome {
                symbol: key,
                object_id,
                seam: DispatchSeam::PaneObjects,
            })
        }
        DispatchSeam::Nav => {
            unreachable!("invariant: nav commands early-return at seam routing above")
        }
    }
}

/// Whether two params are the same as params, not as JSON: a number by its
/// value (`2` and `2.0` alike), an object whatever its key order.
#[must_use]
pub fn same_params(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    use serde_json::Value;
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            x == y || x.as_f64().zip(y.as_f64()).is_some_and(|(x, y)| x == y)
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same_params(x, y))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(key, x)| y.get(key).is_some_and(|y| same_params(x, y)))
        }
        _ => a == b,
    }
}

/// An indicator binding's params in `pane_id`, as its snapshot holds them;
/// `None` when it is not a live binding there.
#[must_use]
pub fn indicator_params(desk: &Desk, pane_id: u32, id: ObjectId) -> Option<serde_json::Value> {
    let pane = desk.layout.as_grid()?.chart_pane(pane_id)?;
    let engine = pane.engine_ref();
    match engine
        .chart_objects()
        .objects
        .get(&id)?
        .snapshot()
        .kind_payload
    {
        ChartObjectSnapshotPayload::Indicator(binding) => Some(binding.params),
        _ => None,
    }
}

/// Whether `id` is a live object in the desk's annotation set for `key`.
fn annotation_present(desk: &Desk, key: &Subject, id: ObjectId) -> bool {
    desk.annotations
        .get(key)
        .is_some_and(|set| set.state.objects.contains_key(&id))
}

/// Resolve `id` on the pane-objects seam: `Some(display_label)` iff it is a
/// live INDICATOR binding in `pane_id`'s chart-objects (the snapshot payload
/// is the kind discriminant — pane objects are indicator-only today, but a
/// future non-indicator pane object must not route to `RemoveIndicator`,
/// whose inverse synthesis expects an indicator snapshot).
fn pane_indicator_label(desk: &Desk, pane_id: u32, id: ObjectId) -> Option<String> {
    let pane = desk.layout.as_grid()?.chart_pane(pane_id)?;
    let engine = pane.engine_ref();
    let obj = engine.chart_objects().objects.get(&id)?;
    matches!(
        obj.snapshot().kind_payload,
        ChartObjectSnapshotPayload::Indicator(_)
    )
    .then(|| obj.display_label())
}

// ── The nav (view-state) dispatch plan────────────────

/// What the App must do for a routed nav command. Produced by
/// [`plan_agent_nav`]; the App applies it — `Switch` via the human
/// ticker-switch path (`apply_switch` → the atomic `set_binding`, so the
/// no-stale-reveal / no-viewport-snap invariants hold unmodified)
/// and `VisibleRange` via the engine's explicit-navigation seam
/// (`ChartEngine::set_visible_time_window`). Application lives App-side
/// because `apply_switch` owns pipeline subscription / cache / telemetry
/// state this module cannot (and should not) reach.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavPlan {
    /// Rebind `pane_id` to `(symbol, timeframe)`. `already_bound` = the
    /// binding already matches — the App answers `applied` without touching
    /// the pipeline (an idempotent no-op, not an error: the model asked for
    /// a state the chart is already in).
    Switch {
        pane_id: u32,
        /// The asked item (set_symbol) or the pane's current one
        /// (set_timeframe).
        symbol: Subject,
        /// The target timeframe (set_timeframe) or the pane's current one
        /// (set_symbol).
        timeframe: Timeframe,
        already_bound: bool,
        /// The desk's other chart panes its sync moves with this one.
        peers: Vec<PaneSwitch>,
    },
    /// Zoom-to-fit the UTC window on `pane_id` via
    /// `ChartEngine::set_visible_time_window` (which owns the data-extent
    /// validation — reject-not-clamp). `symbol` is the pane's bound symbol
    /// for the [`DispatchOutcome`].
    VisibleRange {
        pane_id: u32,
        start_utc: i64,
        end_utc: i64,
        symbol: Subject,
    },
}

/// One synced peer's rebind in a [`NavPlan::Switch`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneSwitch {
    pub pane_id: u32,
    pub symbol: Subject,
    pub timeframe: Timeframe,
}

/// The desk's chart panes other than `pane_id`, by id, each rebound by
/// `rebind` from its own binding; `None` skips the pane (already there). A
/// pane frozen on a window is never a peer: sync must not un-freeze it.
fn peer_switches(
    desk: &Desk,
    pane_id: u32,
    rebind: impl Fn(&Subject, Timeframe) -> Option<(Subject, Timeframe)>,
) -> Vec<PaneSwitch> {
    let Some(grid) = desk.layout.as_grid() else {
        return Vec::new();
    };
    let mut peers: Vec<PaneSwitch> = grid
        .panes_iter()
        .filter(|(id, _)| *id != pane_id)
        .filter_map(|(id, pane)| {
            let binding = pane
                .as_any()
                .downcast_ref::<taji_chart::ChartPane>()?
                .binding();
            if binding.window.is_some() {
                return None;
            }
            let (symbol, timeframe) = rebind(&binding.symbol, binding.timeframe)?;
            Some(PaneSwitch {
                pane_id: id,
                symbol,
                timeframe,
            })
        })
        .collect();
    peers.sort_by_key(|peer| peer.pane_id);
    peers
}

/// `synced` plus the active layout's panes in `pane_id`'s chart-syncing
/// group, each to `symbol` and `timeframe` both. The shelved layouts' are
/// [`Desk::link_fan`]'s.
fn with_linked(
    desk: &Desk,
    pane_id: u32,
    symbol: &Subject,
    timeframe: Timeframe,
    mut synced: Vec<PaneSwitch>,
) -> Vec<PaneSwitch> {
    let view = |id: u32| desk.pane_views.get(&id);
    let Some(link) = view(pane_id).and_then(|v| v.link) else {
        return synced;
    };
    let linked = peer_switches(desk, pane_id, |peer_symbol, peer_tf| {
        (peer_symbol != symbol || peer_tf != timeframe).then(|| (symbol.clone(), timeframe))
    })
    .into_iter()
    .filter(|peer| view(peer.pane_id).is_some_and(|v| v.link == Some(link)));
    for peer in linked {
        synced.retain(|one| one.pane_id != peer.pane_id);
        synced.push(peer);
    }
    synced.sort_by_key(|peer| peer.pane_id);
    synced
}

/// Resolve + validate a nav command into its [`NavPlan`]. Returns `None` for non-nav commands (route those through
/// [`dispatch_agent_chart_command`]).
///
/// Pure routing/validation — applies nothing. The same rejection vocabulary
/// as the object dispatcher (`unknown_desk` / `unknown_pane`), plus the
/// nav-specific classes:
///
/// - **Switch on a non-active desk → rejected.** `apply_switch` (pipeline
///   subscription, cache paint, reveal gating, telemetry) is active-desk
///   scoped — the same v1 posture as the restore executor and the ⌘Z
///   arbitration. Honest rejection over a wrong-desk panic; the message
///   names the transient condition. (`set_visible_range` has no such limit —
///   it only touches the pane's own engine.)
/// - **`set_visible_range` on a pane that has not revealed → `pane_not_ready`.**
///   A pre-reveal pane has no AUTHORITATIVE extent (the reveal's
///   `zoom_to_latest_day` will re-anchor it); answering
///   "applied" for a window the reveal then clobbers would be a lie.
/// - **`set_symbol` re-validates via [`parse_item`]** — the gate already
///   validated; same dual-point defense as color — one item, its canonical
///   spelling (`index:$SPX.X` is `index:$SPX`).
pub fn plan_agent_nav(
    desks: &Desks,
    desk_id: DeskId,
    command: &AgentCommand,
) -> Option<Result<NavPlan, IngestRejection>> {
    // Classify FIRST so non-nav commands cost one match, nothing else.
    match command {
        AgentCommand::SetSymbol(_)
        | AgentCommand::SetTimeframe(_)
        | AgentCommand::SetVisibleRange(_) => {}
        _ => return None,
    }
    let kind = command.command_kind();
    let pane_id = command
        .pane_id()
        .expect("invariant: every nav command carries a pane_id");

    let Some(desk) = desks.all().iter().find(|t| t.id == desk_id) else {
        return Some(Err(unknown_desk(kind, desk_id)));
    };
    let Some(pane) = desk.layout.as_grid().and_then(|g| g.chart_pane(pane_id)) else {
        return Some(Err(unknown_chart_pane(kind, pane_id)));
    };
    let binding = pane.binding();
    let (current_symbol, current_tf) = (binding.symbol.clone(), binding.timeframe);

    Some(match command {
        AgentCommand::SetSymbol(cmd) => {
            if desks.active_id() != Some(desk_id) {
                return Some(Err(nav_requires_active_desk(kind)));
            }
            match parse_item(&cmd.symbol) {
                Ok(symbol) => {
                    let already_bound = current_symbol == symbol;
                    let synced = if desk.sync.symbol {
                        peer_switches(desk, pane_id, |peer_symbol, timeframe| {
                            (*peer_symbol != symbol).then(|| (symbol.clone(), timeframe))
                        })
                    } else {
                        Vec::new()
                    };
                    let peers = with_linked(desk, pane_id, &symbol, current_tf, synced);
                    Ok(NavPlan::Switch {
                        pane_id,
                        symbol,
                        timeframe: current_tf,
                        already_bound,
                        peers,
                    })
                }
                Err(message) => Err(IngestRejection::single(
                    kind,
                    SchemaViolation::new(ViolationCode::TypeMismatch, "/symbol", message),
                )),
            }
        }
        AgentCommand::SetTimeframe(cmd) => {
            if desks.active_id() != Some(desk_id) {
                return Some(Err(nav_requires_active_desk(kind)));
            }
            let timeframe = cmd.timeframe;
            let synced = if desk.sync.interval {
                peer_switches(desk, pane_id, |symbol, peer_tf| {
                    (peer_tf != timeframe).then(|| (symbol.clone(), timeframe))
                })
            } else {
                Vec::new()
            };
            let peers = with_linked(desk, pane_id, &current_symbol, timeframe, synced);
            Ok(NavPlan::Switch {
                pane_id,
                symbol: current_symbol,
                timeframe,
                already_bound: current_tf == timeframe,
                peers,
            })
        }
        AgentCommand::SetVisibleRange(cmd) => {
            if pane.bootstrap_state() != PaneBootstrapState::Ready {
                return Some(Err(pane_not_ready(kind, pane_id)));
            }
            Ok(NavPlan::VisibleRange {
                pane_id,
                start_utc: cmd.from,
                end_utc: cmd.to,
                symbol: current_symbol.clone(),
            })
        }
        _ => unreachable!("classified as nav above"),
    })
}

// ── The pane-structure dispatch plan ──────────

/// Why a pane-structure command was refused. Two
/// channels: `Schema` rides the structured
/// rejection (payload/resolution defect — fix and retry); `Runtime` rides
/// the `{code, message}` channel (the payload was fine; the live state
/// refused — see each code's rustdoc for retry semantics).
#[derive(Debug, Clone, PartialEq)]
pub enum PaneRejection {
    Schema(IngestRejection),
    Runtime {
        code: taji_chart_objects::RuntimeRejectionCode,
        message: String,
    },
}

impl From<IngestRejection> for PaneRejection {
    fn from(r: IngestRejection) -> Self {
        PaneRejection::Schema(r)
    }
}

/// One resolved slot assignment for [`PanePlan::SetLayout`] — symbol already
/// re-parsed/uppercased (the dual-point symbol defense), timeframe + window
/// lowered to engine types.
#[derive(Debug, Clone, PartialEq)]
pub struct SlotSpec {
    pub slot: u32,
    pub symbol: Option<Subject>,
    pub timeframe: Option<Timeframe>,
    pub window: Option<taji_types::HistoricalWindow>,
    /// The window's badge outcome caption; `Some` only when
    /// `window` is (both decode from the same `AgentWindow`).
    pub window_label: Option<String>,
    pub kind: Option<PaneKindRecord>,
}

/// The persisted kind an agent's kind names.
#[must_use]
pub fn pane_kind_of(kind: &taji_chart_objects::AgentPaneKind) -> PaneKindRecord {
    use taji_chart_objects::AgentPaneKind as K;
    match kind {
        K::Ladder => PaneKindRecord::Ladder,
        K::Book => PaneKindRecord::Book,
        K::Watchlist => PaneKindRecord::Watchlist,
        K::Details => PaneKindRecord::Details,
        K::Alerts => PaneKindRecord::Alerts,
        K::Notes => PaneKindRecord::Notes,
        K::Chain => PaneKindRecord::Chain,
        K::Ticket => PaneKindRecord::Ticket,
        K::Table => PaneKindRecord::Table,
        K::News => PaneKindRecord::News,
        K::Financials => PaneKindRecord::Financials,
        K::Filings => PaneKindRecord::Filings,
        K::Calendar => PaneKindRecord::Calendar,
        K::Screener => PaneKindRecord::Screener,
        K::Agent => PaneKindRecord::Agent,
        K::Chart => PaneKindRecord::Chart,
        K::Plugin(word) => PaneKindRecord::Plugin(word.clone()),
    }
}

/// The refusal of a plugin's word `kinds` answers false for: no enabled
/// plugin declares it.
fn undeclared(
    kind: &str,
    pane: Option<&PaneKindRecord>,
    at: String,
    kinds: &dyn Fn(&str) -> bool,
) -> Option<PaneRejection> {
    let Some(PaneKindRecord::Plugin(word)) = pane else {
        return None;
    };
    (!kinds(word)).then(|| {
        IngestRejection::single(
            kind,
            SchemaViolation::with_suggestion(
                ViolationCode::UnsupportedCommand,
                at,
                format!("{word} is not a pane kind of an enabled plugin"),
                format!(
                    "built-in kinds: {}; a plugin's is <plugin>.<word>",
                    crate::catalog::core_kinds()
                ),
            ),
        )
        .into()
    })
}

/// What the App must do for a routed pane-structure command.
/// Produced by [`plan_agent_pane`]; the App applies it via the
/// Desks verbs (`set_preset` GROW pre-mint / `add_pane` / `move_pane` /
/// `resize` / `popup` / id-targeted `close_pane` / `set_active_pane`) — application lives
/// App-side because pane construction owns pipeline subscriptions + frozen
/// loads this module cannot reach. Frozen-window CORPUS validation
/// (`range_unavailable`) is also the App's (it owns the metadata probes);
/// this plan validates structure only.
#[derive(Debug, Clone, PartialEq)]
pub enum PanePlan {
    SetLayout {
        /// The wire preset — the App maps it onto
        /// `taji_pane_layout::Preset` (1:1, pinned by test).
        preset: taji_chart_objects::AgentLayoutPreset,
        slots: Vec<SlotSpec>,
        active_slot: Option<u32>,
    },
    AddPane {
        /// `None`: the focused pane.
        anchor_pane_id: Option<u32>,
        position: taji_chart_objects::AgentPanePosition,
        kind: PaneKindRecord,
        /// A chart's; `None` the focused chart's.
        symbol: Option<Subject>,
        timeframe: Option<Timeframe>,
        window: Option<taji_types::HistoricalWindow>,
        /// The window's badge outcome caption; `Some` only
        /// when `window` is (both decode from the same `AgentWindow`).
        window_label: Option<String>,
        /// Held to the kind's schema.
        props: serde_json::Value,
    },
    /// A provisional `add_pane`: an answer, in no layout.
    AddAnswer {
        kind: PaneKindRecord,
        /// Held to the kind's schema.
        props: serde_json::Value,
        /// Its layers' params not yet held to theirs: that needs the catalog.
        lease: Option<taji_pane_layout::Lease>,
    },
    RemovePane {
        pane_id: u32,
    },
    FocusPane {
        pane_id: u32,
    },
    /// `focus_pane` on an answer: it is shown.
    FocusAnswer {
        pane_id: u32,
    },
    SetKind {
        pane_id: u32,
        kind: PaneKindRecord,
        symbol: Option<Subject>,
        timeframe: Option<Timeframe>,
    },
    MovePane {
        pane_id: u32,
        /// `None`: the focused pane, or with `layout` that layout's default place.
        anchor_pane_id: Option<u32>,
        position: taji_chart_objects::AgentPanePosition,
        /// The layout it lands in when that is not the active one holding it.
        layout: Option<u32>,
    },
    Resize {
        split: u32,
        at: u8,
    },
    Popup {
        kind: PaneKindRecord,
        /// A new chart popup's content; `None` takes the focused chart's.
        symbol: Option<Subject>,
        timeframe: Option<Timeframe>,
        rect: Option<taji_chart_objects::PopupRect>,
    },
}

impl PanePlan {
    /// The kinds it puts in the layout or the popup, no answer's.
    pub fn docks(&self) -> Vec<&PaneKindRecord> {
        match self {
            Self::SetLayout { slots, .. } => slots.iter().filter_map(|s| s.kind.as_ref()).collect(),
            Self::AddPane { kind, .. } | Self::SetKind { kind, .. } | Self::Popup { kind, .. } => {
                vec![kind]
            }
            _ => Vec::new(),
        }
    }
}

/// Resolve + validate a pane-structure command into its [`PanePlan`]
/// Returns `None` for non-pane commands.
///
/// Pure routing/validation — applies nothing. Rejection classes:
///
/// - **Structural verbs (`set_layout`/`add_pane`/`remove_pane`) on a
///   non-active desk → rejected.** Pane construction rides the App-global
///   pipeline + reveal machinery and the message routing iterates the ACTIVE
///   desk's panes — the same v1 posture as the nav switch (an honest
///   transient rejection, not a wrong-desk apply). `focus_pane` is
///   desk-local view state and works on any routed desk.
/// - **`set_layout` grow-or-rebind gate:** a preset below the current pane
///   count would close panes → the pinned `would_close_user_panes` runtime
///   code (this tool NEVER closes panes — `remove_pane`/restore do).
/// - **`remove_pane`:** agent-created panes only (provenance) + never the
///   currently-active pane + never the last pane.
/// - Symbols re-parse via [`parse_item`] (dual-point defense).
/// - **A plugin's pane word** `kinds` answers false for (the kernel's
///   `Registry::pane_kind`) → declined.
pub fn plan_agent_pane(
    desks: &Desks,
    desk_id: DeskId,
    command: &AgentCommand,
    kinds: &dyn Fn(&str) -> bool,
) -> Option<Result<PanePlan, PaneRejection>> {
    match command {
        AgentCommand::SetLayout(_)
        | AgentCommand::AddPane(_)
        | AgentCommand::RemovePane(_)
        | AgentCommand::FocusPane(_)
        | AgentCommand::SetKind(_)
        | AgentCommand::MovePane(_)
        | AgentCommand::Resize(_)
        | AgentCommand::Popup(_) => {}
        _ => return None,
    }
    let kind = command.command_kind();
    let Some(desk) = desks.all().iter().find(|t| t.id == desk_id) else {
        return Some(Err(unknown_desk(kind, desk_id).into()));
    };
    // Structural verbs are active-desk scoped (see rustdoc); focus and an
    // answer, which places nothing, are not.
    let placed = match command {
        AgentCommand::FocusPane(_) => false,
        AgentCommand::AddPane(cmd) => !cmd.provisional,
        _ => true,
    };
    if placed && desks.active_id() != Some(desk_id) {
        return Some(Err(pane_requires_active_desk(kind).into()));
    }

    // `Empty` (a bare desk) has no `PaneLayout` — every pane
    // lookup below naturally resolves to "not found" / a 0 count, so the
    // existing `unknown_pane`/`unknown_pane_at` rejections (and `SetLayout`'s
    // grow-or-rebind gate, which only ever rejects a SHRINK) already cover an
    // agent pane-structure command against a pane-less desk; no new
    // rejection class needed.
    let grid = desk.layout.as_grid();

    Some(match command {
        AgentCommand::SetLayout(cmd) => {
            let current_count = grid.map_or(0, |g| g.pane_ids().len());
            let target_count = cmd.preset.pane_count();
            if target_count < current_count {
                return Some(Err(PaneRejection::Runtime {
                    code: taji_chart_objects::RuntimeRejectionCode::WouldCloseUserPanes,
                    message: format!(
                        "`{:?}` holds {target_count} pane(s) but the desk has \
                         {current_count} — applying it would close panes, which \
                         set_layout never does (grow-or-rebind only); use \
                         chart.remove_pane for agent panes, or pick a larger preset",
                        cmd.preset
                    ),
                }));
            }
            let mut slots = Vec::with_capacity(cmd.panes.len());
            for (ix, slot) in cmd.panes.iter().enumerate() {
                let symbol = match &slot.symbol {
                    Some(raw) => match parse_item(raw) {
                        Ok(sym) => Some(sym),
                        Err(message) => {
                            return Some(Err(IngestRejection::single(
                                kind,
                                SchemaViolation::new(
                                    ViolationCode::TypeMismatch,
                                    format!("/panes/{ix}/symbol"),
                                    message,
                                ),
                            )
                            .into()));
                        }
                    },
                    None => None,
                };
                slots.push(SlotSpec {
                    slot: slot.slot,
                    symbol,
                    timeframe: slot.timeframe,
                    window: slot.window.as_ref().map(|w| (*w).clone().into()),
                    window_label: slot.window.as_ref().and_then(|w| w.label.clone()),
                    kind: slot.kind.as_ref().map(pane_kind_of),
                });
                if let Some(rejection) = undeclared(
                    kind,
                    slots.last().and_then(|spec| spec.kind.as_ref()),
                    format!("/panes/{ix}/kind"),
                    kinds,
                ) {
                    return Some(Err(rejection));
                }
            }
            // Slot i is the tree's i-th pane in slot order, or a new chart pane.
            Ok(PanePlan::SetLayout {
                preset: cmd.preset,
                slots,
                active_slot: cmd.active_slot,
            })
        }
        AgentCommand::AddPane(cmd) => {
            if let Some(anchor) = cmd.anchor_pane_id
                && !cmd.provisional
                && grid.is_none_or(|g| g.pane(anchor).is_none())
            {
                return Some(Err(unknown_pane_at(kind, anchor, "/anchor_pane_id").into()));
            }
            let pane_kind = cmd
                .kind
                .as_ref()
                .map_or(PaneKindRecord::Chart, pane_kind_of);
            if let Some(rejection) = undeclared(kind, Some(&pane_kind), "/kind".into(), kinds) {
                return Some(Err(rejection));
            }
            let word = crate::stock_panes::word(&pane_kind);
            if let Err(refused) = crate::stock_panes::check(&word, &cmd.props).and_then(|()| {
                crate::stock_panes::answerable(&word, &cmd.props, &serde_json::Value::Null)
            }) {
                return Some(Err(props_refused(kind, &refused).into()));
            }
            if cmd.provisional {
                let leased = cmd.lease.as_ref().and_then(|lease| lease.symbol.as_deref());
                if let Some(Err(message)) = leased.map(parse_item) {
                    return Some(Err(IngestRejection::single(
                        kind,
                        SchemaViolation::new(ViolationCode::TypeMismatch, "/lease/symbol", message),
                    )
                    .into()));
                }
                return Some(Ok(PanePlan::AddAnswer {
                    kind: pane_kind,
                    props: cmd.props.clone(),
                    lease: cmd.lease.clone(),
                }));
            }
            // Layer B gave any kind but a chart neither.
            let symbol = match &cmd.symbol {
                Some(raw) => match parse_item(raw) {
                    Ok(symbol) => Some(symbol),
                    Err(message) => {
                        return Some(Err(IngestRejection::single(
                            kind,
                            SchemaViolation::new(ViolationCode::TypeMismatch, "/symbol", message),
                        )
                        .into()));
                    }
                },
                None => None,
            };
            Ok(PanePlan::AddPane {
                anchor_pane_id: cmd.anchor_pane_id,
                position: cmd
                    .position
                    .unwrap_or(taji_chart_objects::AgentPanePosition::Right),
                kind: pane_kind,
                symbol,
                timeframe: cmd.timeframe,
                window: cmd.window.as_ref().map(|w| (*w).clone().into()),
                window_label: cmd.window.as_ref().and_then(|w| w.label.clone()),
                props: cmd.props.clone(),
            })
        }
        AgentCommand::SetKind(cmd) => {
            if grid.and_then(|g| g.pane_kind(cmd.pane_id)).is_none() {
                return Some(Err(unknown_pane(kind, cmd.pane_id).into()));
            }
            let to = pane_kind_of(&cmd.kind);
            if let Some(rejection) = undeclared(kind, Some(&to), "/kind".into(), kinds) {
                return Some(Err(rejection));
            }
            let symbol = match &cmd.symbol {
                Some(raw) => match parse_item(raw) {
                    Ok(symbol) => Some(symbol),
                    Err(message) => {
                        return Some(Err(IngestRejection::single(
                            kind,
                            SchemaViolation::new(ViolationCode::TypeMismatch, "/symbol", message),
                        )
                        .into()));
                    }
                },
                None => None,
            };
            Ok(PanePlan::SetKind {
                pane_id: cmd.pane_id,
                kind: to,
                symbol,
                timeframe: cmd.timeframe,
            })
        }
        AgentCommand::RemovePane(cmd) => {
            if grid.is_none_or(|g| g.pane(cmd.pane_id).is_none()) {
                return Some(Err(unknown_pane(kind, cmd.pane_id).into()));
            }
            if !desk.agent_pane_provenance.contains_key(&cmd.pane_id) {
                return Some(Err(IngestRejection::single(
                    kind,
                    SchemaViolation::with_suggestion(
                        ViolationCode::UnsupportedCommand,
                        "/pane_id",
                        format!(
                            "pane {} was created by the user — only panes this agent created can be removed",
                            cmd.pane_id
                        ),
                        "leave user panes alone; the user closes their own panes"
                            .to_string(),
                    ),
                )
                .into()));
            }
            if grid.and_then(taji_pane_layout::PaneLayout::active_pane) == Some(cmd.pane_id) {
                return Some(Err(IngestRejection::single(
                    kind,
                    SchemaViolation::with_suggestion(
                        ViolationCode::UnsupportedCommand,
                        "/pane_id",
                        format!(
                            "pane {} is the currently-active pane — removing the pane the user is looking at is not allowed; focus another pane first",
                            cmd.pane_id
                        ),
                        "focus another pane first, or leave it open".to_string(),
                    ),
                )
                .into()));
            }
            Ok(PanePlan::RemovePane {
                pane_id: cmd.pane_id,
            })
        }
        AgentCommand::FocusPane(cmd) => {
            if desk.answers.iter().any(|a| a.pane_id == cmd.pane_id) {
                return Some(Ok(PanePlan::FocusAnswer {
                    pane_id: cmd.pane_id,
                }));
            }
            if grid.is_none_or(|g| g.pane(cmd.pane_id).is_none()) {
                return Some(Err(unknown_pane(kind, cmd.pane_id).into()));
            }
            Ok(PanePlan::FocusPane {
                pane_id: cmd.pane_id,
            })
        }
        AgentCommand::MovePane(cmd) => {
            let active = desk.active_layout();
            let shelved = |id: u32| {
                desk.layouts
                    .iter()
                    .find(|slot| slot.id == id)
                    .and_then(|slot| slot.shelved.as_ref())
                    .map(taji_pane_layout::ShelvedLayout::pane_ids)
            };
            let held = |layout: Option<u32>, pane: u32| match layout {
                Some(id) if Some(id) != active => {
                    shelved(id).is_some_and(|ids| ids.contains(&pane))
                }
                _ => grid.is_some_and(|g| g.pane(pane).is_some()),
            };
            if let Some(to) = cmd.layout
                && !desk.layouts.iter().any(|slot| slot.id == to)
            {
                return Some(Err(IngestRejection::single(
                    kind,
                    SchemaViolation::new(
                        ViolationCode::UnknownLayout,
                        "/layout",
                        format!("no layout {to}"),
                    ),
                )
                .into()));
            }
            // Without `layout` the pane is the active layout's.
            let from = match cmd.layout {
                Some(_) => std::iter::once(active)
                    .chain(desk.layouts.iter().map(|slot| Some(slot.id)))
                    .find(|&layout| held(layout, cmd.pane_id)),
                None => held(active, cmd.pane_id).then_some(active),
            };
            let Some(from) = from else {
                return Some(Err(unknown_pane(kind, cmd.pane_id).into()));
            };
            let to = cmd.layout.or(from);
            if let Some(anchor) = cmd.anchor_pane_id
                && !held(to, anchor)
            {
                return Some(Err(unknown_pane_at(kind, anchor, "/anchor_pane_id").into()));
            }
            Ok(PanePlan::MovePane {
                pane_id: cmd.pane_id,
                anchor_pane_id: cmd.anchor_pane_id,
                position: cmd.position,
                layout: (from != active || to != active).then_some(to).flatten(),
            })
        }
        AgentCommand::Resize(cmd) => {
            if grid
                .and_then(taji_pane_layout::PaneLayout::tree)
                .is_none_or(|tree| !tree.splits().contains(&cmd.split))
            {
                return Some(Err(IngestRejection::single(
                    kind,
                    SchemaViolation::new(
                        ViolationCode::UnknownSplit,
                        "/split",
                        format!("split {} is not a split of the layout", cmd.split),
                    ),
                )
                .into()));
            }
            Ok(PanePlan::Resize {
                split: cmd.split,
                at: cmd.at,
            })
        }
        AgentCommand::Popup(cmd) => {
            let to = pane_kind_of(&cmd.kind);
            if let Some(rejection) = undeclared(kind, Some(&to), "/kind".into(), kinds) {
                return Some(Err(rejection));
            }
            let symbol = match &cmd.symbol {
                Some(raw) => match parse_item(raw) {
                    Ok(symbol) => Some(symbol),
                    Err(message) => {
                        return Some(Err(IngestRejection::single(
                            kind,
                            SchemaViolation::new(ViolationCode::TypeMismatch, "/symbol", message),
                        )
                        .into()));
                    }
                },
                None => None,
            };
            Ok(PanePlan::Popup {
                kind: to,
                symbol,
                timeframe: cmd.timeframe,
                rect: cmd.rect,
            })
        }
        _ => unreachable!("classified as pane-structure above"),
    })
}

/// Props refused by the kind's schema, at `/props`.
#[must_use]
pub fn props_refused(kind: &str, refused: &crate::stock_panes::Refused) -> IngestRejection {
    let (code, message) = match refused {
        crate::stock_panes::Refused::NoProps => (
            ViolationCode::NoProps,
            "this pane kind holds no props".to_string(),
        ),
        crate::stock_panes::Refused::Bad(why) => (ViolationCode::BadProps, why.clone()),
    };
    IngestRejection::single(kind, SchemaViolation::new(code, "/props", message))
}

/// Structural pane verbs routed to a desk the user is not viewing — the
/// nav-switch v1 posture (pane construction rides App-global pipeline +
/// reveal machinery scoped to the active desk). Transient; the message
/// tells the model what to relay.
fn pane_requires_active_desk(kind: &str) -> IngestRejection {
    IngestRejection::single(
        kind,
        SchemaViolation::with_suggestion(
            ViolationCode::UnsupportedCommand,
            "",
            "the target desk is not the one the user is viewing — pane-structure tools only apply to the visible desk",
            "tell the user to switch to this desk, or retry when it is active".to_string(),
        ),
    )
}

/// Map a layout-engine refusal ([`PaneLayoutError`]) into the model's
/// structured rejection, the message the engine's own: no room to split and a
/// popup of another kind are the live state's (`no_room`, `popup_open`), an
/// unknown pane, split or layout the reference's, the rest `OutOfRange`.
///
/// [`PaneLayoutError`]: taji_pane_layout::PaneLayoutError
#[must_use]
pub fn pane_layout_rejection(kind: &str, err: &taji_pane_layout::PaneLayoutError) -> PaneRejection {
    use taji_chart_objects::RuntimeRejectionCode as R;
    use taji_pane_layout::{PaneLayoutError as E, TreeError as T};
    let runtime = |code| PaneRejection::Runtime {
        code,
        message: err.to_string(),
    };
    let (code, pointer) = match err {
        E::Tree(T::NoRoom) => return runtime(R::NoRoom),
        E::PopupOpen => return runtime(R::PopupOpen),
        E::Tree(T::UnknownPane(_)) => (ViolationCode::UnknownPane, ""),
        E::Tree(T::UnknownSplit(_)) => (ViolationCode::UnknownSplit, "/split"),
        E::UnknownLayout(_) => (ViolationCode::UnknownLayout, "/layout"),
        _ => (ViolationCode::OutOfRange, ""),
    };
    PaneRejection::Schema(IngestRejection::single(
        kind,
        SchemaViolation::new(code, pointer, err.to_string()),
    ))
}

/// `unknown_pane` with a caller-supplied pointer (the add_pane anchor's
/// `/anchor_pane_id` vs the default `/pane_id`).
fn unknown_pane_at(kind: &str, pane_id: u32, pointer: &str) -> IngestRejection {
    IngestRejection::single(
        kind,
        SchemaViolation::new(
            ViolationCode::UnknownPane,
            pointer,
            format!("pane {pane_id} is not a pane of the routed desk"),
        ),
    )
}

/// Map the engine's explicit-navigation refusal into the model's structured
/// rejection (the OUT-OF-EXTENT rejection carries the
/// available extent — the window is never clamped). `start_utc`/`end_utc`
/// are the request, so the out-of-extent case can point at the offending
/// bound(s) precisely.
#[must_use]
pub fn visible_range_rejection(
    kind: &str,
    start_utc: i64,
    end_utc: i64,
    err: VisibleRangeError,
) -> IngestRejection {
    match err {
        VisibleRangeError::NoData => IngestRejection::single(
            kind,
            SchemaViolation::new(
                ViolationCode::PaneNotReady,
                "",
                "the pane has no loaded bars to navigate",
            ),
        ),
        VisibleRangeError::OutOfExtent {
            data_start_utc,
            data_end_utc,
        } => {
            let extent =
                format!("loaded data covers [{data_start_utc}, {data_end_utc}] UTC seconds");
            let mut violations = Vec::new();
            if start_utc < data_start_utc {
                violations.push(SchemaViolation::with_suggestion(
                    ViolationCode::OutOfRange,
                    "/from",
                    format!("from {start_utc} is before the loaded data — {extent}"),
                    "the window is never clamped; request one inside the extent".to_string(),
                ));
            }
            if end_utc > data_end_utc {
                violations.push(SchemaViolation::with_suggestion(
                    ViolationCode::OutOfRange,
                    "/to",
                    format!("to {end_utc} is after the loaded data — {extent}"),
                    "the window is never clamped; request one inside the extent".to_string(),
                ));
            }
            if violations.is_empty() {
                // Defensive: the engine said out-of-extent but neither bound
                // compares outside (e.g. an inverted-window normalization
                // nuance) — still honest, still carries the extent.
                violations.push(SchemaViolation::new(
                    ViolationCode::OutOfRange,
                    "",
                    format!("window outside the loaded data — {extent}"),
                ));
            }
            IngestRejection {
                command_kind: Some(kind.to_string()),
                violations,
            }
        }
        VisibleRangeError::NoBarsInWindow => IngestRejection::single(
            kind,
            SchemaViolation::with_suggestion(
                ViolationCode::OutOfRange,
                "",
                "the window contains no bars (it falls in a desk gap)",
                "pick bar times from the desk context".to_string(),
            ),
        ),
        VisibleRangeError::TooManyBars { bars, max } => IngestRejection::single(
            kind,
            SchemaViolation::with_suggestion(
                ViolationCode::OutOfRange,
                "",
                format!("the window spans {bars} bars; at most {max} can be visible"),
                "narrow the window or switch to a coarser timeframe first".to_string(),
            ),
        ),
        // `VisibleRangeError` is #[non_exhaustive]: a future refusal class
        // degrades to its Display, never silently succeeds.
        other => IngestRejection::single(
            kind,
            SchemaViolation::new(ViolationCode::OutOfRange, "", other.to_string()),
        ),
    }
}

/// `set_symbol`/`set_timeframe` routed to a desk the user is not viewing.
/// v1 limit (the ticker-switch path is active-desk scoped — see
/// [`plan_agent_nav`]); transient, so the message tells the model what to
/// relay rather than implying the tool is unsupported.
fn nav_requires_active_desk(kind: &str) -> IngestRejection {
    IngestRejection::single(
        kind,
        SchemaViolation::with_suggestion(
            ViolationCode::UnsupportedCommand,
            "",
            "the target pane's desk is not the one the user is viewing — \
             symbol/timeframe navigation only applies to the visible desk",
            "tell the user to switch to this desk, or retry when it is active".to_string(),
        ),
    )
}

/// `set_visible_range` against a pane that has not revealed authoritative
/// data yet (skeleton up / no reveal). Transient — `pane_not_ready`.
fn pane_not_ready(kind: &str, pane_id: u32) -> IngestRejection {
    IngestRejection::single(
        kind,
        SchemaViolation::new(
            ViolationCode::PaneNotReady,
            "/pane_id",
            format!(
                "pane {pane_id} is still loading its chart data — it has no \
                 authoritative extent to navigate yet; retry after data arrives \
                 (the next desk context shows the loaded state)"
            ),
        ),
    )
}

/// `desk_id` did not resolve to a live desk.
fn unknown_desk(kind: &str, desk_id: DeskId) -> IngestRejection {
    IngestRejection::single(
        kind,
        SchemaViolation::new(
            ViolationCode::UnknownDesk,
            "",
            format!("desk {desk_id:?} is not live in this engine"),
        ),
    )
}

/// `pane_id` did not resolve to a chart pane in the routed desk.
fn unknown_chart_pane(kind: &str, pane_id: u32) -> IngestRejection {
    IngestRejection::single(
        kind,
        SchemaViolation::new(
            ViolationCode::UnknownPane,
            "/pane_id",
            format!("pane {pane_id} is not a chart pane of the routed desk"),
        ),
    )
}

/// `pane_id` did not resolve to a pane in the routed desk.
fn unknown_pane(kind: &str, pane_id: u32) -> IngestRejection {
    IngestRejection::single(
        kind,
        SchemaViolation::new(
            ViolationCode::UnknownPane,
            "/pane_id",
            format!("pane {pane_id} is not a pane of the routed desk"),
        ),
    )
}

/// An annotation `update`/`set_anchors` referenced an id that is not a live
/// annotation in the resolved pane's set.
fn unknown_object(kind: &str, id: ObjectId) -> IngestRejection {
    IngestRejection::single(
        kind,
        SchemaViolation::new(
            ViolationCode::UnknownObject,
            "/id",
            format!(
                "object {} is not a live annotation in the target pane",
                id.0
            ),
        ),
    )
}

/// A `delete_object` referenced an id that resolved on NEITHER seam (the
/// dual-seam peek checked the annotation set AND the pane
/// objects).
fn unknown_object_dual_seam(kind: &str, id: ObjectId) -> IngestRejection {
    IngestRejection::single(
        kind,
        SchemaViolation::new(
            ViolationCode::UnknownObject,
            "/id",
            format!(
                "object {} is neither a live annotation nor a live indicator in the target pane",
                id.0
            ),
        ),
    )
}

/// An indicator `update`/`remove` referenced an id that is not a live
/// indicator in the resolved pane's chart-objects.
fn unknown_indicator_object(kind: &str, id: ObjectId) -> IngestRejection {
    IngestRejection::single(
        kind,
        SchemaViolation::new(
            ViolationCode::UnknownObject,
            "/id",
            format!("object {} is not a live indicator in the target pane", id.0),
        ),
    )
}

/// Map an apply-time [`ChartCommandError`] to a structured rejection. On the
/// annotation seam this is essentially unreachable after peek-first +
/// fresh-id mint; on the pane-objects seam the `Registry` arms are the LIVE
/// rejection classes for catalog-bind (unknown/disabled definition, host-side
/// param-schema violations).
fn apply_error_rejection(kind: &str, err: &ChartCommandError) -> IngestRejection {
    // The registry arms carry model-actionable pointers + messages.
    if let ChartCommandError::Registry(reg) = err {
        let (code, pointer, message, suggestion) = match reg {
            RegistryError::HandleMissing { definition } => (
                ViolationCode::UnknownIndicator,
                "/definition",
                format!("no catalog indicator named {definition}"),
                Some("pick a definition from the catalog".to_string()),
            ),
            RegistryError::VersionMissing { message } => (
                ViolationCode::UnknownIndicator,
                "/definition",
                message.clone(),
                None,
            ),
            RegistryError::InvalidParams { message } => (
                ViolationCode::InvalidParams,
                "/params",
                message.clone(),
                Some(
                    "see the indicator's `schema` on `read/catalog/indicator/<definition>`"
                        .to_string(),
                ),
            ),
            RegistryError::TypeMismatch => (
                ViolationCode::UnknownObject,
                "/id",
                "object is not an indicator binding".to_string(),
                None,
            ),
            // `#[non_exhaustive]` — a future registry error degrades to the
            // generic apply-failure shape below.
            _ => (
                ViolationCode::CrossFieldInvariant,
                "",
                reg.to_string(),
                None,
            ),
        };
        let violation = match suggestion {
            Some(s) => SchemaViolation::with_suggestion(code, pointer, message, s),
            None => SchemaViolation::new(code, pointer, message),
        };
        return IngestRejection::single(kind, violation);
    }
    let (code, pointer) = match err {
        ChartCommandError::UnknownObject { .. } => (ViolationCode::UnknownObject, "/id"),
        // `set_anchors` against a live annotation of a DIFFERENT shape (e.g.
        // rectangle anchors on a trendline) — the most likely set_anchors apply
        // failure. Point the model at `/anchors` so it can fix the `kind`.
        ChartCommandError::AnchorShapeMismatch { .. } => {
            (ViolationCode::CrossFieldInvariant, "/anchors")
        }
        ChartCommandError::PositionSideOrder { .. } => {
            (ViolationCode::CrossFieldInvariant, "/anchors/payload")
        }
        // An indicator command dispatched without a registry — this engine
        // path cannot apply it (the App always supplies one in production).
        ChartCommandError::RegistryRequired => (ViolationCode::UnsupportedCommand, ""),
        // DuplicateObject / Locked / SpatialIndexInvariantViolation:
        // structurally valid commands the engine could not apply to the
        // current state. `#[non_exhaustive]` requires the wildcard regardless.
        _ => (ViolationCode::CrossFieldInvariant, ""),
    };
    IngestRejection::single(kind, SchemaViolation::new(code, pointer, err.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(text: &str) -> Subject {
        text.parse().expect("an item")
    }
    use taji_chart_objects::{
        AddAnnotationCmd, AgentAnnotationPatch, AgentLineWidth, AgentStyle, Anchor, Annotation,
        AnnotationAnchors, AnnotationPrimitive, AnnotationScope, ClearableLabel, DeleteObjectCmd,
        HorizontalV1, LineStyle, SetAnchorsCmd, UpdateAnnotationCmd,
    };
    use taji_pane_layout::{Desk, Link, PaneLayout};
    use taji_types::Timeframe;

    const PANE: u32 = 1;

    fn agent_style() -> AgentStyle {
        AgentStyle {
            color: "#3b82f6".to_string(),
            opacity: 0.8,
            width: AgentLineWidth::Medium,
            line_style: LineStyle::Solid,
            text: None,
        }
    }

    fn horizontal_add(pane_id: u32, price: f64) -> AgentCommand {
        AgentCommand::AddAnnotation(AddAnnotationCmd {
            pane_id,
            primitive: AnnotationPrimitive::Horizontal(HorizontalV1 {
                anchor: Anchor::PriceOnly { price },
            }),
            style: agent_style(),
            scope: AnnotationScope::Desk,
            label: Some("resistance".to_string()),
        })
    }

    /// Dispatch with throwaway provenance params (fresh turn, no
    /// model, no registry), projecting the outcome to its symbol — for the
    /// routing/rejection tests that don't assert the stamp or the minted id.
    /// The dedicated provenance test calls the full fn with explicit values.
    fn dispatch(
        stack: &mut Desks,
        tid: DeskId,
        command: AgentCommand,
    ) -> Result<Subject, IngestRejection> {
        dispatch_agent_chart_command(stack, tid, Some(TurnId::new()), None, None, command)
            .map(|o| o.symbol)
    }

    /// Dispatch with the stub indicator registry attached (the pane-objects
    /// seam tests).
    fn dispatch_with_registry(
        stack: &mut Desks,
        tid: DeskId,
        registry: &StubRegistry,
        command: AgentCommand,
    ) -> Result<DispatchOutcome, IngestRejection> {
        dispatch_agent_chart_command(
            stack,
            tid,
            Some(TurnId::new()),
            None,
            Some(registry),
            command,
        )
    }

    /// Dispatch as the window does: no turn, stamped `user`.
    fn window_with_registry(
        stack: &mut Desks,
        tid: DeskId,
        command: AgentCommand,
    ) -> Result<DispatchOutcome, IngestRejection> {
        dispatch_agent_chart_command(stack, tid, None, None, Some(&StubRegistry), command)
    }

    /// A `Desks` whose sole desk has one `AAPL` chart pane at `PANE`.
    /// The id is minted via `mint_pane_id` then inserted — exactly how
    /// production installs a pane — so the `next_pane_id` counter stays
    /// consistent with the live pane. The first mint returns 1, so
    /// it coincides with the `PANE` the test commands target; pre-seeding
    /// `insert_pane_with(1, …)` while the counter still points at 1 (its
    /// initial value) would be a latent collision trap for any later test that
    /// mints.
    fn stack_with_chart_pane() -> Desks {
        let mut stack = Desks::empty();
        stack.add(Desk::new(PaneLayout::create()));
        let pane = stack.mint_pane_id();
        assert_eq!(pane, PANE, "first minted pane id is the PANE constant");
        stack
            .active_mut()
            .unwrap()
            .layout
            .as_grid_mut()
            .expect("test fixture constructs Grid")
            .insert_pane_with(pane, |id| {
                Box::new(taji_chart::ChartPane::new(
                    id,
                    taji_chart::ChartEngine::new(800.0, 600.0),
                    taji_chart::ChartBinding::new(crate::it("equity:AAPL"), Timeframe::FiveMinute),
                ))
            });
        stack
            .active_mut()
            .unwrap()
            .layout
            .as_grid_mut()
            .unwrap()
            .set_workspace_layout(taji_pane_layout::Tree::single(pane))
            .expect("the one pane is the root");
        stack
    }

    // ---- Stub indicator registry ---------------------------------------

    /// Minimal `ChartObject` standing in for the host's `IndicatorBinding`,
    /// with the `snapshot()` + `display_label()` overrides the dispatcher's
    /// pane-objects peek and the recording seam's snapshot capture need.
    #[derive(Debug)]
    struct StubBinding {
        id: taji_chart_objects::ObjectId,
        source: ChartObjectSource,
        definition: String,
        params: serde_json::Value,
    }

    impl taji_chart_objects::ChartObject for StubBinding {
        fn id(&self) -> taji_chart_objects::ObjectId {
            self.id
        }
        fn source(&self) -> &ChartObjectSource {
            &self.source
        }
        fn aabb(&self) -> taji_chart_objects::ChartAabb {
            taji_chart_objects::ChartAabb {
                time_min: 0.0,
                time_max: 0.0,
                price_min: 0.0,
                price_max: 0.0,
            }
        }
        fn snapshot(&self) -> taji_chart_objects::ChartObjectSnapshot {
            taji_chart_objects::ChartObjectSnapshot {
                id: self.id,
                source: self.source.clone(),
                z_index: 0,
                visible: true,
                locked: false,
                aabb: self.aabb(),
                kind_payload: ChartObjectSnapshotPayload::Indicator(
                    taji_chart_objects::IndicatorBindingSnapshot {
                        definition: self.definition.clone(),
                        params: self.params.clone(),
                    },
                ),
            }
        }
        fn display_label(&self) -> String {
            format!("Stub({})", self.params["period"])
        }
        fn as_any_mut(&mut self) -> &mut dyn core::any::Any {
            self
        }
        fn as_any(&self) -> &dyn core::any::Any {
            self
        }
    }

    /// Registry double: builds [`StubBinding`]s and rewrites their params in
    /// place. `KNOWN` is the catalog; anything else is `HandleMissing`
    /// (the catalog-bind rejection path).
    struct StubRegistry;

    const KNOWN: &str = "macd@1";

    impl taji_chart_objects::IndicatorRegistry for StubRegistry {
        fn get_or_build(
            &self,
            definition: &str,
            params: serde_json::Value,
            id: taji_chart_objects::ObjectId,
            source: ChartObjectSource,
        ) -> Result<Box<dyn taji_chart_objects::ChartObject>, RegistryError> {
            if definition != KNOWN {
                return Err(RegistryError::HandleMissing {
                    definition: definition.to_string(),
                });
            }
            Ok(Box::new(StubBinding {
                id,
                source,
                definition: definition.to_string(),
                params,
            }))
        }

        fn apply_update_params(
            &self,
            obj: &mut dyn taji_chart_objects::ChartObject,
            new_params: serde_json::Value,
        ) -> Result<(), RegistryError> {
            let binding = obj
                .as_any_mut()
                .downcast_mut::<StubBinding>()
                .ok_or(RegistryError::TypeMismatch)?;
            // A negative period is the stub's one invalid param.
            if new_params["period"]
                .as_i64()
                .is_some_and(|period| period < 0)
            {
                return Err(RegistryError::InvalidParams {
                    message: "period must be positive".to_string(),
                });
            }
            binding.params = new_params;
            Ok(())
        }
    }

    fn add_indicator(pane_id: u32) -> AgentCommand {
        AgentCommand::AddIndicator(taji_chart_objects::AddIndicatorCmd {
            pane_id,
            definition: KNOWN.to_string(),
            params: serde_json::json!({ "period": 20 }),
        })
    }

    fn flags(stack: &Desks, edits: &crate::undo_arbitration::Edits) -> (bool, bool) {
        crate::undo_arbitration::availability(stack.active().unwrap(), edits)
    }

    fn step(
        stack: &mut Desks,
        edits: &mut crate::undo_arbitration::Edits,
        redo: bool,
    ) -> Option<crate::undo_arbitration::UndoScope> {
        crate::undo_arbitration::step(
            stack.active_mut().unwrap(),
            edits,
            Some(&StubRegistry),
            redo,
        )
        .map(|(target, _)| target.scope)
    }

    fn focus(stack: &mut Desks, pane: u32) {
        let grid = stack.active_mut().unwrap().layout.as_grid_mut().unwrap();
        grid.set_active_pane(pane).expect("a live pane");
    }

    /// `desk/<id>/undo` answers what the next `chart/undo` and `chart/redo`
    /// would do: over the three scopes, on the focused pane alone.
    #[test]
    fn undo_availability_follows_every_scope_and_the_focus() {
        use crate::undo_arbitration::{Edits, UndoScope};
        let mut stack = stack_with_chart_pane();
        let tid = stack.active_id().unwrap();
        let mut edits = Edits::new();
        focus(&mut stack, PANE);
        assert_eq!(flags(&stack, &edits), (false, false), "a fresh Desk");

        dispatch(&mut stack, tid, horizontal_add(PANE, 100.0)).expect("a drawing");
        assert_eq!(flags(&stack, &edits), (true, false));
        dispatch_with_registry(&mut stack, tid, &StubRegistry, add_indicator(PANE))
            .expect("an indicator");
        let main = taji_pane_layout::ViewPane {
            main: true,
            indicators: vec![],
            share: 1.0,
            collapsed: false,
            maximized: false,
            log: false,
        };
        edits.entry((tid, PANE)).or_default().record(
            crate::undo_arbitration::Viewed::Panes(vec![]),
            crate::undo_arbitration::Viewed::Panes(vec![main]),
        );

        for (scope, after) in [
            (UndoScope::Panes, (true, true)),
            (UndoScope::PaneObjects, (true, true)),
            (UndoScope::Annotations, (false, true)),
        ] {
            assert_eq!(step(&mut stack, &mut edits, false), Some(scope));
            assert_eq!(flags(&stack, &edits), after, "after undoing {scope:?}");
        }
        assert_eq!(step(&mut stack, &mut edits, false), None);
        for (scope, after) in [
            (UndoScope::Annotations, (true, true)),
            (UndoScope::PaneObjects, (true, true)),
            (UndoScope::Panes, (true, false)),
        ] {
            assert_eq!(step(&mut stack, &mut edits, true), Some(scope));
            assert_eq!(flags(&stack, &edits), after, "after redoing {scope:?}");
        }

        let other = stack.mint_pane_id();
        let line = stack.mint_pane_id();
        let grid = stack.active_mut().unwrap().layout.as_grid_mut().unwrap();
        grid.insert_pane_with(other, |id| {
            Box::new(taji_chart::ChartPane::new(
                id,
                taji_chart::ChartEngine::new(800.0, 600.0),
                taji_chart::ChartBinding::new(crate::it("equity:MSFT"), Timeframe::FiveMinute),
            ))
        });
        grid.set_workspace_layout(crate::fake::columns(&[PANE, other], || line))
            .expect("both panes are live");
        focus(&mut stack, other);
        assert_eq!(
            flags(&stack, &edits),
            (false, false),
            "the focused pane's alone"
        );
        focus(&mut stack, PANE);
        assert_eq!(flags(&stack, &edits), (true, false));
    }

    /// A new edit ends redo across every scope: after an indicator is undone
    /// and a line drawn, redo does not bring the indicator back, even once the
    /// line is undone; and a change undone below it replays in order.
    #[test]
    fn a_new_edit_in_one_scope_ends_the_redo_of_the_others() {
        use crate::undo_arbitration::{Edits, UndoScope};
        let mut stack = stack_with_chart_pane();
        let tid = stack.active_id().unwrap();
        let mut edits = Edits::new();
        focus(&mut stack, PANE);
        let with = |stack: &mut Desks, command| {
            let tid = stack.active_id().unwrap();
            dispatch_with_registry(stack, tid, &StubRegistry, command).expect("an edit");
        };

        with(&mut stack, add_indicator(PANE));
        assert_eq!(
            step(&mut stack, &mut edits, false),
            Some(UndoScope::PaneObjects)
        );
        assert_eq!(flags(&stack, &edits), (false, true));
        dispatch(&mut stack, tid, horizontal_add(PANE, 100.0)).expect("a drawing");
        assert_eq!(
            flags(&stack, &edits),
            (true, false),
            "the drawing ends redo"
        );
        assert_eq!(step(&mut stack, &mut edits, true), None);
        assert_eq!(
            step(&mut stack, &mut edits, false),
            Some(UndoScope::Annotations)
        );
        assert_eq!(
            step(&mut stack, &mut edits, true),
            Some(UndoScope::Annotations),
            "only the drawing replays"
        );
        assert_eq!(
            step(&mut stack, &mut edits, true),
            None,
            "never the indicator"
        );

        // Two indicators, the second undone, a drawing made and undone, the
        // first undone: redo replays the first indicator then the drawing.
        let mut stack = stack_with_chart_pane();
        let tid = stack.active_id().unwrap();
        let mut edits = Edits::new();
        focus(&mut stack, PANE);
        with(&mut stack, add_indicator(PANE));
        with(&mut stack, add_indicator(PANE));
        assert_eq!(
            step(&mut stack, &mut edits, false),
            Some(UndoScope::PaneObjects)
        );
        dispatch(&mut stack, tid, horizontal_add(PANE, 100.0)).expect("a drawing");
        assert_eq!(
            step(&mut stack, &mut edits, false),
            Some(UndoScope::Annotations)
        );
        assert_eq!(
            step(&mut stack, &mut edits, false),
            Some(UndoScope::PaneObjects)
        );
        for scope in [UndoScope::PaneObjects, UndoScope::Annotations] {
            assert_eq!(step(&mut stack, &mut edits, true), Some(scope));
        }
        assert_eq!(
            step(&mut stack, &mut edits, true),
            None,
            "the second indicator was undone before the drawing was made"
        );
    }

    /// An inverse that does not apply is no step: the answer is the no-op one,
    /// not the act.
    #[test]
    fn a_step_whose_inverse_fails_is_not_reported_done() {
        use crate::undo_arbitration::{Edits, UndoScope};
        let mut stack = stack_with_chart_pane();
        let tid = stack.active_id().unwrap();
        let mut edits = Edits::new();
        focus(&mut stack, PANE);
        dispatch_with_registry(&mut stack, tid, &StubRegistry, add_indicator(PANE))
            .expect("an indicator");
        assert_eq!(
            step(&mut stack, &mut edits, false),
            Some(UndoScope::PaneObjects)
        );
        // Re-adding an indicator needs the registry.
        let redone =
            crate::undo_arbitration::step(stack.active_mut().unwrap(), &mut edits, None, true);
        assert!(redone.is_none(), "{redone:?}");
    }

    /// The pane's chart-objects undo-stack depth (the record-on-Ok assert).
    fn pane_undo_len(stack: &Desks, pane_id: u32) -> usize {
        let desk = stack.active().unwrap();
        let pane = desk
            .layout
            .as_grid()
            .expect("test fixture stays Grid")
            .chart_pane(pane_id)
            .expect("test pane exists");
        let engine = pane.engine_ref();
        engine.chart_objects().undo_stack.len()
    }

    fn only_annotation(stack: &Desks, symbol: &Subject) -> Annotation {
        let set = stack
            .active()
            .unwrap()
            .annotations
            .get(symbol)
            .expect("annotation set exists for the resolved symbol");
        assert_eq!(set.state.objects.len(), 1, "exactly one annotation");
        set.state
            .objects
            .values()
            .next()
            .unwrap()
            .as_any()
            .downcast_ref::<Annotation>()
            .expect("the object is an Annotation")
            .clone()
    }

    #[test]
    fn add_resolves_pane_to_symbol_and_stamps_agent_provenance() {
        let mut stack = stack_with_chart_pane();
        let tid = stack.active_id().unwrap();
        let turn = TurnId::new();

        let outcome = dispatch_agent_chart_command(
            &mut stack,
            tid,
            Some(turn),
            Some("claude-haiku-4-5".to_string()),
            None,
            horizontal_add(PANE, 150.0),
        )
        .expect("valid add dispatches");
        assert_eq!(outcome.seam, DispatchSeam::Annotations);
        let key = outcome.symbol.clone();
        assert_eq!(key, item("equity:AAPL"), "pane_id resolved to its symbol");

        let ann = only_annotation(&stack, &key);
        // The outcome surfaces the minted id (the wire's answer
        // carries it back so the model can create-then-refine).
        assert_eq!(
            outcome.object_id,
            Some(ann.id),
            "the dispatch outcome carries the minted id"
        );
        assert_eq!(ann.label.as_deref(), Some("resistance"));
        // Engine-stamped provenance — Agent + the authenticated desk
        // + the live channel's turn tag + the desk's cached model.
        assert_eq!(ann.source.owner, ObjectOwner::Agent);
        assert_eq!(ann.source.desk_id, tid);
        assert_eq!(
            ann.source.turn_id,
            Some(turn),
            "turn_id stamped at dispatch"
        );
        assert_eq!(
            ann.source.model.as_deref(),
            Some("claude-haiku-4-5"),
            "desk model stamped at dispatch"
        );
    }

    /// The dual-seam peek takes the annotation set first, a registry at hand or not.
    #[test]
    fn delete_object_removes_a_live_annotation_on_its_own_seam() {
        let with: Option<&dyn IndicatorRegistry> = Some(&StubRegistry);
        for (case, registry) in [("no registry", None), ("a registry", with)] {
            let (mut stack, tid, key, id) = drawn(horizontal_add(PANE, 150.0));
            let outcome = dispatch_agent_chart_command(
                &mut stack,
                tid,
                Some(TurnId::new()),
                None,
                registry,
                AgentCommand::DeleteObject(DeleteObjectCmd { pane_id: PANE, id }),
            )
            .expect(case);
            assert_eq!(outcome.object_id, None, "{case}: a delete mints nothing");
            assert_eq!(outcome.seam, DispatchSeam::Annotations, "{case}");
            assert!(
                stack
                    .active()
                    .unwrap()
                    .annotations
                    .get(&key)
                    .is_some_and(|s| s.state.objects.is_empty()),
                "{case}: the annotation was removed"
            );
            assert_eq!(
                pane_undo_len(&stack, PANE),
                0,
                "{case}: pane stack untouched"
            );
        }
    }

    /// The drawing `add` makes, alone on its desk, and the symbol and id it is found by.
    fn drawn(add: AgentCommand) -> (Desks, DeskId, Subject, ObjectId) {
        let mut stack = stack_with_chart_pane();
        let tid = stack.active_id().unwrap();
        let key = dispatch(&mut stack, tid, add).expect("add ok");
        let id = only_annotation(&stack, &key).id;
        (stack, tid, key, id)
    }

    fn patch_drawing(stack: &mut Desks, tid: DeskId, id: ObjectId, patch: AgentAnnotationPatch) {
        dispatch(
            stack,
            tid,
            AgentCommand::UpdateAnnotation(UpdateAnnotationCmd {
                pane_id: PANE,
                id,
                patch,
            }),
        )
        .expect("update ok");
    }

    fn wire_patch(patch: serde_json::Value) -> AgentAnnotationPatch {
        serde_json::from_value(patch).expect("the wire's patch")
    }

    /// `update_annotation` sets or clears what its patch names, read back on the object's node.
    #[test]
    fn an_update_sets_what_its_patch_names_and_keeps_the_rest() {
        let (mut stack, tid, key, id) = drawn(horizontal_add(PANE, 150.0));
        let label = AgentAnnotationPatch {
            label: Some(ClearableLabel::Set("updated".to_string())),
            ..AgentAnnotationPatch::default()
        };
        patch_drawing(&mut stack, tid, id, label);
        let ann = only_annotation(&stack, &key);
        assert_eq!(ann.label.as_deref(), Some("updated"), "label patched");
        assert_eq!(ann.source.owner, ObjectOwner::Agent, "provenance kept");

        let (mut stack, tid, key, id) = drawn(horizontal_add(PANE, 150.0));
        let set = wire_patch(serde_json::json!({"group": {"set": "Levels"}}));
        patch_drawing(&mut stack, tid, id, set);
        let ann = only_annotation(&stack, &key);
        assert_eq!(ann.group.as_deref(), Some("Levels"));
        assert_eq!(serde_json::to_value(&ann).unwrap()["group"], "Levels");
        let clear = wire_patch(serde_json::json!({"group": "clear"}));
        patch_drawing(&mut stack, tid, id, clear);
        let ann = only_annotation(&stack, &key);
        assert_eq!(ann.group, None, "group cleared");
        assert!(serde_json::to_value(&ann).unwrap().get("group").is_none());

        let text = taji_chart_objects::TextStyle {
            color: "#dbdbdb".to_string(),
            size: 20,
            bold: true,
            italic: false,
            background: None,
            border: Some("#0097a7".to_string()),
            border_width: 3,
            wrap: true,
            title: Some("Entry".to_string()),
            visibility: None,
        };
        let mut add = horizontal_add(PANE, 150.0);
        if let AgentCommand::AddAnnotation(cmd) = &mut add {
            cmd.style.text = Some(text.clone());
        }
        let (mut stack, tid, key, id) = drawn(add);
        let restyle = AgentAnnotationPatch {
            style: Some(AgentStyle {
                color: "#ff0000".to_string(),
                ..agent_style()
            }),
            ..AgentAnnotationPatch::default()
        };
        patch_drawing(&mut stack, tid, id, restyle);
        let ann = only_annotation(&stack, &key);
        assert_eq!(ann.style.color, 0xffff0000, "colour restyled");
        assert_eq!(ann.style.text, Some(text), "text rows kept");
    }

    /// Visual order is the drawing's `z_index`: one past the symbol's highest when drawn, the first
    /// at 0, then what `update_annotation` sets, read back on the object's node.
    #[test]
    fn a_drawing_paints_over_the_symbols_others_until_a_patch_sets_its_z_index() {
        let (mut stack, tid, key, _) = drawn(horizontal_add(PANE, 150.0));
        dispatch(&mut stack, tid, horizontal_add(PANE, 160.0)).expect("add ok");
        let desk = stack.active().unwrap();
        let mut zs: Vec<i16> = desk.annotations[&key]
            .state
            .objects
            .values()
            .map(|o| o.z_index())
            .collect();
        zs.sort_unstable();
        assert_eq!(zs, vec![0, 1]);

        let (mut stack, tid, key, id) = drawn(horizontal_add(PANE, 150.0));
        let set = wire_patch(serde_json::json!({"z_index": 3}));
        patch_drawing(&mut stack, tid, id, set);
        let ann = only_annotation(&stack, &key);
        assert_eq!(ann.z_index, 3);
        assert_eq!(serde_json::to_value(&ann).unwrap()["z_index"], 3);
        let label = wire_patch(serde_json::json!({"label": {"set": "kept"}}));
        patch_drawing(&mut stack, tid, id, label);
        assert_eq!(
            only_annotation(&stack, &key).z_index,
            3,
            "a patch without it keeps it"
        );
    }

    /// Another shape's anchors are refused at `/anchors`, so the model can fix the `kind`.
    #[test]
    fn set_anchors_moves_a_drawing_and_refuses_another_shapes() {
        let (mut stack, tid, key, id) = drawn(horizontal_add(PANE, 150.0));
        let to = |anchors| {
            AgentCommand::SetAnchors(SetAnchorsCmd {
                pane_id: PANE,
                id,
                anchors,
            })
        };
        let anchor = |stack: &Desks| match only_annotation(stack, &key).primitive {
            AnnotationPrimitive::Horizontal(h) => h.anchor,
            other => panic!("expected horizontal, got {other:?}"),
        };
        let a = Anchor::TimePrice {
            time: 1000.0,
            price: 10.0,
        };
        let b = Anchor::TimePrice {
            time: 2000.0,
            price: 20.0,
        };
        for (case, anchors) in [
            ("a rectangle's", AnnotationAnchors::Rectangle { a, b }),
            ("a fib's", AnnotationAnchors::FibRetracement { a, b }),
        ] {
            let rej = dispatch(&mut stack, tid, to(anchors)).expect_err(case);
            assert_eq!(rej.violations.len(), 1, "{case}: {rej:?}");
            assert_eq!(
                rej.violations[0].code,
                ViolationCode::CrossFieldInvariant,
                "{case}"
            );
            assert_eq!(rej.violations[0].pointer, "/anchors", "{case}");
            assert_eq!(
                anchor(&stack),
                Anchor::PriceOnly { price: 150.0 },
                "{case}: untouched"
            );
        }

        let horizontal = AnnotationAnchors::Horizontal {
            anchor: Anchor::PriceOnly { price: 175.0 },
        };
        dispatch(&mut stack, tid, to(horizontal)).expect("set_anchors ok");
        assert_eq!(anchor(&stack), Anchor::PriceOnly { price: 175.0 }, "moved");
        assert_eq!(
            only_annotation(&stack, &key).source.owner,
            ObjectOwner::Agent,
            "provenance kept"
        );
    }

    /// A step left by a refusal, on either seam, would be a ⌘Z that does nothing.
    #[test]
    fn a_command_the_dispatcher_refuses_says_why_and_records_nothing() {
        let ghost = ObjectId::new();
        let elsewhere = Some(DeskId::new());
        let delete = AgentCommand::DeleteObject(DeleteObjectCmd {
            pane_id: PANE,
            id: ghost,
        });
        let recorded = |stack: &Desks| {
            let drawings = &stack.active().unwrap().annotations;
            (
                drawings
                    .get(&item("equity:AAPL"))
                    .map_or(0, |set| set.state.undo_stack.len()),
                pane_undo_len(stack, PANE),
            )
        };
        for (case, desk, registry, command, kind, code, pointer, says) in [
            (
                "a desk not live",
                elsewhere,
                false,
                horizontal_add(PANE, 1.0),
                "chart.add_annotation",
                ViolationCode::UnknownDesk,
                "",
                "is not live",
            ),
            (
                "a drawing on a pane not there",
                None,
                false,
                horizontal_add(999, 1.0),
                "chart.add_annotation",
                ViolationCode::UnknownPane,
                "/pane_id",
                "pane 999",
            ),
            (
                "an indicator on a pane not there",
                None,
                true,
                add_indicator(999),
                "chart.add_indicator",
                ViolationCode::UnknownPane,
                "/pane_id",
                "pane 999",
            ),
            (
                "anchors of no drawing",
                None,
                false,
                AgentCommand::SetAnchors(SetAnchorsCmd {
                    pane_id: PANE,
                    id: ghost,
                    anchors: AnnotationAnchors::Horizontal {
                        anchor: Anchor::PriceOnly { price: 1.0 },
                    },
                }),
                "chart.set_anchors",
                ViolationCode::UnknownObject,
                "/id",
                "not a live annotation",
            ),
            (
                "an update of no drawing",
                None,
                false,
                AgentCommand::UpdateAnnotation(UpdateAnnotationCmd {
                    pane_id: PANE,
                    id: ghost,
                    patch: AgentAnnotationPatch::default(),
                }),
                "chart.update_annotation",
                ViolationCode::UnknownObject,
                "/id",
                "not a live annotation",
            ),
            (
                "a delete of nothing, no registry",
                None,
                false,
                delete.clone(),
                "chart.delete_object",
                ViolationCode::UnknownObject,
                "/id",
                "neither",
            ),
            (
                "a delete of nothing on both seams",
                None,
                true,
                delete,
                "chart.delete_object",
                ViolationCode::UnknownObject,
                "/id",
                "neither",
            ),
            (
                "an update of no indicator",
                None,
                true,
                update(ghost, 9, false, None),
                "chart.update_indicator",
                ViolationCode::UnknownObject,
                "/id",
                "not a live indicator",
            ),
            (
                "an indicator outside the catalog",
                None,
                true,
                AgentCommand::AddIndicator(taji_chart_objects::AddIndicatorCmd {
                    pane_id: PANE,
                    definition: "nope@1".to_string(),
                    params: serde_json::json!({ "period": 20 }),
                }),
                "chart.add_indicator",
                ViolationCode::UnknownIndicator,
                "/definition",
                "nope@1",
            ),
            (
                "an indicator with no registry",
                None,
                false,
                add_indicator(PANE),
                "chart.add_indicator",
                ViolationCode::UnsupportedCommand,
                "",
                "requires an IndicatorRegistry",
            ),
            (
                "a nav command, misrouted here",
                None,
                false,
                set_symbol(PANE, "equity:NVDA"),
                "chart.set_symbol",
                ViolationCode::UnsupportedCommand,
                "",
                "view-state",
            ),
        ] {
            let mut stack = stack_with_chart_pane();
            let tid = stack.active_id().unwrap();
            let at = desk.unwrap_or(tid);
            let answer = if registry {
                dispatch_with_registry(&mut stack, at, &StubRegistry, command).map(|o| o.symbol)
            } else {
                dispatch(&mut stack, at, command)
            };
            let rej = answer.expect_err(case);
            let [violation] = rej.violations.as_slice() else {
                panic!("{case}: {rej:?}");
            };
            assert_eq!(violation.code, code, "{case}: {rej:?}");
            assert_eq!(violation.pointer, pointer, "{case}: {rej:?}");
            assert!(violation.message.contains(says), "{case}: {rej:?}");
            assert_eq!(rej.command_kind.as_deref(), Some(kind), "{case}");
            assert_eq!(recorded(&stack), (0, 0), "{case}: nothing recorded");

            dispatch(&mut stack, tid, horizontal_add(PANE, 1.0)).expect("a drawing");
            dispatch_with_registry(&mut stack, tid, &StubRegistry, add_indicator(PANE))
                .expect("an indicator");
            assert_eq!(recorded(&stack), (1, 1), "{case}: what applies is recorded");
        }
    }

    // ── Dispatcher indicator arm + dual-seam delete ──────────────

    /// The test pane holding [`add_indicator`]'s binding, and its id.
    fn with_indicator() -> (Desks, DeskId, ObjectId) {
        let mut stack = stack_with_chart_pane();
        let tid = stack.active_id().unwrap();
        let id = dispatch_with_registry(&mut stack, tid, &StubRegistry, add_indicator(PANE))
            .expect("add ok")
            .object_id
            .expect("minted");
        (stack, tid, id)
    }

    #[test]
    fn an_indicator_is_added_stamped_and_updated_on_the_pane_seam_a_step_each() {
        let mut stack = stack_with_chart_pane();
        let tid = stack.active_id().unwrap();
        let turn = TurnId::new();

        let outcome = dispatch_agent_chart_command(
            &mut stack,
            tid,
            Some(turn),
            Some("claude-haiku-4-5".to_string()),
            Some(&StubRegistry),
            add_indicator(PANE),
        )
        .expect("valid add_indicator dispatches");

        assert_eq!(outcome.seam, DispatchSeam::PaneObjects);
        assert_eq!(outcome.symbol, item("equity:AAPL"));
        let id = outcome.object_id.expect("add_indicator mints an id");
        let desk = stack.active().unwrap();
        let pane = desk
            .layout
            .as_grid()
            .expect("test fixture stays Grid")
            .chart_pane(PANE)
            .expect("pane");
        let engine = pane.engine_ref();
        let obj = engine
            .chart_objects()
            .objects
            .get(&id)
            .expect("binding present");
        assert_eq!(obj.source().owner, ObjectOwner::Agent);
        assert_eq!(obj.source().turn_id, Some(turn));
        assert_eq!(
            obj.source().model.as_deref(),
            Some("claude-haiku-4-5"),
            "desk model stamped at dispatch"
        );
        drop(engine);
        assert_eq!(pane_undo_len(&stack, PANE), 1, "the add is one step");

        let outcome =
            dispatch_with_registry(&mut stack, tid, &StubRegistry, update(id, 50, false, None))
                .expect("update ok");
        assert_eq!(outcome.seam, DispatchSeam::PaneObjects);
        assert_eq!(outcome.object_id, None, "mutations mint nothing");

        let desk = stack.active().unwrap();
        let pane = desk
            .layout
            .as_grid()
            .expect("test fixture stays Grid")
            .chart_pane(PANE)
            .expect("pane");
        let engine = pane.engine_ref();
        let obj = engine.chart_objects().objects.get(&id).expect("live");
        let binding = obj
            .as_any()
            .downcast_ref::<StubBinding>()
            .expect("stub binding");
        assert_eq!(binding.params, serde_json::json!({ "period": 50 }));
        drop(engine);
        assert_eq!(pane_undo_len(&stack, PANE), 2, "add + update both recorded");
    }

    fn update(id: ObjectId, period: u32, preview: bool, was: Option<u32>) -> AgentCommand {
        AgentCommand::UpdateIndicator(taji_chart_objects::UpdateIndicatorCmd {
            pane_id: PANE,
            id,
            params: serde_json::json!({ "period": period }),
            preview,
            was: was.map(|period| serde_json::json!({ "period": period })),
            expect: None,
            client: None,
        })
    }

    /// The binding's params on the test pane.
    fn period_of(stack: &Desks, id: ObjectId) -> serde_json::Value {
        let pane = stack
            .active()
            .unwrap()
            .layout
            .as_grid()
            .unwrap()
            .chart_pane(PANE)
            .unwrap();
        let engine = pane.engine_ref();
        let obj = engine.chart_objects().objects.get(&id).expect("live");
        obj.as_any()
            .downcast_ref::<StubBinding>()
            .expect("stub binding")
            .params["period"]
            .clone()
    }

    fn undo_pane(stack: &Desks, redo: bool) {
        let pane = stack
            .active()
            .unwrap()
            .layout
            .as_grid()
            .unwrap()
            .chart_pane(PANE)
            .unwrap();
        if redo {
            pane.redo_chart_objects(Some(&StubRegistry))
                .expect("redo applies");
        } else {
            pane.undo_chart_objects(Some(&StubRegistry))
                .expect("undo applies");
        }
    }

    /// The settings dialog's previews apply with no undo step, Cancel (the kept
    /// params back as a preview) too; its Ok over them, though the chart already
    /// shows the draft, is one step whose undo returns to the params kept at
    /// open and whose redo to the draft.
    #[test]
    fn previews_and_cancel_record_nothing_and_ok_is_one_step_back_to_was() {
        let (mut stack, tid, id) = with_indicator();
        let seq = |stack: &Desks| {
            stack
                .active()
                .unwrap()
                .layout
                .as_grid()
                .unwrap()
                .chart_pane(PANE)
                .unwrap()
                .chart_objects_undo_peek()
        };
        let before = seq(&stack);
        window_with_registry(&mut stack, tid, update(id, 50, true, None)).expect("preview ok");
        window_with_registry(&mut stack, tid, update(id, 20, true, None)).expect("cancel ok");
        assert_eq!(
            period_of(&stack, id),
            20,
            "Cancel puts the kept params back"
        );
        assert_eq!(pane_undo_len(&stack, PANE), 1, "Cancel records nothing");
        assert_eq!(seq(&stack), before, "the same top step, nothing to redo");

        for period in [5, 50] {
            window_with_registry(&mut stack, tid, update(id, period, true, None))
                .expect("preview ok");
            assert_eq!(period_of(&stack, id), period, "a preview applies");
        }
        assert_eq!(
            pane_undo_len(&stack, PANE),
            1,
            "the add alone: previews record nothing"
        );

        window_with_registry(&mut stack, tid, update(id, 50, false, Some(20))).expect("ok ok");
        assert_eq!(pane_undo_len(&stack, PANE), 2, "Ok is one step");
        assert_eq!(period_of(&stack, id), 50);
        undo_pane(&stack, false);
        assert_eq!(
            period_of(&stack, id),
            20,
            "undo returns to was, not the last preview"
        );
        undo_pane(&stack, true);
        assert_eq!(period_of(&stack, id), 50, "redo returns to the draft");
        undo_pane(&stack, false);
        undo_pane(&stack, false);
        assert!(
            !stack
                .active()
                .unwrap()
                .layout
                .as_grid()
                .unwrap()
                .chart_pane(PANE)
                .unwrap()
                .engine_ref()
                .chart_objects()
                .objects
                .contains_key(&id),
            "the next undo is the add's"
        );
    }

    fn expecting(
        id: ObjectId,
        period: u32,
        preview: bool,
        was: Option<i64>,
        expect: u32,
    ) -> AgentCommand {
        AgentCommand::UpdateIndicator(taji_chart_objects::UpdateIndicatorCmd {
            pane_id: PANE,
            id,
            params: serde_json::json!({ "period": period }),
            preview,
            was: was.map(|period| serde_json::json!({ "period": period })),
            expect: Some(serde_json::json!({ "period": expect })),
            client: None,
        })
    }

    /// The window's preview, Cancel and Ok carry the params it believes the
    /// binding holds: another client's edit since refuses each `changed`, as a
    /// `was` the registry would refuse refuses Ok. Nothing is applied or
    /// recorded, so that edit stands and keeps its step.
    #[test]
    fn a_dialog_edit_refused_leaves_the_params_and_the_stack_alone() {
        for (case, overtaken, to, preview, was, code, held, steps) in [
            (
                "a preview after the agent's edit",
                true,
                20,
                true,
                None,
                ViolationCode::Changed,
                30,
                2,
            ),
            (
                "an Ok after the agent's edit",
                true,
                20,
                false,
                Some(20),
                ViolationCode::Changed,
                30,
                2,
            ),
            (
                "an Ok whose was is invalid",
                false,
                50,
                false,
                Some(-1),
                ViolationCode::InvalidParams,
                50,
                1,
            ),
        ] {
            let (mut stack, tid, id) = with_indicator();
            if overtaken {
                window_with_registry(&mut stack, tid, expecting(id, 50, true, None, 20))
                    .expect("the shown params match");
                dispatch_with_registry(&mut stack, tid, &StubRegistry, update(id, 30, false, None))
                    .expect("agent ok");
            } else {
                window_with_registry(&mut stack, tid, update(id, 50, true, None))
                    .expect("preview ok");
            }
            assert_eq!(pane_undo_len(&stack, PANE), steps, "{case}: before it");
            let rej = window_with_registry(&mut stack, tid, expecting(id, to, preview, was, 50))
                .expect_err(case);
            assert_eq!(rej.violations[0].code, code, "{case}: {rej:?}");
            assert_eq!(period_of(&stack, id), held, "{case}: nothing applied");
            assert_eq!(
                pane_undo_len(&stack, PANE),
                steps,
                "{case}: nothing recorded"
            );
        }

        let (mut stack, tid, _) = with_indicator();
        let rej = window_with_registry(&mut stack, tid, update(ObjectId::new(), 50, true, None))
            .expect_err("unknown id refused");
        assert_eq!(rej.violations[0].code, ViolationCode::UnknownObject);
        assert_eq!(pane_undo_len(&stack, PANE), 1, "an unknown id's preview");
    }

    /// `expect` compares as params: `20.0` is the held `20`.
    #[test]
    fn expect_compares_numbers_by_value() {
        let mut stack = stack_with_chart_pane();
        let tid = stack.active_id().unwrap();
        let id = dispatch_with_registry(&mut stack, tid, &StubRegistry, add_indicator(PANE))
            .expect("add ok")
            .object_id
            .expect("minted");
        let mut cmd = expecting(id, 50, true, None, 20);
        if let AgentCommand::UpdateIndicator(update) = &mut cmd {
            update.expect = Some(serde_json::json!({ "period": 20.0 }));
        }
        window_with_registry(&mut stack, tid, cmd).expect("20.0 is 20");
        assert_eq!(period_of(&stack, id), 50);
    }

    /// `preview`, `was`, `expect` and `client` are the window's settings
    /// dialog's: an agent's turn setting any is refused at each, nothing
    /// applied or recorded, so an agent edit always leaves an undo step.
    #[test]
    fn an_agents_turn_cannot_use_the_windows_fields() {
        let mut stack = stack_with_chart_pane();
        let tid = stack.active_id().unwrap();
        let id = dispatch_with_registry(&mut stack, tid, &StubRegistry, add_indicator(PANE))
            .expect("add ok")
            .object_id
            .expect("minted");
        let mut all = expecting(id, 50, true, Some(20), 20);
        if let AgentCommand::UpdateIndicator(cmd) = &mut all {
            cmd.client = Some("c1".to_string());
        }
        let window = |set: &str| {
            let AgentCommand::UpdateIndicator(mut cmd) = update(id, 50, false, None) else {
                unreachable!()
            };
            match set {
                "preview" => cmd.preview = true,
                "was" => cmd.was = Some(serde_json::json!({ "period": 20 })),
                "expect" => cmd.expect = Some(serde_json::json!({ "period": 20 })),
                _ => cmd.client = Some("c1".to_string()),
            }
            AgentCommand::UpdateIndicator(cmd)
        };
        let cases = ["preview", "was", "expect", "client"]
            .map(|word| (window(word), vec![word]))
            .into_iter()
            .chain([(all, vec!["preview", "was", "expect", "client"])]);
        for (cmd, words) in cases {
            let rej = dispatch_with_registry(&mut stack, tid, &StubRegistry, cmd)
                .expect_err("the window's field from an agent's turn");
            let got: Vec<_> = rej
                .violations
                .iter()
                .map(|v| (v.code, v.pointer.as_str()))
                .collect();
            let pointers: Vec<_> = words.iter().map(|word| format!("/{word}")).collect();
            let want: Vec<_> = pointers
                .iter()
                .map(|p| (ViolationCode::AdditionalProperty, p.as_str()))
                .collect();
            assert_eq!(got, want, "{rej:?}");
            assert_eq!(period_of(&stack, id), 20, "nothing applied");
            assert_eq!(pane_undo_len(&stack, PANE), 1, "nothing recorded");
        }
    }

    /// An indicator's id leaves the pane seam by either command, an undo step kept.
    #[test]
    fn remove_indicator_and_delete_object_both_clear_the_binding_and_record() {
        for (case, by_delete) in [("remove_indicator", false), ("delete_object", true)] {
            let (mut stack, tid, id) = with_indicator();
            let command = if by_delete {
                AgentCommand::DeleteObject(DeleteObjectCmd { pane_id: PANE, id })
            } else {
                AgentCommand::RemoveIndicator(taji_chart_objects::RemoveIndicatorCmd {
                    pane_id: PANE,
                    id,
                })
            };
            let outcome =
                dispatch_with_registry(&mut stack, tid, &StubRegistry, command).expect(case);
            assert_eq!(outcome.seam, DispatchSeam::PaneObjects, "{case}");

            let desk = stack.active().unwrap();
            let pane = desk
                .layout
                .as_grid()
                .expect("test fixture stays Grid")
                .chart_pane(PANE)
                .expect("pane");
            assert!(
                !pane.engine_ref().chart_objects().objects.contains_key(&id),
                "{case}: binding removed"
            );
            assert_eq!(
                pane_undo_len(&stack, PANE),
                2,
                "{case}: the add and its removal both recorded"
            );
        }
    }

    // ── Indicator projections ───────────────────────────────────────

    // ── Nav (view-state) planning ─────────────────────────────────

    fn set_symbol(pane_id: u32, symbol: &str) -> AgentCommand {
        AgentCommand::SetSymbol(taji_chart_objects::SetSymbolCmd {
            pane_id,
            symbol: symbol.to_string(),
        })
    }

    fn set_timeframe(pane_id: u32, timeframe: taji_types::Timeframe) -> AgentCommand {
        AgentCommand::SetTimeframe(taji_chart_objects::SetTimeframeCmd { pane_id, timeframe })
    }

    fn set_visible_range(pane_id: u32, start_utc: i64, end_utc: i64) -> AgentCommand {
        AgentCommand::SetVisibleRange(taji_chart_objects::SetVisibleRangeCmd {
            pane_id,
            from: start_utc,
            to: end_utc,
            pan: false,
        })
    }

    /// Mark the fixture pane revealed (`Ready`) — `set_visible_range`'s
    /// plan-time gate requires an authoritative pane.
    fn mark_pane_ready(stack: &Desks, pane_id: u32) {
        stack
            .active()
            .unwrap()
            .layout
            .as_grid()
            .expect("test fixture stays Grid")
            .chart_pane(pane_id)
            .expect("fixture pane")
            .set_bootstrap_state(PaneBootstrapState::Ready);
    }

    /// From AAPL at 5m: the item in its canonical spelling, a pane already there an idempotent no-op.
    #[test]
    fn a_switch_plans_what_it_names_keeps_the_rest_and_says_when_already_bound() {
        let stack = stack_with_chart_pane();
        let tid = stack.active_id().unwrap();
        for (case, command, symbol, timeframe, already_bound) in [
            (
                "another symbol",
                set_symbol(PANE, "equity:nvda"),
                "equity:NVDA",
                Timeframe::FiveMinute,
                false,
            ),
            (
                "its own symbol, in any case",
                set_symbol(PANE, "equity:aapl"),
                "equity:AAPL",
                Timeframe::FiveMinute,
                true,
            ),
            (
                "an index in a feed's spelling",
                set_symbol(PANE, "index:$spx.x"),
                "index:$SPX",
                Timeframe::FiveMinute,
                false,
            ),
            (
                "another interval",
                set_timeframe(PANE, Timeframe::Daily),
                "equity:AAPL",
                Timeframe::Daily,
                false,
            ),
            (
                "its own interval",
                set_timeframe(PANE, Timeframe::FiveMinute),
                "equity:AAPL",
                Timeframe::FiveMinute,
                true,
            ),
        ] {
            let plan = plan_agent_nav(&stack, tid, &command)
                .expect("nav classified")
                .expect("valid plan");
            assert_eq!(
                plan,
                NavPlan::Switch {
                    pane_id: PANE,
                    symbol: crate::it(symbol),
                    timeframe,
                    already_bound,
                    peers: vec![],
                },
                "{case}"
            );
        }
        for command in [horizontal_add(PANE, 1.0), add_indicator(PANE)] {
            assert!(
                plan_agent_nav(&stack, tid, &command).is_none(),
                "no nav: {command:?}"
            );
        }
    }

    /// The fixture desk plus chart panes bound to `bindings`, in mint order.
    fn stack_with_peers(bindings: &[(&str, Timeframe)]) -> (Desks, Vec<u32>) {
        let mut stack = stack_with_chart_pane(); // AAPL · 5m
        let mut ids = Vec::new();
        for &(symbol, tf) in bindings {
            let id = stack.mint_pane_id();
            stack
                .active_mut()
                .unwrap()
                .layout
                .as_grid_mut()
                .expect("test fixture stays Grid")
                .insert_pane_with(id, |id| {
                    Box::new(taji_chart::ChartPane::new(
                        id,
                        taji_chart::ChartEngine::new(800.0, 600.0),
                        taji_chart::ChartBinding::new(crate::it(symbol), tf),
                    ))
                });
            ids.push(id);
        }
        (stack, ids)
    }

    fn peers_of(plan: NavPlan) -> Vec<PaneSwitch> {
        match plan {
            NavPlan::Switch { peers, .. } => peers,
            other => panic!("expected a Switch, got {other:?}"),
        }
    }

    /// A synced switch moves its half of each peer, a linked one both halves of its group; a peer
    /// already there, or frozen on a window, stays.
    #[test]
    fn a_switch_moves_the_peers_its_desks_sync_or_link_names() {
        let desk = |bindings: &[(&str, Timeframe)], arrange: &dyn Fn(&mut Desk, &[u32])| {
            let (mut stack, ids) = stack_with_peers(bindings);
            arrange(stack.active_mut().unwrap(), &ids);
            (stack, ids)
        };
        for (case, (stack, ids), command, want) in [
            (
                "symbol synced, the second already on it in any case",
                desk(
                    &[
                        ("equity:MSFT", Timeframe::Daily),
                        ("equity:nvda", Timeframe::FiveMinute),
                    ],
                    &|desk, _| desk.sync.symbol = true,
                ),
                set_symbol(PANE, "equity:NVDA"),
                vec![(0, "equity:NVDA", Timeframe::Daily)],
            ),
            (
                "interval synced, the second already on it",
                desk(
                    &[
                        ("equity:MSFT", Timeframe::FiveMinute),
                        ("equity:NVDA", Timeframe::Daily),
                    ],
                    &|desk, _| desk.sync.interval = true,
                ),
                set_timeframe(PANE, Timeframe::Daily),
                vec![(0, "equity:MSFT", Timeframe::Daily)],
            ),
            (
                "sync off, the first in its link group",
                desk(
                    &[
                        ("equity:MSFT", Timeframe::Daily),
                        ("equity:NVDA", Timeframe::Daily),
                    ],
                    &|desk, ids| {
                        for (id, link) in [
                            (PANE, Link::Leaf),
                            (ids[0], Link::Leaf),
                            (ids[1], Link::Heart),
                        ] {
                            desk.pane_views.entry(id).or_default().link = Some(link);
                        }
                    },
                ),
                set_symbol(PANE, "equity:TSLA"),
                vec![(0, "equity:TSLA", Timeframe::FiveMinute)],
            ),
            (
                "symbol synced, the first frozen",
                desk(
                    &[
                        ("equity:MSFT", Timeframe::Daily),
                        ("equity:NVDA", Timeframe::Daily),
                    ],
                    &|desk, ids| {
                        desk.sync.symbol = true;
                        desk.layout
                            .as_grid_mut()
                            .expect("test fixture stays Grid")
                            .chart_pane_mut(ids[0])
                            .expect("the peer")
                            .set_binding(taji_chart::ChartBinding {
                                window: Some(taji_types::HistoricalWindow::new(100, 200)),
                                ..taji_chart::ChartBinding::new(
                                    crate::it("equity:MSFT"),
                                    Timeframe::Daily,
                                )
                            });
                    },
                ),
                set_symbol(PANE, "equity:TSLA"),
                vec![(1, "equity:TSLA", Timeframe::Daily)],
            ),
            (
                "sync off, a symbol",
                desk(&[("equity:MSFT", Timeframe::Daily)], &|_, _| {}),
                set_symbol(PANE, "equity:NVDA"),
                vec![],
            ),
            (
                "sync off, an interval",
                desk(&[("equity:MSFT", Timeframe::Daily)], &|_, _| {}),
                set_timeframe(PANE, Timeframe::OneHour),
                vec![],
            ),
        ] {
            let tid = stack.active_id().unwrap();
            let plan = plan_agent_nav(&stack, tid, &command)
                .expect("nav classified")
                .expect("valid plan");
            let want: Vec<PaneSwitch> = want
                .into_iter()
                .map(
                    |(peer, symbol, timeframe): (usize, &str, Timeframe)| PaneSwitch {
                        pane_id: ids[peer],
                        symbol: crate::it(symbol),
                        timeframe,
                    },
                )
                .collect();
            assert_eq!(peers_of(plan), want, "{case}");
        }
    }

    #[test]
    fn a_nav_plan_refuses_an_unknown_desk_or_pane_and_a_range_on_a_pane_not_revealed() {
        let stack = stack_with_chart_pane();
        let tid = stack.active_id().unwrap();
        for (case, desk, command, code, pointer) in [
            (
                "an unknown desk",
                DeskId::new(),
                set_symbol(PANE, "equity:NVDA"),
                ViolationCode::UnknownDesk,
                "",
            ),
            (
                "an unknown pane",
                tid,
                set_symbol(999, "equity:NVDA"),
                ViolationCode::UnknownPane,
                "/pane_id",
            ),
            (
                "a range before the reveal",
                tid,
                set_visible_range(PANE, 100, 200),
                ViolationCode::PaneNotReady,
                "/pane_id",
            ),
        ] {
            let rej = plan_agent_nav(&stack, desk, &command)
                .expect("nav classified")
                .expect_err(case);
            assert_eq!(rej.violations[0].code, code, "{case}: {rej:?}");
            assert_eq!(rej.violations[0].pointer, pointer, "{case}: {rej:?}");
        }

        mark_pane_ready(&stack, PANE);
        let plan = plan_agent_nav(&stack, tid, &set_visible_range(PANE, 100, 200))
            .expect("nav classified")
            .expect("ready pane plans");
        assert_eq!(
            plan,
            NavPlan::VisibleRange {
                pane_id: PANE,
                start_utc: 100,
                end_utc: 200,
                symbol: item("equity:AAPL"),
            }
        );
    }

    /// A switch (`apply_switch`) and a structural verb are active-desk scoped
    /// (v1): routed to a background thread each rejects honestly, while
    /// `set_visible_range` (pane-engine only) and a focus (desk-local view
    /// state) still plan for it.
    #[test]
    fn a_background_desk_refuses_a_switch_and_a_layout_and_plans_a_visible_range_and_a_focus() {
        let mut stack = stack_with_chart_pane();
        let original = stack.active_id().unwrap();
        mark_pane_ready(&stack, PANE);
        // Adding a desk auto-switches to it — `original` is now background.
        stack
            .add_below_active(PaneLayout::create())
            .expect("second desk");
        assert_ne!(stack.active_id().unwrap(), original);

        for cmd in [
            set_symbol(PANE, "equity:NVDA"),
            set_timeframe(PANE, taji_types::Timeframe::Daily),
        ] {
            let rej = plan_agent_nav(&stack, original, &cmd)
                .expect("nav classified")
                .expect_err("background-desk switch rejected");
            assert_eq!(rej.violations[0].code, ViolationCode::UnsupportedCommand);
            assert!(
                rej.violations[0].message.contains("visible desk"),
                "{rej:?}"
            );
        }
        let rej = plan_agent_pane(
            &stack,
            original,
            &set_layout_cmd(taji_chart_objects::AgentLayoutPreset::QuadGrid),
            &|_| false,
        )
        .expect("classified")
        .expect_err("background structural rejected");
        match rej {
            PaneRejection::Schema(r) => {
                assert_eq!(r.violations[0].code, ViolationCode::UnsupportedCommand);
                assert!(r.violations[0].message.contains("visible desk"));
            }
            other => panic!("expected schema rejection, got {other:?}"),
        }

        // The fixture pane belongs to `original` — Ready was set above while
        // it was active; a viewport navigation needs no active coupling.
        let plan = plan_agent_nav(&stack, original, &set_visible_range(PANE, 100, 200))
            .expect("nav classified")
            .expect("background-desk viewport nav plans");
        assert!(matches!(plan, NavPlan::VisibleRange { .. }));
        let plan = plan_agent_pane(
            &stack,
            original,
            &AgentCommand::FocusPane(taji_chart_objects::agent_command::FocusPaneCmd {
                pane_id: PANE,
            }),
            &|_| false,
        )
        .expect("classified")
        .expect("background focus plans");
        assert_eq!(plan, PanePlan::FocusPane { pane_id: PANE });
    }

    // ── Visible-range rejection mapping + activity labels ─────────

    /// Out of extent is refused at each offending bound with what is loaded, never clamped.
    #[test]
    fn visible_range_rejection_names_the_bound_and_the_reason() {
        let extent = || VisibleRangeError::OutOfExtent {
            data_start_utc: 100,
            data_end_utc: 200,
        };
        for (case, from, to, err, want) in [
            (
                "both bounds out",
                50,
                5_000,
                extent(),
                vec![
                    (ViolationCode::OutOfRange, "/from", "[100, 200]"),
                    (ViolationCode::OutOfRange, "/to", "[100, 200]"),
                ],
            ),
            (
                "the end alone out",
                150,
                5_000,
                extent(),
                vec![(ViolationCode::OutOfRange, "/to", "[100, 200]")],
            ),
            (
                "no data",
                0,
                1,
                VisibleRangeError::NoData,
                vec![(ViolationCode::PaneNotReady, "", "no loaded bars")],
            ),
            (
                "no bars in the window",
                0,
                1,
                VisibleRangeError::NoBarsInWindow,
                vec![(ViolationCode::OutOfRange, "", "desk gap")],
            ),
            (
                "too many bars",
                0,
                1,
                VisibleRangeError::TooManyBars {
                    bars: 5000,
                    max: 2000,
                },
                vec![(ViolationCode::OutOfRange, "", "5000")],
            ),
        ] {
            let rej = visible_range_rejection("chart.set_visible_range", from, to, err);
            assert_eq!(rej.violations.len(), want.len(), "{case}: {rej:?}");
            for (violation, (code, pointer, says)) in rej.violations.iter().zip(want) {
                assert_eq!(violation.code, code, "{case}: {violation:?}");
                assert_eq!(violation.pointer, pointer, "{case}: {violation:?}");
                assert!(violation.message.contains(says), "{case}: {violation:?}");
            }
        }
    }

    // ── plan_agent_pane + tier-as-data ──────────────────

    fn pane_stack_two_panes() -> (Desks, u32) {
        let mut stack = stack_with_chart_pane();
        let second = stack.mint_pane_id();
        let split = stack.mint_pane_id();
        stack
            .active_mut()
            .unwrap()
            .layout
            .as_grid_mut()
            .expect("test fixture constructs Grid")
            .insert_pane_with(second, |id| {
                Box::new(taji_chart::ChartPane::new(
                    id,
                    taji_chart::ChartEngine::new(800.0, 600.0),
                    taji_chart::ChartBinding::new(crate::it("equity:NVDA"), Timeframe::Daily),
                ))
            });
        stack
            .active_mut()
            .unwrap()
            .layout
            .as_grid_mut()
            .expect("test fixture stays Grid")
            .set_workspace_layout(taji_pane_layout::tree::preset(
                taji_pane_layout::Preset::TwoCol,
                &[PANE, second],
                || split,
            ))
            .expect("layout references only live panes");
        (stack, second)
    }

    fn set_layout_cmd(preset: taji_chart_objects::AgentLayoutPreset) -> AgentCommand {
        AgentCommand::SetLayout(taji_chart_objects::agent_command::SetLayoutCmd {
            preset,
            panes: vec![],
            active_slot: None,
        })
    }

    #[test]
    fn plan_set_layout_resolves_a_grows_slots_and_refuses_a_shrink() {
        let (stack, _) = pane_stack_two_panes();
        let tid = stack.active_id().unwrap();
        let rej = plan_agent_pane(
            &stack,
            tid,
            &set_layout_cmd(taji_chart_objects::AgentLayoutPreset::Single),
            &|_| false,
        )
        .expect("classified as pane")
        .expect_err("shrink rejected");
        match rej {
            PaneRejection::Runtime { code, message } => {
                assert_eq!(
                    code,
                    taji_chart_objects::RuntimeRejectionCode::WouldCloseUserPanes
                );
                assert!(message.contains("grow-or-rebind"), "{message}");
                assert!(!message.contains("  "), "{message}");
            }
            other => panic!("expected the pinned runtime code, got {other:?}"),
        }

        let cmd = AgentCommand::SetLayout(taji_chart_objects::agent_command::SetLayoutCmd {
            preset: taji_chart_objects::AgentLayoutPreset::QuadGrid,
            panes: vec![taji_chart_objects::agent_command::SetLayoutSlot {
                slot: 2,
                symbol: Some("equity:spy".into()),
                timeframe: Some(taji_types::Timeframe::FiveMinute),
                window: Some(taji_chart_objects::AgentWindow {
                    start_utc: 1_700_000_000,
                    end_utc: 1_700_500_000,
                    label: Some("+1.3% in 80 bars".into()),
                }),
                kind: None,
            }],
            active_slot: Some(0),
        });
        let plan = plan_agent_pane(&stack, tid, &cmd, &|_| false)
            .expect("classified")
            .expect("grow plan ok");
        match plan {
            PanePlan::SetLayout {
                preset,
                slots,
                active_slot,
            } => {
                assert_eq!(preset, taji_chart_objects::AgentLayoutPreset::QuadGrid);
                assert_eq!(active_slot, Some(0));
                assert_eq!(slots.len(), 1);
                assert_eq!(
                    slots[0].symbol.as_ref().map(ToString::to_string).as_deref(),
                    Some("equity:SPY"),
                    "uppercased"
                );
                assert_eq!(slots[0].timeframe, Some(Timeframe::FiveMinute));
                assert_eq!(
                    slots[0].window,
                    Some(taji_types::HistoricalWindow::new(
                        1_700_000_000,
                        1_700_500_000
                    ))
                );
                // The badge caption decodes alongside the window.
                assert_eq!(slots[0].window_label.as_deref(), Some("+1.3% in 80 bars"));
            }
            other => panic!("expected SetLayout plan, got {other:?}"),
        }
    }

    #[test]
    fn a_change_leaving_the_layout_no_chart_pane_is_allowed() {
        let (mut stack, second) = pane_stack_two_panes();
        let tid = stack.active_id().unwrap();
        let set_kind = |pane_id| {
            AgentCommand::SetKind(taji_chart_objects::agent_command::SetKindCmd {
                pane_id,
                kind: taji_chart_objects::AgentPaneKind::Book,
                symbol: None,
                timeframe: None,
            })
        };
        let book = |slot| taji_chart_objects::agent_command::SetLayoutSlot {
            slot,
            symbol: None,
            timeframe: None,
            window: None,
            kind: Some(taji_chart_objects::AgentPaneKind::Book),
        };
        let all_books = AgentCommand::SetLayout(taji_chart_objects::agent_command::SetLayoutCmd {
            preset: taji_chart_objects::AgentLayoutPreset::TwoCol,
            panes: vec![book(0), book(1)],
            active_slot: None,
        });
        let unknown = AgentCommand::SetKind(taji_chart_objects::agent_command::SetKindCmd {
            pane_id: 999,
            kind: taji_chart_objects::AgentPaneKind::Chart,
            symbol: None,
            timeframe: None,
        });
        stack
            .active_mut()
            .unwrap()
            .layout
            .as_grid_mut()
            .unwrap()
            .replace_pane(
                second,
                Box::new(taji_pane_layout::KindPane {
                    id: second,
                    kind: PaneKindRecord::Book,
                    props: serde_json::Value::Null,
                    unread: None,
                }),
            );
        stack
            .active_mut()
            .unwrap()
            .layout
            .as_grid_mut()
            .unwrap()
            .set_active_pane(second)
            .unwrap();
        stack
            .active_mut()
            .unwrap()
            .agent_pane_provenance
            .insert(PANE, TurnId::new());
        let remove = AgentCommand::RemovePane(taji_chart_objects::agent_command::RemovePaneCmd {
            pane_id: PANE,
        });
        assert!(matches!(
            plan_agent_pane(&stack, tid, &set_kind(PANE), &|_| false),
            Some(Ok(PanePlan::SetKind {
                pane_id: PANE,
                kind: PaneKindRecord::Book,
                ..
            }))
        ));
        assert!(matches!(
            plan_agent_pane(&stack, tid, &all_books, &|_| false),
            Some(Ok(PanePlan::SetLayout { .. }))
        ));
        assert!(matches!(
            plan_agent_pane(&stack, tid, &remove, &|_| false),
            Some(Ok(PanePlan::RemovePane { pane_id: PANE }))
        ));
        match plan_agent_pane(&stack, tid, &unknown, &|_| false).expect("classified") {
            Err(PaneRejection::Schema(r)) => {
                assert_eq!(r.violations[0].code, ViolationCode::UnknownPane);
            }
            other => panic!("expected unknown_pane, got {other:?}"),
        }
    }

    /// A plugin's pane word plans where `kinds` declares it and is declined
    /// where it does not, on `add_pane`, `set_kind` and a `set_layout` slot.
    #[test]
    fn a_plugins_pane_word_plans_only_where_an_enabled_plugin_declares_it() {
        use taji_chart_objects::agent_command::{
            AddPaneCmd, SetKindCmd, SetLayoutCmd, SetLayoutSlot,
        };
        let (stack, second) = pane_stack_two_panes();
        let tid = stack.active_id().unwrap();
        let word = || taji_chart_objects::AgentPaneKind::Plugin("outsider.levels".into());
        let declared = |kind: &str| kind == "outsider.levels";
        let add = AgentCommand::AddPane(AddPaneCmd {
            anchor_pane_id: Some(PANE),
            position: Some(taji_chart_objects::AgentPanePosition::Right),
            kind: Some(word()),
            symbol: None,
            timeframe: None,
            window: None,
            props: serde_json::Value::Null,
            provisional: false,
            lease: None,
        });
        let set_kind = AgentCommand::SetKind(SetKindCmd {
            pane_id: second,
            kind: word(),
            symbol: None,
            timeframe: None,
        });
        let set_layout = AgentCommand::SetLayout(SetLayoutCmd {
            preset: taji_chart_objects::AgentLayoutPreset::ThreeCol,
            panes: vec![SetLayoutSlot {
                slot: 2,
                symbol: None,
                timeframe: None,
                window: None,
                kind: Some(word()),
            }],
            active_slot: None,
        });
        let plugin = PaneKindRecord::Plugin("outsider.levels".into());
        match plan_agent_pane(&stack, tid, &add, &declared).expect("classified") {
            Ok(PanePlan::AddPane {
                kind,
                symbol,
                timeframe,
                ..
            }) => {
                assert_eq!((kind, symbol, timeframe), (plugin.clone(), None, None));
            }
            other => panic!("expected an add_pane plan, got {other:?}"),
        }
        match plan_agent_pane(&stack, tid, &set_kind, &declared).expect("classified") {
            Ok(PanePlan::SetKind { kind, .. }) => assert_eq!(kind, plugin),
            other => panic!("expected a set_kind plan, got {other:?}"),
        }
        assert!(matches!(
            plan_agent_pane(&stack, tid, &set_layout, &declared).expect("classified"),
            Ok(PanePlan::SetLayout { .. })
        ));
        for cmd in [add, set_kind, set_layout] {
            match plan_agent_pane(&stack, tid, &cmd, &|_| false).expect("classified") {
                Err(PaneRejection::Schema(r)) => {
                    let v = &r.violations[0];
                    assert_eq!(
                        v.message,
                        "outsider.levels is not a pane kind of an enabled plugin"
                    );
                    let hint = v.suggestion.as_deref().expect("names the built-in kinds");
                    assert!(
                        hint.contains("chart, ladder") && hint.contains("<plugin>.<word>"),
                        "{hint}"
                    );
                }
                other => panic!("expected the undeclared word declined, got {other:?}"),
            }
        }
    }

    /// `add_pane`, `move_pane` and `resize` refuse a pane, anchor or split the
    /// layout does not hold, before anything applies; a held one plans.
    #[test]
    fn plan_add_move_and_resize_resolve_their_layout_references() {
        use taji_chart_objects::agent_command::{AddPaneCmd, MovePaneCmd, ResizeCmd};
        let (stack, second) = pane_stack_two_panes();
        let tid = stack.active_id().unwrap();
        let split = stack
            .active()
            .unwrap()
            .layout
            .as_grid()
            .unwrap()
            .tree()
            .unwrap()
            .splits()[0];
        let plan =
            |cmd: AgentCommand| plan_agent_pane(&stack, tid, &cmd, &|_| false).expect("classified");
        let code = |planned: Result<PanePlan, PaneRejection>| match planned {
            Err(PaneRejection::Schema(r)) => {
                (r.violations[0].code, r.violations[0].pointer.clone())
            }
            other => panic!("expected a schema rejection, got {other:?}"),
        };
        let add = AgentCommand::AddPane(AddPaneCmd {
            anchor_pane_id: Some(999),
            position: Some(taji_chart_objects::AgentPanePosition::Right),
            kind: None,
            symbol: Some("SPY".into()),
            timeframe: Some(taji_types::Timeframe::Daily),
            window: None,
            props: serde_json::Value::Null,
            provisional: false,
            lease: None,
        });
        assert_eq!(
            code(plan(add)),
            (ViolationCode::UnknownPane, "/anchor_pane_id".to_string()),
            "add_pane beside a pane not there"
        );
        let moved = |pane_id, anchor_pane_id| {
            AgentCommand::MovePane(MovePaneCmd {
                pane_id,
                anchor_pane_id,
                position: taji_chart_objects::AgentPanePosition::Below,
                layout: None,
            })
        };
        assert_eq!(
            code(plan(moved(999, None))),
            (ViolationCode::UnknownPane, "/pane_id".to_string())
        );
        assert_eq!(
            code(plan(moved(second, Some(999)))),
            (ViolationCode::UnknownPane, "/anchor_pane_id".to_string())
        );
        assert!(matches!(
            plan(moved(second, Some(PANE))),
            Ok(PanePlan::MovePane { pane_id, anchor_pane_id: Some(PANE), layout: None, .. }) if pane_id == second
        ));
        let to = |layout| {
            AgentCommand::MovePane(MovePaneCmd {
                pane_id: second,
                anchor_pane_id: None,
                position: taji_chart_objects::AgentPanePosition::Right,
                layout: Some(layout),
            })
        };
        assert!(
            matches!(plan(to(1)), Ok(PanePlan::MovePane { layout: None, .. })),
            "the active layout's own is a move within it"
        );
        assert_eq!(
            code(plan(to(9))),
            (ViolationCode::UnknownLayout, "/layout".to_string())
        );
        let resize = |split| AgentCommand::Resize(ResizeCmd { split, at: 2 });
        assert_eq!(
            code(plan(resize(999))),
            (ViolationCode::UnknownSplit, "/split".to_string())
        );
        assert_eq!(plan(resize(split)), Ok(PanePlan::Resize { split, at: 2 }));
    }

    /// No room and a popup of another kind are the live state's refusals,
    /// by their own codes; an unknown pane or split stays the reference's.
    #[test]
    fn layout_refusals_keep_their_own_codes() {
        use taji_pane_layout::{PaneLayoutError as E, TreeError as T};
        let runtime = |err: E| match pane_layout_rejection("chart.add_pane", &err) {
            PaneRejection::Runtime { code, .. } => code,
            other => panic!("expected a runtime code, got {other:?}"),
        };
        assert_eq!(
            runtime(E::Tree(T::NoRoom)),
            taji_chart_objects::RuntimeRejectionCode::NoRoom
        );
        assert_eq!(
            runtime(E::PopupOpen),
            taji_chart_objects::RuntimeRejectionCode::PopupOpen
        );
        let schema = |err: E| match pane_layout_rejection("chart.resize", &err) {
            PaneRejection::Schema(r) => r.violations[0].code,
            other => panic!("expected a schema rejection, got {other:?}"),
        };
        assert_eq!(
            schema(E::Tree(T::UnknownPane(4))),
            ViolationCode::UnknownPane
        );
        assert_eq!(
            schema(E::Tree(T::UnknownSplit(4))),
            ViolationCode::UnknownSplit
        );
    }

    #[test]
    fn plan_remove_pane_provenance_and_active_gates() {
        let (mut stack, second) = pane_stack_two_panes();
        let tid = stack.active_id().unwrap();

        // User-created pane (no provenance) → rejected: a user pane is
        // never closed by agent machinery.
        let rej = plan_agent_pane(
            &stack,
            tid,
            &AgentCommand::RemovePane(taji_chart_objects::agent_command::RemovePaneCmd {
                pane_id: second,
            }),
            &|_| false,
        )
        .expect("classified")
        .expect_err("user pane protected");
        match &rej {
            PaneRejection::Schema(r) => {
                assert!(r.violations[0].message.contains("created by the user"));
            }
            other => panic!("expected schema rejection, got {other:?}"),
        }

        // Stamp agent provenance → removable iff not active.
        stack
            .active_mut()
            .unwrap()
            .agent_pane_provenance
            .insert(second, TurnId::new());
        stack
            .active_mut()
            .unwrap()
            .layout
            .as_grid_mut()
            .expect("test fixture stays Grid")
            .set_active_pane(PANE)
            .expect("focus pane 1");
        let plan = plan_agent_pane(
            &stack,
            tid,
            &AgentCommand::RemovePane(taji_chart_objects::agent_command::RemovePaneCmd {
                pane_id: second,
            }),
            &|_| false,
        )
        .expect("classified")
        .expect("agent pane removable");
        assert_eq!(plan, PanePlan::RemovePane { pane_id: second });

        // The currently-active pane is rejected even with provenance.
        stack
            .active_mut()
            .unwrap()
            .agent_pane_provenance
            .insert(PANE, TurnId::new());
        let rej = plan_agent_pane(
            &stack,
            tid,
            &AgentCommand::RemovePane(taji_chart_objects::agent_command::RemovePaneCmd {
                pane_id: PANE,
            }),
            &|_| false,
        )
        .expect("classified")
        .expect_err("active pane protected");
        match rej {
            PaneRejection::Schema(r) => {
                assert!(r.violations[0].message.contains("currently-active"));
            }
            other => panic!("expected schema rejection, got {other:?}"),
        }
    }

    /// The wire preset's pane_count MUST mirror the layout engine's — the
    /// gate's slot-bounds Layer B uses the wire side; the App applies the
    /// engine side. Drift would admit out-of-grid slots.
    #[test]
    fn agent_preset_pane_count_mirrors_layout_preset() {
        use taji_chart_objects::AgentLayoutPreset as A;
        for preset in [
            A::Single,
            A::TwoCol,
            A::TwoRow,
            A::ThreeCol,
            A::LeftMajorRightStacked,
            A::QuadGrid,
        ] {
            assert_eq!(
                preset.pane_count(),
                taji_pane_layout::Preset::from(preset).slots(),
                "{preset:?}"
            );
        }
    }
}
