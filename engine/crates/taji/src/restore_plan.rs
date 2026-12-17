//! The boot-time restore plan + its pure decision functions.
//!
//! This module is the *pure, testable* half of restore-on-boot. It reads the
//! two kept globals out of the settings ([`RestorePlan::from_settings`]) into
//! typed UI state, and picks the pre-load subscription from the desks
//! [`desks_dir`](crate::desks_dir) loaded. The impure half (pane reconstruction,
//! `from_records` stack swap, UI-global application) lives in `kernel.rs`'s
//! `App::start` — this module never touches the kernel loop or the pipeline,
//! so every decision it makes is unit-testable.

use std::collections::HashMap;

use taji_types::{DeskId, Timeframe};

use crate::desks_dir::LoadedDesk;
use crate::wire::settings::Settings;

// ─── kept keys ───────────────────────────────────────────────────────────────

/// Settings key: the active desk's id (`DeskId` as a UUID string).
pub const KV_ACTIVE_DESK: &str = "desks.active";
/// Settings key: the desks' order, ids comma-joined.
pub const KV_DESK_ORDER: &str = "desks.order";
/// Settings key: the app-level display timezone (an IANA name).
pub const KV_DISPLAY_TZ: &str = "ui.display_tz";

// ─── RestorePlan ─────────────────────────────────────────────────────────────

/// The kept globals read at boot, parsed lazily via the accessors so a
/// malformed value degrades to its default without failing the rest.
#[derive(Debug, Default)]
pub struct RestorePlan {
    /// Each kept key's value, as the settings hold it.
    pub kv: HashMap<String, String>,
}

impl RestorePlan {
    /// The kept keys `settings` holds as strings.
    #[must_use]
    pub fn from_settings(settings: &Settings) -> Self {
        let kv = [KV_ACTIVE_DESK, KV_DESK_ORDER, KV_DISPLAY_TZ]
            .into_iter()
            .filter_map(|key| Some((key.to_string(), settings.string(key)?)))
            .collect();
        Self { kv }
    }

    /// The restored active desk id, if the `kv` carries a parseable one.
    /// `None` (absent / malformed) lets
    /// [`Desks::from_records`](taji_pane_layout::Desks::from_records) fall back
    /// to the first desk (it already guards a stale id).
    #[must_use]
    pub fn active_id(&self) -> Option<DeskId> {
        parse_active_desk(self.kv.get(KV_ACTIVE_DESK).map(String::as_str))
    }

    /// `desks` in the order the last launch kept; a desk it does not name
    /// (made after the last pass) follows, in the order it came.
    pub fn order(&self, desks: &mut [LoadedDesk]) {
        let kept: Vec<DeskId> = self
            .kv
            .get(KV_DESK_ORDER)
            .map(|ids| ids.split(',').filter_map(|id| id.parse().ok()).collect())
            .unwrap_or_default();
        desks.sort_by_key(|(_, meta, _, _)| {
            kept.iter()
                .position(|id| *id == meta.id)
                .unwrap_or(kept.len())
        });
    }

    /// The restored display timezone, if `kv` carries a valid IANA name.
    /// `None` (absent / unknown name) → the caller keeps the default
    /// (`America/New_York`) + warns.
    #[must_use]
    pub fn display_tz(&self) -> Option<jiff::tz::TimeZone> {
        parse_display_tz(self.kv.get(KV_DISPLAY_TZ).map(String::as_str))
    }

    /// Derive the pipeline's initial `(symbol, timeframe)` from the restored
    /// ACTIVE desk's chart-pane binding, so the pre-loop primary
    /// pre-load (`main()`'s blocking first-`DataMessage` loop) matches the
    /// restored active pane and its parked bars land on the right pane.
    ///
    /// Resolution: pick the active desk (by `active_id`, else the first of
    /// `desks`), then within it the pane named by `chart_pane_id` — else the
    /// first pane that carries a binding. Only a pane with `symbol.is_some()`
    /// can seed the pre-load. `None` when there are no desks / no chart pane
    /// — the caller keeps the env/default `(TAJI_SYMBOL, TAJI_TIMEFRAME)`.
    #[must_use]
    pub fn initial_subscription(
        &self,
        desks: &[LoadedDesk],
    ) -> Option<(taji_brokerage::Subject, Timeframe)> {
        let active_id = self.active_id();
        let (_, _, record, _) = desks
            .iter()
            .find(|(_, meta, _, _)| Some(meta.id) == active_id)
            .or_else(|| desks.first())?;
        let pane = record
            .panes
            .iter()
            .find(|p| Some(p.pane_id) == record.chart_pane_id && p.symbol.is_some())
            .or_else(|| record.panes.iter().find(|p| p.symbol.is_some()))?;
        Some((pane.symbol.clone()?, pane.timeframe?))
    }
}

// ─── kv value parsers (pure; malformed → None, caller keeps default) ──────────

/// Parse the active-desk kv value. `None` for absent or malformed —
/// `Desks::from_records` then falls back to the first desk.
pub fn parse_active_desk(value: Option<&str>) -> Option<DeskId> {
    value?.parse().ok()
}

/// Parse an IANA name (e.g. `"America/New_York"`). `None` for absent
/// or unknown name (caller keeps the default + warns).
pub fn parse_display_tz(value: Option<&str>) -> Option<jiff::tz::TimeZone> {
    jiff::tz::TimeZone::get(value?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use taji_pane_layout::Tree;
    use taji_pane_layout::persist::{
        DeskLayoutRecord, DeskMeta, LayoutRecord, PaneKindRecord, PaneRecord,
    };

    /// A minimal one-pane chart `LayoutRecord` bound to `(symbol, tf)`.
    fn one_pane_record(pane_id: u32, symbol: &str, tf: Timeframe) -> LayoutRecord {
        LayoutRecord {
            layout: DeskLayoutRecord::Tree(Tree::single(pane_id)),
            popup: None,
            panes: vec![PaneRecord {
                pane_id,
                kind: PaneKindRecord::Chart,
                props: serde_json::Value::Null,
                symbol: Some(crate::it(symbol)),
                timeframe: Some(tf),
                window: None,
                window_label: None,
                visible_range: None,
                indicators: vec![],
            }],
            annotations: BTreeMap::new(),
            agent_pane_provenance: BTreeMap::new(),
            chart_pane_id: Some(pane_id),
            sync: taji_pane_layout::Sync::default(),
            pane_views: std::collections::BTreeMap::new(),
            popup_rect: None,
            layouts: taji_pane_layout::LayoutSlot::first(),
            answers: Vec::new(),
        }
    }

    fn desk(id: &str, record: LayoutRecord) -> LoadedDesk {
        let meta = DeskMeta {
            id: id.parse().expect("uuid"),
            name: None,
            created_at: 0,
            last_active: chrono::DateTime::from_timestamp(0, 0).expect("epoch"),
            capital_allocation: 0.0,
            series: Vec::new(),
            watches: Vec::new(),
            watchlist: Vec::new(),
            watchlists: taji_pane_layout::Watchlists::default(),
            symbol_notes: Vec::new(),
        };
        (PathBuf::new(), meta, record, Vec::new())
    }

    const GOOD_ID: &str = "01890a5d-ac96-774b-bcce-b302099a8057";

    // ── initial-subscription derivation ──────────────────────────────────

    #[test]
    fn initial_subscription_uses_active_desk_chart_pane() {
        let active = "01890a5d-ac96-774b-bcce-b302099a80bb";
        let desks = vec![
            desk(GOOD_ID, one_pane_record(1, "equity:RKLB", Timeframe::Daily)),
            desk(
                active,
                one_pane_record(2, "equity:NVDA", Timeframe::OneHour),
            ),
        ];
        let mut kv = HashMap::new();
        kv.insert(KV_ACTIVE_DESK.to_string(), active.to_string());
        assert_eq!(
            RestorePlan { kv }.initial_subscription(&desks),
            Some((crate::it("equity:NVDA"), Timeframe::OneHour)),
            "derives from the active desk's chart pane, not the first desk"
        );
    }

    #[test]
    fn initial_subscription_falls_back_to_first_desk_when_no_active_kv() {
        let desks = vec![desk(
            GOOD_ID,
            one_pane_record(1, "equity:RKLB", Timeframe::Daily),
        )];
        assert_eq!(
            RestorePlan::default().initial_subscription(&desks),
            Some((crate::it("equity:RKLB"), Timeframe::Daily))
        );
    }

    #[test]
    fn initial_subscription_none_without_desks() {
        assert_eq!(RestorePlan::default().initial_subscription(&[]), None);
    }

    #[test]
    fn the_kept_order_sorts_the_loaded_desks_and_a_desk_it_lacks_follows() {
        let (a, b, c) = (
            GOOD_ID,
            "01890a5d-ac96-774b-bcce-b302099a80bb",
            "01890a5d-ac96-774b-bcce-b302099a80cc",
        );
        let mut desks: Vec<_> = [a, b, c]
            .map(|id| desk(id, one_pane_record(1, "equity:RKLB", Timeframe::Daily)))
            .into();
        let kv = HashMap::from([(KV_DESK_ORDER.to_string(), format!("{c},{a}"))]);
        RestorePlan { kv }.order(&mut desks);
        let ids: Vec<String> = desks
            .iter()
            .map(|(_, meta, _, _)| meta.id.to_string())
            .collect();
        assert_eq!(ids, [c, a, b]);
    }

    // ── kv parsers ───────────────────────────────────────────────────────

    #[test]
    fn parse_display_tz_good_and_bad() {
        assert_eq!(
            parse_display_tz(Some("America/New_York")),
            Some(jiff::tz::TimeZone::get("America/New_York").unwrap())
        );
        assert_eq!(parse_display_tz(Some("Not/AZone")), None);
        assert_eq!(parse_display_tz(None), None);
    }
}
