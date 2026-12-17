//! One chart pane's settings, the chart Settings dialog as far as the
//! window draws them: what `set_view {settings}` patches and the window reads.
//! Each default is the standard one, else what the window drew before the field existed.

/// A `#rrggbb` colour, lowercased.
#[derive(
    Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(try_from = "String", into = "String")]
pub struct Hex(String);

impl TryFrom<String> for Hex {
    type Error = String;
    fn try_from(word: String) -> Result<Self, String> {
        let digits = word.strip_prefix('#').unwrap_or("");
        if digits.len() == 6 && digits.chars().all(|c| c.is_ascii_hexdigit()) {
            Ok(Self(word.to_ascii_lowercase()))
        } else {
            Err(format!("{word} is not #rrggbb"))
        }
    }
}

impl From<Hex> for String {
    fn from(hex: Hex) -> Self {
        hex.0
    }
}

/// The Precision menu stops at 15 decimals.
pub const MAX_PRECISION: u8 = 15;

fn hex(word: &str) -> Hex {
    Hex(word.to_owned())
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum LineStyle {
    Solid,
    #[default]
    Dashed,
    Dotted,
}

/// When a group of the chart's buttons shows.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Shown {
    #[default]
    Hover,
    Always,
    Never,
}

/// What the legend's title reads.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum TitleSource {
    #[default]
    Description,
    Ticker,
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Ground {
    #[default]
    Solid,
    Gradient,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ChartSettings {
    // Symbol
    /// Candle, Heikin-Ashi, volume-candle and bar styles colour a bar by its close against the previous bar's close, not by its own open and close.
    pub prev_close_colors: bool,
    /// Whether candle bodies are drawn; `body_up` and `body_down` colour them.
    pub body: bool,
    pub body_up: Hex,
    pub body_down: Hex,
    /// Whether candle wicks are drawn; `wick_up` and `wick_down` colour them.
    pub wick: bool,
    pub wick_up: Hex,
    pub wick_down: Hex,
    /// Whether candle borders are drawn; `border_up` and `border_down` colour them.
    pub border: bool,
    pub border_up: Hex,
    pub border_down: Hex,
    // Symbol, the other styles' rows: each style's colours, per style.
    pub bar_up: Hex,
    pub bar_down: Hex,
    /// Bars without the open tick.
    pub hlc_bars: bool,
    /// Line, Line with markers and Step line.
    pub line_color: Hex,
    /// Area's line; its fill is the line's colour fading down.
    pub area_line: Hex,
    pub hlc_high: Hex,
    pub hlc_low: Hex,
    pub hlc_close: Hex,
    pub baseline_top: Hex,
    pub baseline_bottom: Hex,
    /// Baseline's base, percent of the shown price range from its bottom.
    pub baseline_level: u8,
    pub column_up: Hex,
    pub column_down: Hex,
    /// Columns are coloured by the close against the previous bar's close, not by the bar's own open and close.
    pub column_prev_close: bool,
    pub high_low_color: Hex,
    /// Renko, Line break, Kagi, Point & figure and Range.
    pub brick_up: Hex,
    pub brick_down: Hex,
    /// Line break's number of lines a reversal must take out.
    pub line_break_lines: u8,
    /// Point & figure's reversal, in boxes.
    pub pnf_reversal: u8,
    /// Point & figure's One step back building: at a reversal of 1, a one-figure column takes the turn's figure.
    pub pnf_one_step_back: bool,
    /// Renko's, Kagi's and point & figure's Percentage LTP box, percent of the last price; `None` is the view's box.
    pub box_percent: Option<f64>,
    /// Decimals the price scale prints; `None` is the instrument's own.
    pub precision: Option<u8>,
    // Status line
    /// The symbol's logo in the legend.
    pub logo: bool,
    /// The symbol's title in the legend, as `title_source` says.
    pub title: bool,
    pub title_source: TitleSource,
    /// The open, high, low and close values on the legend's series line.
    pub ohlc: bool,
    /// The bar's change values on the legend's series line.
    pub bar_change: bool,
    /// The bar's volume, `Vol`, on the series line.
    pub volume: bool,
    /// Last day change values: the symbol's change on the day, after the bar's, not following the crosshair.
    pub day_change: bool,
    /// Each indicator's title in the legend.
    pub indicator_titles: bool,
    /// Each indicator's inputs in the legend.
    pub indicator_inputs: bool,
    /// Each indicator's values in the legend.
    pub indicator_values: bool,
    /// The legend's chevron folded the price's rows into one line of their names.
    pub indicators_folded: bool,
    // Scales and lines
    pub scale_modes: Shown,
    /// The plus button on the price axis.
    pub plus_button: bool,
    /// The countdown to the bar's close on the price axis.
    pub countdown: bool,
    /// The last price's tag on the price axis.
    pub last_value: bool,
    /// The last price's line across the plot.
    pub last_line: bool,
    /// The visible range's high and low price tags on the price axis.
    pub high_low_value: bool,
    /// The visible range's high and low price lines across the plot.
    pub high_low_line: bool,
    /// The pre-market, post-market or overnight last trade's tag on the price axis, and its line across the plot.
    pub ext_value: bool,
    /// The extended-hours last trade's line across the plot; `ext_value` is its tag.
    pub ext_line: bool,
    /// The symbol's name beside its last price tag.
    pub symbol_label: bool,
    /// The previous session's close: its tag on the price axis and its line across the plot.
    pub prev_close_value: bool,
    /// The previous close's line across the plot; `prev_close_value` is its tag.
    pub prev_close_line: bool,
    /// The quote's bid and ask: their tags and lines.
    pub bid_ask_value: bool,
    /// The bid and ask lines across the plot; `bid_ask_value` is their tags.
    pub bid_ask_line: bool,
    /// Indicators' names beside their value tags, and the value tags themselves.
    pub indicator_labels: bool,
    /// Each indicator's value tag on the price axis.
    pub indicator_value_labels: bool,
    /// Tags stack clear of one another rather than overlapping at their prices.
    pub no_overlap: bool,
    /// The weekday in the time axis's and crosshair's date labels.
    pub day_of_week: bool,
    /// The price scale fits the bars alone, not the compared lines.
    pub scale_price_only: bool,
    /// The timeframe follows the zoom: a bar narrower than `auto_min_px` moves the pane to the ladder's next coarser
    /// rung, one wider than `auto_max_px` to its next finer.
    pub auto_timeframe: bool,
    /// Pixels; a bar narrower than this moves the pane to the next coarser rung. At least 0.5.
    pub auto_min_px: f64,
    /// Pixels; a bar wider than this moves the pane to the next finer rung. Over twice `auto_min_px`.
    pub auto_max_px: f64,
    /// The rungs, finest first, each an interval word.
    pub auto_ladder: Vec<String>,
    // Canvas
    /// Whether the canvas is one colour or a vertical gradient.
    pub background_type: Ground,
    /// The solid colour, and a gradient's bottom.
    pub background: Hex,
    pub background_top: Hex,
    /// Vertical grid lines.
    pub grid_v: bool,
    pub grid_v_color: Hex,
    /// The vertical grid lines' stroke.
    pub grid_v_style: LineStyle,
    /// Horizontal grid lines.
    pub grid_h: bool,
    pub grid_h_color: Hex,
    /// The horizontal grid lines' stroke.
    pub grid_h_style: LineStyle,
    pub separator_color: Hex,
    pub crosshair_color: Hex,
    /// The crosshair's stroke.
    pub crosshair_style: LineStyle,
    pub scale_text: Hex,
    pub nav_buttons: Shown,
    // Trading
    /// The account's positions and working orders on the chart.
    pub orders: bool,
    /// An arrow at each fill's bar.
    pub executions: bool,
    // Alerts
    /// The alerts' lines on the chart; `alert_color` colours them.
    pub alert_lines: bool,
    pub alert_color: Hex,
    /// A paused, triggered or expired alert's line is hidden.
    pub alert_active_only: bool,
    /// Whether an alert's fire plays its sound; `alert_volume` sets the level.
    pub alert_sound: bool,
    /// Percent; above 100 plays at 100.
    pub alert_volume: u8,
    /// A fire's toast closes itself after 20 s.
    pub alert_hide_toasts: bool,
    // Events
    /// A dashed line at each new session on an intraday chart.
    pub session_breaks: bool,
    /// Badges on the price pane's floor: the Events rows.
    pub events_dividends: bool,
    /// Split badges on the price pane's floor.
    pub events_splits: bool,
    /// Earnings badges on the price pane's floor.
    pub events_earnings: bool,
    /// Latest-news badges on the price pane's floor.
    pub events_news: bool,
    /// Open-market insider buys and sells at their trade date.
    pub events_insiders: bool,
    /// 8-K filings at their filed date.
    pub events_filings: bool,
    /// A vertical line at each served earnings date: the Earnings
    /// breaks.
    pub events_earnings_breaks: bool,
}

impl Default for ChartSettings {
    fn default() -> Self {
        Self {
            prev_close_colors: false,
            body: true,
            body_up: hex("#1fc7a0"),
            body_down: hex("#ff4d5e"),
            wick: true,
            wick_up: hex("#1fc7a0"),
            wick_down: hex("#ff4d5e"),
            border: true,
            border_up: hex("#1fc7a0"),
            border_down: hex("#ff4d5e"),
            bar_up: hex("#1fc7a0"),
            bar_down: hex("#ff4d5e"),
            hlc_bars: false,
            line_color: hex("#2962ff"),
            area_line: hex("#2962ff"),
            hlc_high: hex("#00bcd4"),
            hlc_low: hex("#e91e63"),
            hlc_close: hex("#2962ff"),
            baseline_top: hex("#1fc7a0"),
            baseline_bottom: hex("#ff4d5e"),
            baseline_level: 50,
            column_up: hex("#1fc7a0"),
            column_down: hex("#ff4d5e"),
            column_prev_close: true,
            high_low_color: hex("#2962ff"),
            brick_up: hex("#1fc7a0"),
            brick_down: hex("#ff4d5e"),
            line_break_lines: 3,
            pnf_reversal: 3,
            pnf_one_step_back: false,
            box_percent: None,
            precision: None,
            logo: true,
            title: true,
            title_source: TitleSource::Description,
            ohlc: true,
            bar_change: true,
            volume: false,
            day_change: false,
            indicator_titles: true,
            indicator_inputs: true,
            indicator_values: true,
            indicators_folded: false,
            scale_modes: Shown::Hover,
            plus_button: true,
            // From here to no_overlap, the factory Labels and Lines.
            countdown: true,
            last_value: true,
            last_line: true,
            high_low_value: false,
            high_low_line: false,
            ext_value: true,
            ext_line: true,
            symbol_label: false,
            prev_close_value: false,
            prev_close_line: false,
            bid_ask_value: false,
            bid_ask_line: false,
            indicator_labels: false,
            indicator_value_labels: true,
            no_overlap: true,
            day_of_week: true,
            scale_price_only: false,
            auto_timeframe: true,
            auto_min_px: 1.5,
            auto_max_px: 30.0,
            auto_ladder: ["1m", "5m", "15m", "1h", "4h", "D", "W", "M"]
                .map(str::to_owned)
                .to_vec(),
            background_type: Ground::Solid,
            background: hex("#0f0f0f"),
            background_top: hex("#1f1f1f"),
            grid_v: true,
            grid_v_color: hex("#3c3c3c"),
            grid_v_style: LineStyle::Dotted,
            grid_h: true,
            grid_h_color: hex("#3c3c3c"),
            grid_h_style: LineStyle::Dotted,
            separator_color: hex("#2e2e2e"),
            crosshair_color: hex("#8c8c8c"),
            crosshair_style: LineStyle::Dashed,
            scale_text: hex("#b8b8b8"),
            nav_buttons: Shown::Hover,
            orders: true,
            executions: true,
            alert_lines: true,
            alert_color: hex("#dbdbdb"),
            alert_active_only: true,
            alert_sound: true,
            alert_volume: 50,
            alert_hide_toasts: true,
            session_breaks: false,
            events_dividends: true,
            events_splits: true,
            events_earnings: true,
            events_news: true,
            events_insiders: false,
            events_filings: false,
            events_earnings_breaks: false,
        }
    }
}

impl ChartSettings {
    /// These settings with `patch`'s fields over them; the words why when a
    /// field is unknown or off its type.
    ///
    /// # Errors
    /// A field the settings do not hold, or a value off its words.
    pub fn patched(
        &self,
        patch: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<Self, String> {
        let mut whole = match serde_json::to_value(self) {
            Ok(serde_json::Value::Object(map)) => map,
            _ => return Err("settings do not serialize".to_owned()),
        };
        for (key, value) in patch {
            whole.insert(key.clone(), value.clone());
        }
        let next: Self =
            serde_json::from_value(serde_json::Value::Object(whole)).map_err(|e| e.to_string())?;
        match next.precision {
            Some(places) if places > MAX_PRECISION => {
                return Err(format!(
                    "precision {places} is over {MAX_PRECISION} decimals"
                ));
            }
            _ => {}
        }
        if next.baseline_level > 100 {
            return Err(format!(
                "baseline_level {} is over 100 percent",
                next.baseline_level
            ));
        }
        if next.box_percent.is_some_and(|p| !(p > 0.0 && p <= 100.0)) {
            return Err("box_percent is over 0 and at most 100".to_owned());
        }
        if next.line_break_lines == 0 || next.pnf_reversal == 0 {
            return Err("line_break_lines and pnf_reversal are at least 1".to_owned());
        }
        if next.auto_min_px < 0.5 {
            return Err("auto_min_px is at least 0.5".to_owned());
        }
        if next.auto_max_px <= 2.0 * next.auto_min_px {
            return Err("auto_max_px is over twice auto_min_px".to_owned());
        }
        if let Some(word) = next
            .auto_ladder
            .iter()
            .find(|word| taji_types::Timeframe::from_word(word).is_none())
        {
            return Err(format!("auto_ladder: {word:?} is no interval"));
        }
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_patch_keeps_what_it_does_not_name() {
        let patch = serde_json::json!({ "grid_v": false, "body_up": "#ABCDEF" });
        let next = ChartSettings::default()
            .patched(patch.as_object().unwrap())
            .unwrap();
        assert!(!next.grid_v);
        assert_eq!(next.body_up, hex("#abcdef"));
        assert_eq!(next.grid_h, ChartSettings::default().grid_h);
    }

    #[test]
    fn last_day_change_is_off_and_round_trips() {
        assert!(!ChartSettings::default().day_change);
        let patch = serde_json::json!({ "day_change": true });
        let next = ChartSettings::default()
            .patched(patch.as_object().unwrap())
            .unwrap();
        let back: ChartSettings =
            serde_json::from_value(serde_json::to_value(&next).unwrap()).unwrap();
        assert!(back.day_change);
    }

    #[test]
    fn earnings_breaks_are_off_and_round_trip() {
        assert!(!ChartSettings::default().events_earnings_breaks);
        let patch = serde_json::json!({ "events_earnings_breaks": true });
        let next = ChartSettings::default()
            .patched(patch.as_object().unwrap())
            .unwrap();
        let back: ChartSettings =
            serde_json::from_value(serde_json::to_value(&next).unwrap()).unwrap();
        assert!(back.events_earnings_breaks);
    }

    #[test]
    fn the_legend_fold_is_open_and_round_trips() {
        assert!(!ChartSettings::default().indicators_folded);
        let patch = serde_json::json!({ "indicators_folded": true });
        let next = ChartSettings::default()
            .patched(patch.as_object().unwrap())
            .unwrap();
        let back: ChartSettings =
            serde_json::from_value(serde_json::to_value(&next).unwrap()).unwrap();
        assert!(back.indicators_folded);
    }

    #[test]
    fn auto_timeframe_defaults_and_round_trips() {
        let kept = ChartSettings::default();
        assert!(kept.auto_timeframe);
        assert_eq!((kept.auto_min_px, kept.auto_max_px), (1.5, 30.0));
        assert_eq!(
            kept.auto_ladder,
            ["1m", "5m", "15m", "1h", "4h", "D", "W", "M"]
        );
        let patch = serde_json::json!({
            "auto_timeframe": false, "auto_min_px": 2, "auto_max_px": 40, "auto_ladder": ["5m", "1h", "D"],
        });
        let next = kept.patched(patch.as_object().unwrap()).unwrap();
        let back: ChartSettings =
            serde_json::from_value(serde_json::to_value(&next).unwrap()).unwrap();
        assert_eq!(back, next);
        assert!(!back.auto_timeframe);
        assert_eq!(back.auto_ladder, ["5m", "1h", "D"]);
        // A layout kept before the fields existed reads their defaults.
        let older: ChartSettings = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(older, kept);
    }

    #[test]
    fn a_bad_patch_says_why() {
        for (patch, word) in [
            (serde_json::json!({ "grid": true }), "unknown field `grid`"),
            (
                serde_json::json!({ "body_up": "teal" }),
                "teal is not #rrggbb",
            ),
            (serde_json::json!({ "grid_v": 1 }), "expected a boolean"),
            (
                serde_json::json!({ "nav_buttons": "sometimes" }),
                "unknown variant",
            ),
            (serde_json::json!({ "precision": 16 }), "over 15 decimals"),
            (
                serde_json::json!({ "baseline_level": 101 }),
                "over 100 percent",
            ),
            (serde_json::json!({ "pnf_reversal": 0 }), "at least 1"),
            (serde_json::json!({ "box_percent": 0 }), "over 0"),
            (serde_json::json!({ "auto_min_px": 0.4 }), "at least 0.5"),
            (
                serde_json::json!({ "auto_min_px": 15, "auto_max_px": 30 }),
                "over twice",
            ),
            (
                serde_json::json!({ "auto_ladder": ["5m", "1D"] }),
                "\"1D\" is no interval",
            ),
        ] {
            let said = ChartSettings::default()
                .patched(patch.as_object().unwrap())
                .unwrap_err();
            assert!(said.contains(word), "{said}");
        }
    }
}
