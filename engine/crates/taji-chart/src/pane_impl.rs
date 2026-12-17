//! `ChartPane` — `Pane` trait impl that wraps `ChartEngine`.
//!
//! Separation of concerns: `ChartEngine` holds bars, viewport math and
//! indicators; `ChartPane` is the Pane-trait wrapper that owns the version counter
//! and (symbol, timeframe) observation filter used by routing.
//!
//! This module is main-thread-only. The trait is
//! `Pane: Send` (not `Sync`); interior mutability uses `Cell` + `RefCell`,
//! which is fine under the main-thread contract.

use std::any::Any;
use std::cell::{Cell, Ref, RefCell};
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU64, Ordering};

use taji_types::BarSnapshot;

use crate::engine::ChartEngine;
use crate::pane::{ChartBinding, DirtyReasons, Pane, PaneBootstrapState, PaneEvent, PaneId};

/// View wrapper around `ChartEngine` that implements `Pane`.
///
/// # Fields
///
/// - `engine` — `RefCell` because the `&self` setters mutate it.
///   `handle_event(&mut self)` uses `self.engine.get_mut()` to avoid the
///   RefCell borrow machinery on the fast path.
/// - `version` — starts at 1. Bumped via
///   `fetch_add(Ordering::Release)` AFTER state writes (the
///   version-ordering contract).
/// - `binding` — intent: the `(symbol, timeframe)` this
///   pane CURRENTLY POINTS AT. Always `Some` after construction (the type
///   itself is non-`Option`); mutated via [`Self::set_binding`]. Read by
///   the wire's chart node and telemetry.
/// - `observed` — the binding last given to [`Self::set_binding`], `None`
///   before the first: a change of its key is what regresses bootstrap.
pub struct ChartPane {
    id: PaneId,
    engine: RefCell<ChartEngine>,
    version: AtomicU64,
    binding: ChartBinding,
    observed: Option<ChartBinding>,
    /// Bootstrap lifecycle. Transitions are
    /// driven by `App::apply_switch` (and the App-init path) calling
    /// [`ChartPane::set_bootstrap_state`] directly. `set_binding` ALSO writes
    /// this field — but only via the bootstrap regression rule (`Ready →
    /// AwaitingFirstAtomicLoad` on observed-key change). Initialization
    /// transitions (Empty → Awaiting → Ready) are owned by App's cold-load
    /// path.
    ///
    /// Transition diagram:
    /// - Construction → `Empty` (default; pane has no data yet).
    /// - App-init w/ pre-loaded parquet → `Ready` (set immediately at
    ///   construction by main.rs since startup pre-loads bars synchronously).
    /// - User Cmd+T cold-load → `AwaitingFirstAtomicLoad` (skeleton emits).
    /// - First `AtomicLoad` → `Ready` (full content).
    /// - User Cmd+T to a different key while `Ready` → regress to
    ///   `AwaitingFirstAtomicLoad` (bootstrap regression rule — re-show skeleton).
    ///
    /// `Cell` because [`Self::set_bootstrap_state`] is `&self` (avoids
    /// requiring `chart_pane_mut` at every write site in main.rs). Read via
    /// [`<Self as Pane>::bootstrap_state`].
    bootstrap_state: Cell<PaneBootstrapState>,
    /// Per-pane "first AtomicLoad received" gate for the
    /// current subscription, read at the guard sites — AtomicLoad skip,
    /// BarUpdate buffer-vs-append, deep-history prefetch trigger.
    ///
    /// Lifecycle: `false` on subscribe (cold-load reset), `true` after
    /// `AtomicLoad` replaces engine
    /// data for this pane's current `request_id`. Mirrors atomically with
    /// `bootstrap_state` transitions on the cache-hit path (both go true
    /// in the same `apply_switch` block); on cold-load `bootstrap_state`
    /// flips Ready slightly later via `reveal_chart` once the session +
    /// freshness classifier authorizes the reveal, so the two states
    /// diverge for a brief window between AtomicLoad receipt and reveal.
    /// That window is exactly why this field is NOT collapsed into
    /// `bootstrap_state` — see the notes above.
    ///
    /// `Cell` because the four read sites + six write sites in `main.rs`
    /// are scattered across the `apply_switch` lifecycle and the
    /// `about_to_wait` DataMessage drain; threading `&mut self` through
    /// every callsite would force the engine_mut borrow to release before
    /// each gate-flip. Same precedent as `bootstrap_state` Cell-based setters.
    atomic_load_received: Cell<bool>,
    /// Per-pane buffer for streaming `BarUpdate` snapshots that
    /// arrive BEFORE this pane's first `AtomicLoad`. Replaces
    /// `App.pending_bars` (the single-pane mirror).
    ///
    /// Multi-pane criticality: under per-pane fan-out, pane A's BarUpdate
    /// must NOT drain into pane B's engine when B's AtomicLoad lands first.
    /// App-level `Vec` had no per-pane affinity; per-pane storage here
    /// guarantees the buffered bars stay paired with the pane that
    /// received them. The drain happens inside the AtomicLoad arm via
    /// `take_pending_bars()` (mem::take swap with empty Vec) so the
    /// drained iterator doesn't hold a borrow across the engine_mut
    /// re-acquisition.
    ///
    /// Cleared on subscribe (apply_switch reset) and drained on
    /// AtomicLoad receipt. `RefCell` because the storage is `Vec<…>`
    /// (no `Copy`) but the access pattern is still `&self`-based —
    /// matches the pattern of returning a `Ref`/`RefMut` from a wrapper
    /// while keeping the setter ergonomic.
    pending_bars: RefCell<Vec<BarSnapshot>>,
    /// Type-erased RAII handle for this pane's pipeline subscription
    /// (the decommission contract).
    ///
    /// Holding it keeps the pane listening on its key's pipeline
    /// subscription; once dropped, the pipeline drops the pane's place on
    /// its next tick, and the subscription with its last listener. Two paths cause Drop:
    /// (a) `apply_switch` calls [`Self::set_pipeline_subscription`] with a
    /// new handle — the prior box drops;
    /// (b) `PaneLayout::set_preset` shrink path drops the `Box<dyn Pane>`, which
    /// drops `ChartPane`, which drops this `Option<Box<…>>`, which drops
    /// the underlying `SubscriptionHandle`.
    ///
    /// **Type-erasure rationale.** The concrete type is
    /// `taji::data::SubscriptionHandle`, defined in the binary crate
    /// (downstream of `taji-chart`). A direct field of that type would
    /// require a `taji-chart → taji::data` dep edge, inverting the graph.
    /// `Box<dyn PipelineSubscription>` preserves the Drop-on-pane-removal
    /// RAII contract without leaking the pipeline type into this crate; the
    /// pane reads only its `request_id`, which routes the pipeline's
    /// messages to it. `Send` bound mirrors `Pane: Send`.
    ///
    /// `None` only for: (i) pre-construction-to-first-set window in
    /// `App::resumed` (the initial subscription is minted before the pane
    /// exists at startup, then transferred via this setter), (ii)
    /// `Preset` extras spawned without their own subscription
    /// (single-pane routing — extras display skeleton until
    /// decommissioned), (iii) test
    /// fixtures (`StubPane` doesn't carry a subscription).
    pipeline_subscription: Option<Box<dyn PipelineSubscription>>,
}

/// A pane's pipeline subscription: alive while held, and the id its
/// messages carry.
pub trait PipelineSubscription: Send {
    fn request_id(&self) -> u64;
}

impl ChartPane {
    /// Construct a `ChartPane` wrapping `engine` and bound to `binding`.
    ///
    /// `observed` starts `None`; callers typically follow with
    /// `set_binding(binding.clone())`.
    #[must_use]
    pub fn new(id: PaneId, engine: ChartEngine, binding: ChartBinding) -> Self {
        Self {
            id,
            engine: RefCell::new(engine),
            version: AtomicU64::new(1),
            binding,
            observed: None,
            bootstrap_state: Cell::new(PaneBootstrapState::Empty),
            atomic_load_received: Cell::new(false),
            pending_bars: RefCell::new(Vec::new()),
            pipeline_subscription: None,
        }
    }

    /// Set this pane's type-erased pipeline subscription handle. Replaces
    /// (and drops) any prior handle.
    ///
    /// Concrete type at the binary crate's call site is
    /// `taji::data::SubscriptionHandle`. See [`Self::pipeline_subscription`]
    /// field doc for the decommission contract.
    pub fn set_pipeline_subscription(&mut self, sub: Box<dyn PipelineSubscription>) {
        self.pipeline_subscription = Some(sub);
    }

    /// The `request_id` of the subscription this pane holds, if any.
    #[must_use]
    pub fn pipeline_request_id(&self) -> Option<u64> {
        self.pipeline_subscription
            .as_ref()
            .map(|sub| sub.request_id())
    }

    /// Drop this pane's pipeline subscription handle, if any. A FROZEN historical-window pane holds NO subscription — its bars
    /// come from one authoritative range load, and the prior live handle's
    /// Drop ends its subscription exactly like a pane close would. The live→frozen transition calls this right after
    /// the frozen `set_binding`; the frozen→live transition re-seats a fresh
    /// handle via [`Self::set_pipeline_subscription`].
    pub fn clear_pipeline_subscription(&mut self) {
        self.pipeline_subscription = None;
    }

    /// Set the pane's binding (intent). Returns `true` iff
    /// the call was not a full-state no-op.
    ///
    /// **No-op short-circuit:** returns `false` only when BOTH `binding` and
    /// `observed` already equal `new` (full state identity). This catches
    /// the legitimate redundant write while still letting the first
    /// post-construction `set_binding(b)` populate `observed` (which starts
    /// as `None`) even when `b` equals the constructor's `binding`.
    ///
    /// **Side effects on a non-no-op:**
    /// 1. Updates `binding` to `new`.
    /// 2. Updates `observed = Some(new.clone())`.
    /// 3. Marks `DirtyReasons::DATA` and bumps `version` (Release ordering).
    /// 4. **Bootstrap regression**: if there
    ///    was a prior `observed` AND its `(symbol, timeframe, window)` `key()`
    ///    differs from the new key, regresses bootstrap to
    ///    `AwaitingFirstAtomicLoad` so the skeleton re-shows while the new
    ///    subscription's first AtomicLoad is in flight. Stale ticker data
    ///    must NOT render under the new label. The frozen historical window
    ///    is PART of the key: live→frozen on the same
    ///    `(symbol, tf)`, frozen→frozen across windows, and frozen→live all
    ///    regress — a same-pair rebind must never silently keep the old
    ///    window's bars under the new label. First-time set (prior observed
    ///    was `None`) does NOT regress — App-level cache-hit / cache-miss
    ///    decides whether to set Ready or Awaiting via `set_bootstrap_state`.
    pub fn set_binding(&mut self, new: ChartBinding) -> bool {
        if self.binding == new && self.observed.as_ref() == Some(&new) {
            return false;
        }
        // Regression check: collected into a bool BEFORE the field writes
        // so the comparison borrows against current state without cloning
        // either side. `ChartBinding::key()` returns `(&str, Timeframe)` so
        // the prior-vs-new comparison is zero-allocation; the bool then
        // outlives the move of `new` into `self.observed`.
        let regress_bootstrap = match self.observed.as_ref() {
            Some(prior) => prior.key() != new.key(),
            None => false, // first-time set: cold-load path owns Empty→Awaiting
        };
        self.binding = new.clone();
        self.observed = Some(new);
        self.version.fetch_add(1, Ordering::Release);
        if regress_bootstrap {
            // `set_bootstrap_state` is `&self` (Cell-based); the `&mut self`
            // receiver here reborrows fine. The setter no-ops on identity
            // (already AwaitingFirstAtomicLoad) and bumps version + dirty
            // on real transition — double-bump on a real key change is
            // intentional (one for binding, one for bootstrap regression;
            // both are real state writes).
            self.set_bootstrap_state(PaneBootstrapState::AwaitingFirstAtomicLoad);
        }
        true
    }

    /// Read this pane's "first AtomicLoad received" gate. See
    /// [`Self::atomic_load_received`] field doc for lifecycle + divergence
    /// from [`PaneBootstrapState`].
    #[must_use]
    pub fn atomic_load_received(&self) -> bool {
        self.atomic_load_received.get()
    }

    /// Write this pane's "first AtomicLoad received" gate.
    /// `&self` because the field is `Cell`-based; no version bump or dirty
    /// mark — the alongside `engine.set_data` calls already
    /// drive the version increment via `ChartEngineGuard::Drop`. Calling
    /// this without an accompanying engine mutation does NOT trigger a
    /// re-encode (intentional — internal data-lifecycle gate, not visible
    /// state).
    pub fn set_atomic_load_received(&self, v: bool) {
        self.atomic_load_received.set(v);
    }

    /// Append streaming bars to this pane's pre-AtomicLoad
    /// buffer. Called from the `BarUpdate` arm in `about_to_wait` when
    /// the pane has not yet received its first `AtomicLoad` (per
    /// [`Self::atomic_load_received`]).
    ///
    /// `&self` because the field is `RefCell`-wrapped. The buffer is
    /// drained by [`Self::take_pending_bars`] inside the next
    /// `AtomicLoad` arm; the explicit drain-via-take avoids holding a
    /// `RefMut` borrow across the engine_mut re-acquisition.
    pub fn extend_pending_bars(&self, bars: impl IntoIterator<Item = BarSnapshot>) {
        self.pending_bars.borrow_mut().extend(bars);
    }

    /// Drain this pane's pre-AtomicLoad buffer via `mem::take`,
    /// returning the prior contents and leaving an empty `Vec` in place.
    ///
    /// Called from the `AtomicLoad` arm to replay buffered bars into the
    /// engine. Using `mem::take` (not `RefMut::drain`) means the returned
    /// `Vec` is a fully-owned standalone value — the caller can iterate
    /// it after re-acquiring `chart_engine_mut(...)` without holding any
    /// borrow on `self.pane_layout_set`.
    #[must_use]
    pub fn take_pending_bars(&self) -> Vec<BarSnapshot> {
        std::mem::take(&mut *self.pending_bars.borrow_mut())
    }

    /// Clear this pane's pre-AtomicLoad buffer without
    /// returning the contents. Called from `apply_switch` (per-subscription
    /// reset) and the `AtomicLoad` no-engine fallback path. Equivalent to
    /// `let _ = self.take_pending_bars();` but avoids the allocation
    /// shuffle.
    pub fn clear_pending_bars(&self) {
        self.pending_bars.borrow_mut().clear();
    }

    /// The pane's current binding (intent). Always `Some` after construction;
    /// the wire's chart node and telemetry read this.
    #[must_use]
    pub fn binding(&self) -> &ChartBinding {
        &self.binding
    }

    /// Read-only access to the wrapped `ChartEngine`, without going through
    /// the Pane trait.
    ///
    /// Returns a `Ref<'_, ChartEngine>` from the interior `RefCell`; auto-
    /// derefs to `&ChartEngine` in method-call position.
    #[must_use]
    pub fn engine_ref(&self) -> Ref<'_, ChartEngine> {
        self.engine.borrow()
    }

    /// Mutable access to the wrapped `ChartEngine` via RAII `ChartEngineGuard`.
    ///
    /// **Why RAII.** `ChartEngine` has ~20 direct-mutation methods that
    /// `main.rs` calls on the data-ingestion path (`set_data`, `append_bar`,
    /// `update_bar`, `set_display_tz`,
    /// `auto_fit_price`, `zoom_to_latest_day`, etc.). Each must bump
    /// `ChartPane.version`. Requiring every callsite to remember a
    /// `mark_data_dirty()` call after mutation is fragile — forgetting one =
    /// a silently stale version.
    /// The guard structurally prevents this: version is bumped in `Drop`, so
    /// no matter how the caller exits the scope, version is consistent with
    /// the mutation.
    ///
    /// `flags` is now an explicit parameter (no hidden
    /// default). Pass `DirtyReasons::DATA` for data-ingestion mutations
    /// (`set_data`, `append_bar`, `set_display_tz`, etc.),
    /// `DirtyReasons::VIEWPORT` for viewport-only mutations, or
    /// `DirtyReasons::empty()` for read-only borrows that just need
    /// `&mut ChartEngine` access without a version bump (rare; prefer
    /// `engine_ref()` for those). Drop only bumps the version when the
    /// flag bitset is non-empty — an `engine_mut(empty())` borrow is a
    /// no-op for the cache.
    pub fn engine_mut(&mut self, flags: DirtyReasons) -> ChartEngineGuard<'_> {
        ChartEngineGuard {
            engine: self.engine.get_mut(),
            version: &self.version,
            flags,
        }
    }

    /// Set this pane's bootstrap lifecycle state.
    ///
    /// Called by App on subscription transitions: `AwaitingFirstAtomicLoad`
    /// when a subscribe starts (skeleton renders), `Ready` when the first
    /// AtomicLoad / cache hit lands. `Empty` is only used in tests and at
    /// fresh-pane construction.
    ///
    /// `&self` because the field lives in a `Cell` (no `&mut` propagation
    /// through `chart_pane_mut` required at the call site). Bumps version + marks
    /// `DirtyReasons::DATA` (data-lifecycle event, as `set_binding` does).
    ///
    /// Returns `true` iff the state changed; the no-op path avoids spurious
    /// version bumps when App has redundant transition writes.
    pub fn set_bootstrap_state(&self, state: PaneBootstrapState) -> bool {
        if self.bootstrap_state.get() != state {
            self.bootstrap_state.set(state);
            self.version.fetch_add(1, Ordering::Release);
            true
        } else {
            false
        }
    }

    /// Mark this pane's chart-objects (annotation) layer dirty.
    ///
    /// `&self` because the version lives in an `AtomicU64`. Annotations
    /// live on the desk, not the engine, so an `AnnotationSet` edit bumps no
    /// pane version on its own; this is the hook that does. Unconditionally bumps (no state-equality
    /// short-circuit) — the caller only invokes it after a real annotation
    /// mutation, so there is nothing to debounce.
    pub fn mark_annotations_dirty(&self) {
        self.version.fetch_add(1, Ordering::Release);
    }

    /// Push this pane's trading-object prices into the engine's price fit
    /// so one priced outside the visible bars still lands on screen.
    pub fn set_price_pins(&self, pins: Vec<f64>) {
        let mut engine = self.engine.borrow_mut();
        engine.set_price_pins(pins);
        self.version.fetch_add(1, Ordering::Release);
    }

    /// Apply + RECORD a ChartCommand on the engine's chart-objects state via
    /// the canonical [`record_and_apply`][taji_chart_objects::record_and_apply]
    /// entry point: snapshot-capture → apply → record
    /// only on Ok. This is the seam for USER/AGENT mutations on pane objects
    /// (legend eye/delete, indicator add, settings commit) — every success
    /// lands one undoable entry on the pane's chart-objects stack.
    ///
    /// `&self` receiver via interior mutability (legend chrome dispatches from
    /// shared-reference contexts).
    ///
    /// # Errors
    /// Propagates the apply error verbatim (nothing recorded) — callers log
    /// or surface it; the pre-L3c eprintln-swallow is gone on this path.
    pub fn record_chart_command(
        &self,
        cmd: &taji_chart_objects::ChartCommand,
        source: taji_chart_objects::ChartObjectSource,
        registry: Option<&dyn taji_chart_objects::IndicatorRegistry>,
    ) -> Result<(), taji_chart_objects::ChartCommandError> {
        let mut engine = self.engine.borrow_mut();
        taji_chart_objects::record_and_apply(engine.chart_objects_mut(), cmd, source, registry)
    }

    /// [`record_chart_command`](Self::record_chart_command) whose step returns
    /// to `was` ([`record_and_apply_from`](taji_chart_objects::record_and_apply_from)):
    /// the indicator settings' Ok over its previews, one undo step.
    ///
    /// # Errors
    /// As [`record_chart_command`](Self::record_chart_command).
    pub fn record_chart_command_from(
        &self,
        cmd: &taji_chart_objects::ChartCommand,
        source: taji_chart_objects::ChartObjectSource,
        registry: Option<&dyn taji_chart_objects::IndicatorRegistry>,
        was: serde_json::Value,
    ) -> Result<(), taji_chart_objects::ChartCommandError> {
        let mut engine = self.engine.borrow_mut();
        taji_chart_objects::record_and_apply_from(
            engine.chart_objects_mut(),
            cmd,
            source,
            registry,
            was,
        )
    }

    /// Apply a ChartCommand with no undo step
    /// ([`apply_unrecorded`](taji_chart_objects::apply_unrecorded)): the
    /// indicator settings' preview and its Cancel.
    ///
    /// # Errors
    /// Propagates the apply error verbatim.
    pub fn preview_chart_command(
        &self,
        cmd: &taji_chart_objects::ChartCommand,
        registry: Option<&dyn taji_chart_objects::IndicatorRegistry>,
    ) -> Result<(), taji_chart_objects::ChartCommandError> {
        let mut engine = self.engine.borrow_mut();
        taji_chart_objects::apply_unrecorded(engine.chart_objects_mut(), cmd, registry)
    }

    /// Peek the [`EditSeq`][taji_chart_objects::EditSeq] stamps Cmd+Z / redo
    /// would target next on this pane's chart-objects stack — the
    /// `(undo_top, redo_next)` arbitration inputs.
    #[must_use]
    pub fn chart_objects_undo_peek(
        &self,
    ) -> (
        Option<taji_chart_objects::EditSeq>,
        Option<taji_chart_objects::EditSeq>,
    ) {
        let engine = self.engine.borrow();
        let stack = &engine.chart_objects().undo_stack;
        (stack.peek_undo_seq(), stack.peek_redo_seq())
    }

    /// What undo (or, with `redo`, redo) would act on next on this pane's
    /// chart-objects stack, in words ([`UndoLogEntry::act`](taji_chart_objects::UndoLogEntry::act)).
    #[must_use]
    pub fn chart_objects_undo_act(&self, redo: bool) -> Option<taji_chart_objects::UndoAct> {
        let engine = self.engine.borrow();
        engine
            .chart_objects()
            .undo_stack
            .peek(redo)
            .map(taji_chart_objects::UndoLogEntry::act)
    }

    /// Undo the most recent op on this pane's chart-objects stack.
    /// `registry` is required for indicator inverses (`RemoveIndicator`'s
    /// inverse is `AddIndicator`).
    ///
    /// # Errors
    /// Propagates the inverse's apply error (see `UndoStack::undo`).
    pub fn undo_chart_objects(
        &self,
        registry: Option<&dyn taji_chart_objects::IndicatorRegistry>,
    ) -> Result<(), taji_chart_objects::ChartCommandError> {
        self.engine.borrow_mut().chart_objects_mut().undo(registry)
    }

    /// Redo the next op on this pane's chart-objects stack.
    ///
    /// # Errors
    /// Propagates the forward op's apply error (see `UndoStack::redo`).
    pub fn redo_chart_objects(
        &self,
        registry: Option<&dyn taji_chart_objects::IndicatorRegistry>,
    ) -> Result<(), taji_chart_objects::ChartCommandError> {
        self.engine.borrow_mut().chart_objects_mut().redo(registry)
    }
}

/// RAII guard for `&mut ChartEngine` access. On `Drop`, bumps the wrapped
/// `ChartPane.version` when `flags` is non-empty. See `ChartPane::engine_mut`.
///
/// The guard does NOT re-borrow the `RefCell` — it holds `&mut ChartEngine`
/// directly (acquired via `RefCell::get_mut` at the `engine_mut` callsite).
/// Deref/DerefMut pass through to the inner engine.
pub struct ChartEngineGuard<'a> {
    engine: &'a mut ChartEngine,
    version: &'a AtomicU64,
    flags: DirtyReasons,
}

impl<'a> Deref for ChartEngineGuard<'a> {
    type Target = ChartEngine;
    fn deref(&self) -> &ChartEngine {
        self.engine
    }
}

impl<'a> DerefMut for ChartEngineGuard<'a> {
    fn deref_mut(&mut self) -> &mut ChartEngine {
        self.engine
    }
}

impl<'a> Drop for ChartEngineGuard<'a> {
    fn drop(&mut self) {
        // empty flags signal a read-only-ish borrow that
        // should NOT bump the version (and thus not invalidate the
        // workspace `(version, bounds, content_scale)` cache). Callers
        // that touch the engine's mutable state pass a non-empty flag
        // bitset (`DATA` for ingestion, `VIEWPORT` for layout/dpr changes)
        // and Drop records the bump. The `engine_mut(empty())` form is
        // a structural escape hatch for the rare case where `&mut
        // ChartEngine` is needed without a state change.
        if self.flags.is_empty() {
            return;
        }
        self.version.fetch_add(1, Ordering::Release);
    }
}

impl Pane for ChartPane {
    fn id(&self) -> PaneId {
        self.id
    }

    fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    fn handle_event(&mut self, event: &PaneEvent) -> DirtyReasons {
        let reasons = match event {
            PaneEvent::Resize(r) => {
                self.engine.get_mut().resize(*r);
                DirtyReasons::VIEWPORT
            }
        };
        if !reasons.is_empty() {
            self.version.fetch_add(1, Ordering::Release);
        }
        reasons
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn bootstrap_state(&self) -> PaneBootstrapState {
        self.bootstrap_state.get()
    }

    /// ChartPane override: 280 × 200 px (vs trait default 240 × 180).
    ///
    /// The floor the layout's tile-size clamp holds a chart tile to.
    fn min_size(&self) -> crate::MinSize {
        crate::MinSize {
            width: crate::AxisMin::Absolute(280.0),
            height: crate::AxisMin::Absolute(200.0),
        }
    }
}
