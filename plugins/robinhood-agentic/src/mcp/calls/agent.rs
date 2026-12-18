//! The agent's own half of the endpoint: watchlists, alerts, scans and a Legend chart's settings.
//!
//! Nothing in Taji reads any of these answers, so there is no decoder here and
//! [`super::AgentCall`] comes back as raw `Value`. What this module is for is the
//! REQUEST: the schema's argument names, and the mutual-exclusion rules each
//! tool's description states.
//!
//! A scan FILTER and a scan COLUMN are open-ended provider objects — an enum
//! `filter_type` with a predicate, or a raw market-data expression — so they ride
//! as `Value`. Typing them would be inventing a shape the server publishes as free
//! JSON.

use serde_json::{Value, json};

use super::{put, put_json};

/// `get_alerts`: this account's alerts, optionally one symbol's.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Alerts {
    pub symbol: Option<String>,
    /// `equity` or `crypto`, and only alongside a symbol.
    pub asset_class: Option<String>,
    pub cursor: Option<String>,
}

impl Alerts {
    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({});
        put(&mut args, "symbol", self.symbol.as_deref());
        put(&mut args, "asset_class", self.asset_class.as_deref());
        put(&mut args, "cursor", self.cursor.as_deref());
        args
    }
}

/// `get_alert_log`: alerts that have FIRED, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AlertLog {
    pub asset_class: Option<String>,
    /// RFC3339; events at or after this instant.
    pub since: Option<String>,
    pub cursor: Option<String>,
    /// 1..=100, 20 by default.
    pub limit: Option<u32>,
}

impl AlertLog {
    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({});
        put(&mut args, "asset_class", self.asset_class.as_deref());
        put(&mut args, "since", self.since.as_deref());
        put(&mut args, "cursor", self.cursor.as_deref());
        put_json(&mut args, "limit", self.limit.map(|v| json!(v)));
        args
    }
}

/// What a watchlist change names. Exactly one kind per call — the tool's own rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchlistItems {
    Symbols(Vec<String>),
    CurrencyPairIds(Vec<String>),
    IndexIds(Vec<String>),
}

impl WatchlistItems {
    fn key(&self) -> &'static str {
        match self {
            Self::Symbols(_) => "symbols",
            Self::CurrencyPairIds(_) => "currency_pair_ids",
            Self::IndexIds(_) => "index_ids",
        }
    }

    fn values(&self) -> &[String] {
        match self {
            Self::Symbols(v) | Self::CurrencyPairIds(v) | Self::IndexIds(v) => v,
        }
    }
}

/// `add_to_watchlist` and `remove_from_watchlist`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchlistChange {
    pub list_id: String,
    items: WatchlistItems,
}

impl WatchlistChange {
    /// # Errors
    ///
    /// An empty list id or no items. The "exactly one of symbols /
    /// currency_pair_ids / index_ids" rule is [`WatchlistItems`] itself.
    pub fn new(list_id: &str, items: WatchlistItems) -> Result<Self, String> {
        let list_id = list_id.trim().to_string();
        if list_id.is_empty() {
            return Err("a watchlist change names the list".to_string());
        }
        if items.values().is_empty() {
            return Err("a watchlist change names at least one item".to_string());
        }
        Ok(Self { list_id, items })
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({"list_id": self.list_id});
        put_json(
            &mut args,
            self.items.key(),
            Some(json!(self.items.values())),
        );
        args
    }
}

/// `create_watchlist`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchlistCreate {
    pub display_name: String,
    pub icon_emoji: Option<String>,
    pub display_description: Option<String>,
}

impl WatchlistCreate {
    /// # Errors
    ///
    /// A blank name: the tool requires one.
    pub fn new(display_name: &str) -> Result<Self, String> {
        let display_name = display_name.trim().to_string();
        if display_name.is_empty() {
            return Err("create_watchlist names the new list".to_string());
        }
        Ok(Self {
            display_name,
            icon_emoji: None,
            display_description: None,
        })
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({"display_name": self.display_name});
        put(&mut args, "icon_emoji", self.icon_emoji.as_deref());
        put(
            &mut args,
            "display_description",
            self.display_description.as_deref(),
        );
        args
    }
}

/// `update_watchlist`: only the fields sent change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchlistUpdate {
    list_id: String,
    display_name: Option<String>,
    icon_emoji: Option<String>,
    display_description: Option<String>,
}

impl WatchlistUpdate {
    /// # Errors
    ///
    /// An empty list id, or no field to change — the tool requires at least one of
    /// `display_name`, `icon_emoji` or `display_description`.
    pub fn new(
        list_id: &str,
        display_name: Option<&str>,
        icon_emoji: Option<&str>,
        display_description: Option<&str>,
    ) -> Result<Self, String> {
        let list_id = list_id.trim().to_string();
        if list_id.is_empty() {
            return Err("a watchlist update names the list".to_string());
        }
        if display_name.is_none() && icon_emoji.is_none() && display_description.is_none() {
            return Err(
                "update_watchlist changes at least one of display_name, icon_emoji or \
                 display_description"
                    .to_string(),
            );
        }
        Ok(Self {
            list_id,
            display_name: display_name.map(str::to_string),
            icon_emoji: icon_emoji.map(str::to_string),
            display_description: display_description.map(str::to_string),
        })
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({"list_id": self.list_id});
        put(&mut args, "display_name", self.display_name.as_deref());
        put(&mut args, "icon_emoji", self.icon_emoji.as_deref());
        put(
            &mut args,
            "display_description",
            self.display_description.as_deref(),
        );
        args
    }
}

/// `add_option_to_watchlist` and `remove_option_from_watchlist`. `position_type`
/// applies to every contract in the call, so a mixed add is two calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionWatchlistChange {
    option_ids: Vec<String>,
    /// `long` (default) or `short`; on a removal it must match the add.
    pub position_type: Option<String>,
}

impl OptionWatchlistChange {
    /// # Errors
    ///
    /// No contracts, or a blank id.
    pub fn new(option_ids: &[String]) -> Result<Self, String> {
        if option_ids.is_empty() {
            return Err("an options-watchlist change names at least one contract".to_string());
        }
        let option_ids: Vec<String> = option_ids.iter().map(|id| id.trim().to_string()).collect();
        if option_ids.iter().any(String::is_empty) {
            return Err("an options-watchlist change names each contract".to_string());
        }
        Ok(Self {
            option_ids,
            position_type: None,
        })
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({"option_ids": self.option_ids});
        put(&mut args, "position_type", self.position_type.as_deref());
        args
    }
}

/// `create_alert`. The condition family decides whether `threshold`, `indicator`
/// or neither applies; the words are the tool's own and are passed through rather
/// than enumerated, because new conditions ship on the server's schedule.
#[derive(Debug, Clone, PartialEq)]
pub struct AlertCreate {
    pub symbol: String,
    pub condition_type: String,
    /// `equity` or `crypto`; omitted resolves as equity first.
    pub asset_class: Option<String>,
    /// Decimal text. Not used by price-vs-indicator-line conditions.
    pub threshold: Option<String>,
    /// The indicator configuration, required by every indicator condition.
    pub indicator: Option<Value>,
}

impl AlertCreate {
    #[must_use]
    pub fn new(symbol: &str, condition_type: &str) -> Self {
        Self {
            symbol: symbol.trim().to_uppercase(),
            condition_type: condition_type.trim().to_string(),
            asset_class: None,
            threshold: None,
            indicator: None,
        }
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({"symbol": self.symbol, "condition_type": self.condition_type});
        put(&mut args, "asset_class", self.asset_class.as_deref());
        put(&mut args, "threshold", self.threshold.as_deref());
        put_json(&mut args, "indicator", self.indicator.clone());
        args
    }
}

/// `update_alert`: only the fields sent change, and the condition may only move
/// within its own family.
#[derive(Debug, Clone, PartialEq)]
pub struct AlertUpdate {
    alert_id: String,
    enabled: Option<bool>,
    condition_type: Option<String>,
    threshold: Option<String>,
    indicator: Option<Value>,
}

impl AlertUpdate {
    /// # Errors
    ///
    /// An empty alert id, or nothing to change — the tool requires at least one of
    /// `enabled`, `condition_type`, `threshold` or `indicator`.
    pub fn new(
        alert_id: &str,
        enabled: Option<bool>,
        condition_type: Option<&str>,
        threshold: Option<&str>,
        indicator: Option<Value>,
    ) -> Result<Self, String> {
        let alert_id = alert_id.trim().to_string();
        if alert_id.is_empty() {
            return Err("an alert update names the alert".to_string());
        }
        if enabled.is_none()
            && condition_type.is_none()
            && threshold.is_none()
            && indicator.is_none()
        {
            return Err(
                "update_alert changes at least one of enabled, condition_type, threshold or \
                 indicator"
                    .to_string(),
            );
        }
        Ok(Self {
            alert_id,
            enabled,
            condition_type: condition_type.map(str::to_string),
            threshold: threshold.map(str::to_string),
            indicator,
        })
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({"alert_id": self.alert_id});
        put_json(&mut args, "enabled", self.enabled.map(|v| json!(v)));
        put(&mut args, "condition_type", self.condition_type.as_deref());
        put(&mut args, "threshold", self.threshold.as_deref());
        put_json(&mut args, "indicator", self.indicator.clone());
        args
    }
}

/// `delete_alert`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlertDelete {
    pub alert_id: String,
    pub confirm: Option<bool>,
}

impl AlertDelete {
    #[must_use]
    pub fn new(alert_id: &str) -> Self {
        Self {
            alert_id: alert_id.trim().to_string(),
            confirm: None,
        }
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({"alert_id": self.alert_id});
        put_json(&mut args, "confirm", self.confirm.map(|v| json!(v)));
        args
    }
}

/// `mark_alerts_read`: named events, or everything through one instant. Exactly
/// one, as the tool states — which is why the two ways in are two constructors
/// and the fields are private.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlertsRead {
    alert_log_ids: Option<Vec<String>>,
    all_through: Option<String>,
}

impl AlertsRead {
    /// `alert_log_id`s off `get_alert_log` — never an `alert_id`.
    ///
    /// # Errors
    ///
    /// No events, more than the 100 the server takes in one call, or an empty id.
    pub fn events(alert_log_ids: &[String]) -> Result<Self, String> {
        if alert_log_ids.is_empty() || alert_log_ids.len() > 100 {
            return Err(format!(
                "mark_alerts_read takes 1..=100 alert_log_ids; got {}",
                alert_log_ids.len()
            ));
        }
        let ids: Vec<String> = alert_log_ids
            .iter()
            .map(|id| id.trim().to_string())
            .collect();
        if ids.iter().any(String::is_empty) {
            return Err("mark_alerts_read names each alert_log_id".to_string());
        }
        Ok(Self {
            alert_log_ids: Some(ids),
            all_through: None,
        })
    }

    /// Every event at or before `instant`, ACROSS ALL SYMBOLS — RFC3339, and never
    /// in the future.
    ///
    /// # Errors
    ///
    /// An instant that is not RFC3339, or is in the future.
    pub fn through(instant: &str) -> Result<Self, String> {
        let instant = instant.trim();
        let at: jiff::Timestamp = instant
            .parse()
            .map_err(|e| format!("mark_alerts_read through {instant:?}: {e}"))?;
        if at > taji_plugin::clock::now() {
            return Err(format!(
                "mark_alerts_read through a future instant {instant}"
            ));
        }
        Ok(Self {
            alert_log_ids: None,
            all_through: Some(instant.to_string()),
        })
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({});
        put_json(
            &mut args,
            "alert_log_ids",
            self.alert_log_ids.as_ref().map(|ids| json!(ids)),
        );
        put(&mut args, "all_through", self.all_through.as_deref());
        args
    }
}

/// `create_scan`: a new saved scanner, or — with `scan_id` — a new active
/// configuration version of an existing one.
#[derive(Debug, Clone, PartialEq)]
pub struct ScanCreate {
    filters: Vec<Value>,
    columns: Option<Vec<Value>>,
    scan_id: Option<String>,
    preset: Option<String>,
    title: Option<String>,
}

/// `create_scan`'s presets, as the tool lists them.
const PRESETS: [&str; 5] = [
    "INITIAL",
    "DAILY_GAINERS",
    "DAILY_LOSERS",
    "HIGH_OPTIONS_VOLUME_IV",
    "UPCOMING_EARNINGS",
];

impl ScanCreate {
    /// `filters` are provider objects: an enum `filter_type` with a predicate and
    /// values, or a raw `expression`. Empty is legal: a preset alone makes a scan.
    /// With a `scan_id` they are always sent, even empty. `preset` is `INITIAL`,
    /// `DAILY_GAINERS`, `DAILY_LOSERS`, `HIGH_OPTIONS_VOLUME_IV` or
    /// `UPCOMING_EARNINGS`.
    ///
    /// # Errors
    ///
    /// A blank `scan_id`; a non-`INITIAL` preset alongside a `scan_id`, an
    /// expression filter or columns, which take the tool's transactional path; or
    /// `INITIAL` without filters.
    pub fn new(
        filters: Vec<Value>,
        columns: Option<Vec<Value>>,
        scan_id: Option<&str>,
        preset: Option<&str>,
        title: Option<&str>,
    ) -> Result<Self, String> {
        let scan_id = scan_id.map(|id| id.trim().to_string());
        if scan_id.as_deref() == Some("") {
            return Err("create_scan names the scan it updates".to_string());
        }
        let preset = preset.map(|p| p.trim().to_uppercase());
        if let Some(word) = preset.as_deref()
            && !PRESETS.contains(&word)
        {
            return Err(format!(
                "create_scan preset {word}: one of {}",
                PRESETS.join(", ")
            ));
        }
        match preset.as_deref() {
            Some("INITIAL") if filters.is_empty() => {
                return Err("create_scan preset INITIAL needs filters".to_string());
            }
            Some("INITIAL") | None => {}
            Some(other) => {
                let transactional = scan_id.is_some()
                    || columns.is_some()
                    || filters.iter().any(|f| f.get("expression").is_some());
                if transactional {
                    return Err(format!(
                        "create_scan preset {other} cannot combine with a scan_id, expression \
                         filters or columns"
                    ));
                }
            }
        }
        Ok(Self {
            filters,
            columns,
            scan_id,
            preset,
            title: title.map(str::to_string),
        })
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({});
        put(&mut args, "scan_id", self.scan_id.as_deref());
        put(&mut args, "preset", self.preset.as_deref());
        // `filters` is required alongside `scan_id`, even as `[]`.
        if self.scan_id.is_some() || !self.filters.is_empty() {
            args["filters"] = json!(self.filters);
        }
        put_json(
            &mut args,
            "columns",
            self.columns.as_ref().map(|c| json!(c)),
        );
        put(&mut args, "title", self.title.as_deref());
        args
    }
}

/// `preview_scan`: the same filter set evaluated live and NOT saved, which is how
/// a raw expression is validated before `create_scan` persists it.
#[derive(Debug, Clone, PartialEq)]
pub struct ScanPreview {
    filters: Vec<Value>,
    pub columns: Option<Vec<Value>>,
}

impl ScanPreview {
    /// # Errors
    ///
    /// An empty filter set: the tool requires a non-empty one, unlike
    /// [`ScanCreate`].
    pub fn new(filters: Vec<Value>) -> Result<Self, String> {
        if filters.is_empty() {
            return Err("preview_scan evaluates a non-empty filter set".to_string());
        }
        Ok(Self {
            filters,
            columns: None,
        })
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({"filters": self.filters});
        put_json(
            &mut args,
            "columns",
            self.columns.as_ref().map(|c| json!(c)),
        );
        args
    }
}

/// `update_scan_filters`: REPLACE semantics — this is the whole filter set the
/// scan will have. Expression filters are rejected by this tool; they save
/// through `create_scan` with a `scan_id`, so [`Self::new`] refuses them.
#[derive(Debug, Clone, PartialEq)]
pub struct ScanFilters {
    pub scan_id: String,
    /// `[]` clears every filter, which is why it is not refused here.
    pub filters: Vec<Value>,
}

impl ScanFilters {
    /// # Errors
    ///
    /// A blank scan id, or a filter carrying an `expression`.
    pub fn new(scan_id: &str, filters: Vec<Value>) -> Result<Self, String> {
        let scan_id = scan_id.trim().to_string();
        if scan_id.is_empty() {
            return Err("update_scan_filters names the scan".to_string());
        }
        if filters.iter().any(|f| f.get("expression").is_some()) {
            return Err(
                "update_scan_filters rejects expression filters; save them through create_scan \
                 with a scan_id"
                    .to_string(),
            );
        }
        Ok(Self { scan_id, filters })
    }

    pub(super) fn arguments(&self) -> Value {
        json!({"scan_id": self.scan_id, "filters": self.filters})
    }
}

/// `update_scan_config`: the sort, or the extra columns, or both.
#[derive(Debug, Clone, PartialEq)]
pub struct ScanConfig {
    scan_id: String,
    sorting_column: Option<String>,
    sorting_direction: Option<String>,
    columns: Option<Vec<Value>>,
}

impl ScanConfig {
    /// `sort` is the column's DISPLAY NAME and `asc`/`desc`; `columns` REPLACES the
    /// scan's extra columns.
    ///
    /// # Errors
    ///
    /// An empty scan id, or neither a sort nor a non-empty column set — an empty
    /// `columns` means sorting-only, and a direction only comes with a column.
    pub fn new(
        scan_id: &str,
        sort: Option<(&str, &str)>,
        columns: Option<Vec<Value>>,
    ) -> Result<Self, String> {
        let scan_id = scan_id.trim().to_string();
        if scan_id.is_empty() {
            return Err("a scan config names the scan".to_string());
        }
        if sort.is_none() && columns.as_ref().is_none_or(Vec::is_empty) {
            return Err("update_scan_config changes the sort, the columns, or both".to_string());
        }
        Ok(Self {
            scan_id,
            sorting_column: sort.map(|(column, _)| column.to_string()),
            sorting_direction: sort.map(|(_, direction)| direction.to_string()),
            columns,
        })
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({"scan_id": self.scan_id});
        put(&mut args, "sorting_column", self.sorting_column.as_deref());
        put(
            &mut args,
            "sorting_direction",
            self.sorting_direction.as_deref(),
        );
        put_json(
            &mut args,
            "columns",
            self.columns.as_ref().map(|c| json!(c)),
        );
        args
    }
}

/// A Legend chart's interval: `amount` of `unit`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegendInterval {
    pub amount: u32,
    pub unit: String,
}

/// `set_legend_chart_settings`: a Legend chart's interval, timeframe or type, by its id (a chart widget's
/// `widget_id` in `get_legend_layouts`). The chart's symbol is its linking group's, which no tool sets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegendChartSettings {
    pub chart_id: String,
    pub interval: Option<LegendInterval>,
    pub timeframe: Option<String>,
    pub chart_type: Option<String>,
}

impl LegendChartSettings {
    /// # Errors
    ///
    /// A blank chart id: the tool requires one.
    pub fn new(chart_id: &str) -> Result<Self, String> {
        let chart_id = chart_id.trim().to_string();
        if chart_id.is_empty() {
            return Err("set_legend_chart_settings names the chart".to_string());
        }
        Ok(Self {
            chart_id,
            interval: None,
            timeframe: None,
            chart_type: None,
        })
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({"chart_id": self.chart_id});
        put_json(
            &mut args,
            "interval",
            (self.interval.as_ref()).map(|i| json!({"amount": i.amount, "unit": i.unit})),
        );
        put(&mut args, "timeframe", self.timeframe.as_deref());
        put(&mut args, "chart_type", self.chart_type.as_deref());
        args
    }
}

/// `add_legend_indicator`: a built-in indicator on a Legend chart by its id, at the vendor's defaults
/// (the tool's `parameters` is never sent: Level 2 then takes maxRows 100 and AUTO aggregation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddLegendIndicator {
    pub chart_id: String,
    pub indicator: String,
}

impl AddLegendIndicator {
    /// # Errors
    ///
    /// A blank chart id or indicator name: the tool requires both.
    pub fn new(chart_id: &str, indicator: &str) -> Result<Self, String> {
        let (chart_id, indicator) = (chart_id.trim(), indicator.trim());
        if chart_id.is_empty() || indicator.is_empty() {
            return Err("add_legend_indicator names the chart and the indicator".to_string());
        }
        Ok(Self {
            chart_id: chart_id.to_string(),
            indicator: indicator.to_string(),
        })
    }

    pub(super) fn arguments(&self) -> Value {
        json!({"chart_id": self.chart_id, "indicator": self.indicator})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_legend_indicator_names_its_chart_and_sends_no_parameters() {
        let add = AddLegendIndicator::new(" chart-1 ", "Level 2").expect("both named");
        assert_eq!(
            add.arguments(),
            json!({"chart_id": "chart-1", "indicator": "Level 2"})
        );
        assert!(AddLegendIndicator::new("", "Level 2").is_err());
        assert!(AddLegendIndicator::new("chart-1", " ").is_err());
    }

    /// The three item kinds are one field, so a change can never name two of them
    /// — the tool's "mutually exclusive" rule, as a type.
    #[test]
    fn a_watchlist_change_names_exactly_one_kind_of_item() {
        let change =
            WatchlistChange::new("list-1", WatchlistItems::Symbols(vec!["AAPL".to_string()]))
                .expect("one symbol");
        assert_eq!(
            change.arguments(),
            json!({"list_id": "list-1", "symbols": ["AAPL"]})
        );
        assert!(WatchlistChange::new("", WatchlistItems::IndexIds(vec!["x".into()])).is_err());
        assert!(WatchlistChange::new("list-1", WatchlistItems::Symbols(Vec::new())).is_err());
    }

    /// Exactly one of the two ways to mark alerts read, and the server's 100 cap.
    #[test]
    fn marking_alerts_read_is_named_events_or_one_instant() {
        let ids: Vec<String> = (0..101).map(|i| format!("evt-{i}")).collect();
        assert!(AlertsRead::events(&ids).is_err());
        assert!(AlertsRead::events(&ids[..100]).is_ok());
        assert!(AlertsRead::events(&[]).is_err());
        assert_eq!(
            AlertsRead::through("2026-09-21T13:00:00Z")
                .expect("an instant")
                .arguments(),
            json!({"all_through": "2026-09-21T13:00:00Z"})
        );
        assert!(AlertsRead::through("  ").is_err());
    }

    /// "Never a future timestamp", and an id that is only spaces names no event.
    #[test]
    fn marking_alerts_read_refuses_a_future_instant_and_blank_ids() {
        assert!(AlertsRead::through("2999-01-01T00:00:00Z").is_err());
        assert!(AlertsRead::through("yesterday").is_err());
        assert!(AlertsRead::events(&["evt-1".to_string(), "  ".to_string()]).is_err());
        assert_eq!(
            AlertsRead::events(&[" evt-1 ".to_string()])
                .expect("trimmed")
                .arguments(),
            json!({"alert_log_ids": ["evt-1"]})
        );
    }

    /// `update_watchlist` needs a list and at least one field.
    #[test]
    fn a_watchlist_update_names_the_list_and_a_field() {
        assert!(WatchlistUpdate::new("list-1", None, None, None).is_err());
        assert!(WatchlistUpdate::new(" ", Some("Movers"), None, None).is_err());
        let update = WatchlistUpdate::new("list-1", None, Some("rocket"), None).expect("one field");
        assert_eq!(
            update.arguments(),
            json!({"list_id": "list-1", "icon_emoji": "rocket"})
        );
    }

    /// "update_scan_filters rejects expressions": they go through `create_scan`.
    #[test]
    fn update_scan_filters_refuses_an_expression_filter() {
        let err = ScanFilters::new("scan-1", vec![json!({"expression": "dayVolume"})])
            .expect_err("an expression");
        assert!(err.contains("create_scan"), "{err}");
        assert!(ScanFilters::new("scan-1", Vec::new()).is_ok());
    }

    /// `filters` is required with `scan_id`, an empty set included.
    #[test]
    fn a_scan_version_always_sends_filters() {
        let scan = ScanCreate::new(Vec::new(), None, None, None, None).expect("a bare scan");
        assert!(scan.arguments().get("filters").is_none());
        let scan =
            ScanCreate::new(Vec::new(), None, Some("scan-1"), None, None).expect("a version");
        assert_eq!(
            scan.arguments(),
            json!({"scan_id": "scan-1", "filters": []})
        );
    }

    /// "A non-INITIAL preset cannot be combined with" a scan_id, expression
    /// filters or columns, and INITIAL "is only valid if filters are provided".
    #[test]
    fn a_scan_preset_takes_the_tools_path_or_none() {
        let expression = || vec![json!({"expression": "dayVolume", "predicate": ">"})];
        let enum_filter = || vec![json!({"filter_type": "FILTER_TYPE_RSI", "predicate": ">"})];
        let create = |filters, columns, scan_id, preset| {
            ScanCreate::new(filters, columns, scan_id, preset, None)
        };
        let gainers = Some("DAILY_GAINERS");
        assert!(create(Vec::new(), None, None, gainers).is_ok());
        assert!(create(enum_filter(), None, None, gainers).is_ok());
        assert!(create(expression(), None, None, gainers).is_err());
        assert!(create(Vec::new(), Some(Vec::new()), None, gainers).is_err());
        assert!(create(Vec::new(), None, Some("scan-1"), gainers).is_err());

        assert!(create(Vec::new(), None, None, Some("INITIAL")).is_err());
        assert!(create(expression(), None, Some("scan-1"), Some("INITIAL")).is_ok());
        assert!(create(expression(), None, None, None).is_ok());
        assert!(create(Vec::new(), None, Some(" "), None).is_err());
        assert!(create(Vec::new(), None, None, Some("top_movers")).is_err());
        assert!(create(Vec::new(), None, None, Some("daily_losers")).is_ok());
    }

    /// A blank name or id names nothing, and an option id is trimmed like the rest.
    #[test]
    fn blank_names_and_ids_are_refused() {
        assert!(WatchlistCreate::new("  ").is_err());
        assert!(ScanFilters::new(" ", Vec::new()).is_err());
        assert!(OptionWatchlistChange::new(&["opt-1".to_string(), " ".to_string()]).is_err());
        assert_eq!(
            OptionWatchlistChange::new(&[" opt-1 ".to_string()])
                .expect("trimmed")
                .arguments(),
            json!({"option_ids": ["opt-1"]})
        );
    }

    /// An empty `columns` means sorting-only, so it is no change without a sort.
    #[test]
    fn an_empty_column_set_without_a_sort_is_refused() {
        assert!(ScanConfig::new("scan-1", None, Some(Vec::new())).is_err());
        assert!(ScanConfig::new("scan-1", Some(("Volume", "asc")), Some(Vec::new())).is_ok());
    }

    /// A no-op update is a refusal at construction rather than a `-32602` later.
    #[test]
    fn an_empty_update_is_refused() {
        assert!(AlertUpdate::new("alert-1", None, None, None, None).is_err());
        assert!(AlertUpdate::new("", Some(false), None, None, None).is_err());
        let alert = AlertUpdate::new("alert-1", Some(false), None, None, None).expect("one field");
        assert_eq!(alert.arguments()["enabled"], false);

        assert!(ScanConfig::new("scan-1", None, None).is_err());
        assert!(ScanConfig::new("", Some(("Volume", "desc")), None).is_err());
        let scan = ScanConfig::new("scan-1", Some(("Volume", "desc")), None).expect("a sort");
        assert_eq!(scan.arguments()["sorting_direction"], "desc");

        assert!(ScanPreview::new(Vec::new()).is_err());
        assert!(ScanPreview::new(vec![json!({"expression": "dayVolume"})]).is_ok());
    }
}
