//! Agent chart-command end-to-end integration test.
//!
//! Drives a raw agent `tool_use` payload (a `serde_json::Value`, exactly what
//! arrives off the SSE seam) through the FULL offline chokepoint — **no live
//! agent**:
//!
//! ```text
//! raw JSON ──ingest_chart_command (gate)──▶ AgentCommand
//!          ──dispatch_agent_chart_command──▶ apply on annotation set
//!          ──▶ Ok(Subject)  (the item the App's re-encode sweep targets)
//! ```
//!
//! The two unit suites already cover each layer in isolation (the gate's
//! validation matrix in `taji_chart_objects::agent_ingest`; the dispatcher's
//! routing / provenance / peek-before-apply in `taji::agent_dispatch`). This
//! test's value is the **composition**: it proves the gate's output type wires
//! field-for-field into the dispatcher's input (`pane_id` and all), that a
//! happy command mutates real `Desk` state with engine-stamped `Agent`
//! provenance, and that the two distinct rejection surfaces compose —
//! structural/value rejection at the gate vs routing/resolution rejection at
//! the dispatcher.
//!
//! Offline by construction (no network, no `live`
//! feature) so it runs on the default `cargo test`. The re-encode step
//! itself (marking same-symbol panes dirty + `request_redraw`) lives on the
//! `App` and needs a window, so it is represented here by asserting the
//! resolved item the dispatcher hands back — that item IS the re-encode
//! sweep's input. The on-screen render of an agent-drawn annotation is the
//! live e2e's, not this offline gate's.

use serde_json::{Value, json};
use taji::agent_dispatch::{DispatchSeam, dispatch_agent_chart_command};
use taji_brokerage::Subject;
use taji_chart::{ChartBinding, ChartEngine, ChartPane};
use taji_chart_objects::{
    AgentCommand, Annotation, ChartAabb, ChartObject, ChartObjectSnapshot,
    ChartObjectSnapshotPayload, ChartObjectSource, IndicatorBindingSnapshot, IndicatorRegistry,
    ObjectId, ObjectOwner, RegistryError, TOOL_ADD_ANNOTATION, TOOL_ADD_INDICATOR,
    TOOL_DELETE_OBJECT, ViolationCode, ingest_chart_command,
};
use taji_pane_layout::{Desk, Desks, PaneLayout};
use taji_types::{Timeframe, TurnId};

/// A `Desks` whose sole desk has one `AAPL` chart pane, plus the
/// globally-unique pane id minted for it (the routing key the agent commands
/// target). The id is minted via `mint_pane_id` then inserted — exactly how
/// production installs a pane — so the `next_pane_id` counter stays consistent
/// with the live pane. Pre-seeding `insert_pane_with(1, …)` while
/// the counter still points at 1 (its initial value) would be a latent
/// collision trap for any later test that mints.
fn stack_with_aapl_pane() -> (Desks, u32) {
    let mut stack = Desks::empty();
    stack.add(Desk::new(PaneLayout::create()));
    let pane = stack.mint_pane_id();
    stack
        .active_mut()
        .unwrap()
        .layout
        .as_grid_mut()
        .expect("test fixture constructs Grid")
        .insert_pane_with(pane, |id| {
            Box::new(ChartPane::new(
                id,
                ChartEngine::new(800.0, 600.0),
                ChartBinding::new("equity:AAPL".parse().unwrap(), Timeframe::FiveMinute),
            ))
        });
    (stack, pane)
}

/// The raw `chart.add_annotation` tool input the agent emits — a horizontal
/// line at `price`, scoped to the Desk, with a caption. Mirrors the agent
/// JSON shape verified in the gate's own unit fixtures.
fn add_annotation_json(pane_id: u32, price: f64, label: &str) -> Value {
    json!({
        "pane_id": pane_id,
        "primitive": { "kind": "horizontal",
            "payload": { "anchor": { "kind": "price_only", "price": price } } },
        "style": { "color": "#3b82f6", "opacity": 0.8, "width": "medium", "line_style": "solid" },
        "scope": { "kind": "desk" },
        "label": label,
    })
}

/// The single annotation in `key`'s set (panics if the set is missing or holds
/// a count other than one). Downcasts the stored `dyn ChartObject` so the test
/// can read the typed provenance + label fields.
fn single_annotation(stack: &Desks, key: &Subject) -> Annotation {
    let set = stack
        .active()
        .unwrap()
        .annotations
        .get(key)
        .expect("an annotation set exists for the resolved symbol");
    assert_eq!(set.state.objects.len(), 1, "exactly one annotation");
    set.state
        .objects
        .values()
        .next()
        .unwrap()
        .as_any()
        .downcast_ref::<Annotation>()
        .expect("the stored object is an Annotation")
        .clone()
}

// ---- Stub indicator registry (no WASM; `snapshot`/`display_label`
// for the dispatcher's pane-objects peek + the recording seam) --------------

#[derive(Debug)]
struct StubBinding {
    id: ObjectId,
    source: ChartObjectSource,
    definition: String,
    params: serde_json::Value,
}

impl ChartObject for StubBinding {
    fn id(&self) -> ObjectId {
        self.id
    }
    fn source(&self) -> &ChartObjectSource {
        &self.source
    }
    fn aabb(&self) -> ChartAabb {
        ChartAabb {
            time_min: 0.0,
            time_max: 0.0,
            price_min: 0.0,
            price_max: 0.0,
        }
    }
    fn snapshot(&self) -> ChartObjectSnapshot {
        ChartObjectSnapshot {
            id: self.id,
            source: self.source.clone(),
            z_index: 0,
            visible: true,
            locked: false,
            aabb: self.aabb(),
            kind_payload: ChartObjectSnapshotPayload::Indicator(IndicatorBindingSnapshot {
                definition: self.definition.clone(),
                params: self.params.clone(),
            }),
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

struct StubRegistry;

const KNOWN: &str = "macd@1";

impl IndicatorRegistry for StubRegistry {
    fn get_or_build(
        &self,
        definition: &str,
        params: serde_json::Value,
        id: ObjectId,
        source: ChartObjectSource,
    ) -> Result<Box<dyn ChartObject>, RegistryError> {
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
        obj: &mut dyn ChartObject,
        new_params: serde_json::Value,
    ) -> Result<(), RegistryError> {
        let binding = obj
            .as_any_mut()
            .downcast_mut::<StubBinding>()
            .ok_or(RegistryError::TypeMismatch)?;
        binding.params = new_params;
        Ok(())
    }
}

#[test]
fn add_annotation_raw_json_flows_through_gate_dispatch_and_applies() {
    let (mut stack, pane) = stack_with_aapl_pane();
    let tid = stack.active_id().unwrap();

    // Gate: raw JSON → typed AgentCommand (validate-before-deserialize).
    let command = ingest_chart_command(
        TOOL_ADD_ANNOTATION,
        &add_annotation_json(pane, 150.0, "resistance"),
    )
    .expect("a well-formed add_annotation passes the gate");
    assert!(
        matches!(command, AgentCommand::AddAnnotation(_)),
        "gate decodes the add tool to the add variant"
    );

    // Dispatch: route (desk from channel, pane from pane_id) → engine-stamp
    // provenance (incl. the turn tag + desk model) → record undo →
    // apply. Returns the re-encode key.
    let turn = TurnId::new();
    let outcome = dispatch_agent_chart_command(
        &mut stack,
        tid,
        Some(turn),
        Some("claude-haiku-4-5".to_string()),
        None,
        command,
    )
    .expect("the routed command applies");
    let key = outcome.symbol.clone();
    assert_eq!(
        key,
        "equity:AAPL".parse::<Subject>().unwrap(),
        "the dispatcher resolves pane_id → its symbol → the re-encode key"
    );

    // Apply landed on real Desk state with engine-stamped Agent provenance.
    let ann = single_annotation(&stack, &key);
    // The minted id surfaces on the outcome; the wire's answer
    // carries it back so create-then-refine works in ONE turn.
    assert_eq!(
        outcome.object_id,
        Some(ann.id),
        "the outcome carries the minted id"
    );
    assert_eq!(ann.label.as_deref(), Some("resistance"));
    assert_eq!(
        ann.source.owner,
        ObjectOwner::Agent,
        "engine-stamped Agent (§2.3)"
    );
    assert_eq!(ann.source.desk_id, tid, "the authenticated desk (N12)");
    assert_eq!(ann.source.desk_id, tid, "stamped with the routed desk");
    assert_eq!(
        ann.source.turn_id,
        Some(turn),
        "the live channel's turn tag"
    );
    assert_eq!(
        ann.source.model.as_deref(),
        Some("claude-haiku-4-5"),
        "the desk's cached model"
    );
}

#[test]
fn delete_annotation_raw_json_round_trips_and_clears_the_set() {
    let (mut stack, pane) = stack_with_aapl_pane();
    let tid = stack.active_id().unwrap();

    // Add via the full path, then read the engine-minted id back out.
    let add = ingest_chart_command(TOOL_ADD_ANNOTATION, &add_annotation_json(pane, 150.0, "x"))
        .expect("add ingests");
    let key = dispatch_agent_chart_command(&mut stack, tid, Some(TurnId::new()), None, None, add)
        .expect("add applies")
        .symbol;
    let id = single_annotation(&stack, &key).id;

    // Delete references that id (a routing reference, not minted by the agent),
    // through the same gate + dispatcher.
    let del = ingest_chart_command(
        TOOL_DELETE_OBJECT,
        &json!({ "pane_id": pane, "id": id.0.to_string() }),
    )
    .expect("a well-formed delete passes the gate");
    let del_outcome =
        dispatch_agent_chart_command(&mut stack, tid, Some(TurnId::new()), None, None, del)
            .expect("delete applies");
    assert_eq!(
        del_outcome.symbol, key,
        "delete resolves to the same symbol"
    );
    assert_eq!(del_outcome.object_id, None, "deletes mint nothing");

    assert!(
        stack
            .active()
            .unwrap()
            .annotations
            .get(&key)
            .is_some_and(|set| set.state.objects.is_empty()),
        "the round-tripped delete removed the annotation"
    );
}

#[test]
fn bad_color_is_rejected_at_the_ingest_gate_before_dispatch() {
    // A structurally valid add whose only flaw is an unparseable color string.
    // The gate validates color (Layer B) — so it is rejected in the SAME turn
    // as geometry, and a malformed command never reaches the dispatcher. The
    // pane id is arbitrary here: the gate validates structure/values, not pane
    // existence, and this never dispatches (no stack is even constructed).
    let mut raw = add_annotation_json(1, 150.0, "x");
    raw["style"]["color"] = json!("definitely-not-a-color");

    let rejection = ingest_chart_command(TOOL_ADD_ANNOTATION, &raw)
        .expect_err("a bad color is rejected at the gate");
    let violation = rejection
        .violations
        .iter()
        .find(|v| v.pointer == "/style/color")
        .expect("the rejection points at the color field");
    assert_eq!(
        violation.code,
        ViolationCode::TypeMismatch,
        "an unparseable color is a TypeMismatch at /style/color"
    );
    // The command never formed, so the dispatcher (and chart state) are never
    // touched — the gate is the single chokepoint.
}

#[test]
fn valid_json_with_unknown_pane_is_rejected_at_dispatch_not_the_gate() {
    let (mut stack, _pane) = stack_with_aapl_pane();
    let tid = stack.active_id().unwrap();

    // pane_id 999 is structurally valid (a plain u32 in range) so the gate
    // accepts it — pane existence is a routing fact only the engine holds. No
    // pane with this id exists (only the single minted pane does).
    let command = ingest_chart_command(TOOL_ADD_ANNOTATION, &add_annotation_json(999, 150.0, "x"))
        .expect("a structurally valid command passes the gate regardless of pane existence");

    // The dispatcher rejects it at routing time with a structured unknown_pane.
    let rejection =
        dispatch_agent_chart_command(&mut stack, tid, Some(TurnId::new()), None, None, command)
            .expect_err("an unresolvable pane_id is rejected at dispatch");
    assert_eq!(rejection.violations[0].code, ViolationCode::UnknownPane);
    assert_eq!(rejection.violations[0].pointer, "/pane_id");

    // No phantom set was created for the unresolved pane's (absent) symbol.
    assert!(
        stack.active().unwrap().annotations.is_empty(),
        "a rejected routing never mutates chart state"
    );
}

/// The indicator track's gate→dispatch composition: a raw
/// `chart.add_indicator` tool input (definition + params JSON) flows through
/// the SAME chokepoint and lands an Agent-stamped binding on the PANE's
/// chart-objects seam, then a raw `chart.delete_object` referencing that
/// indicator id routes through the dual-seam peek to `RemoveIndicator`.
#[test]
fn add_indicator_raw_json_flows_through_gate_dispatch_and_dual_seam_delete() {
    let (mut stack, pane) = stack_with_aapl_pane();
    let tid = stack.active_id().unwrap();

    // Gate: raw JSON → typed AgentCommand.
    let command = ingest_chart_command(
        TOOL_ADD_INDICATOR,
        &json!({ "pane_id": pane, "definition": KNOWN, "params": { "period": 20 } }),
    )
    .expect("a well-formed add_indicator passes the gate");
    assert!(matches!(command, AgentCommand::AddIndicator(_)));

    // Dispatch onto the pane-objects seam (registry attached).
    let turn = TurnId::new();
    let outcome = dispatch_agent_chart_command(
        &mut stack,
        tid,
        Some(turn),
        Some("claude-haiku-4-5".to_string()),
        Some(&StubRegistry),
        command,
    )
    .expect("the routed indicator command applies");
    assert_eq!(outcome.seam, DispatchSeam::PaneObjects);
    assert_eq!(outcome.symbol.to_string(), "equity:AAPL");
    let id = outcome.object_id.expect("add_indicator mints an id");

    // The binding landed on the PANE seam with engine-stamped provenance.
    {
        let desk = stack.active().unwrap();
        let cp = desk
            .layout
            .as_grid()
            .expect("test fixture stays Grid")
            .chart_pane(pane)
            .expect("pane");
        let engine = cp.engine_ref();
        let obj = engine.chart_objects().objects.get(&id).expect("binding");
        assert_eq!(obj.source().owner, ObjectOwner::Agent);
        assert_eq!(obj.source().desk_id, tid);
        assert_eq!(obj.source().turn_id, Some(turn));
        assert_eq!(engine.chart_objects().undo_stack.len(), 1, "record-on-Ok");
    }

    // Dual-seam delete: the generic delete verb resolves the
    // indicator id on the pane seam and removes it, recording undo.
    let del = ingest_chart_command(
        TOOL_DELETE_OBJECT,
        &json!({ "pane_id": pane, "id": id.0.to_string() }),
    )
    .expect("delete ingests");
    let del_outcome = dispatch_agent_chart_command(
        &mut stack,
        tid,
        Some(TurnId::new()),
        None,
        Some(&StubRegistry),
        del,
    )
    .expect("delete of an indicator id applies");
    assert_eq!(del_outcome.seam, DispatchSeam::PaneObjects);

    let desk = stack.active().unwrap();
    let cp = desk
        .layout
        .as_grid()
        .expect("test fixture stays Grid")
        .chart_pane(pane)
        .expect("pane");
    let engine = cp.engine_ref();
    assert!(
        !engine.chart_objects().objects.contains_key(&id),
        "binding cleared"
    );
    assert_eq!(
        engine.chart_objects().undo_stack.len(),
        2,
        "the delete recorded an undoable RemoveIndicator entry"
    );
}
