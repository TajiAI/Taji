//! `set_view`'s style, scale and per-style settings words, as the agent posts them.

use serde_json::json;
use taji_brokerage::EquitySession;
use taji_pane_layout::{ChartSettings, ChartStyle, Scale};
use taji_types::DeskId;

use super::{AppVerb, viewing};

fn set(body: serde_json::Value) -> Result<AppVerb, (u16, String)> {
    viewing(
        DeskId(taji_types::ids::mint("desk")),
        Some(1),
        body.to_string().as_bytes(),
    )
    .map_err(|reply| {
        (
            reply.status,
            String::from_utf8_lossy(&reply.body).into_owned(),
        )
    })
}

/// A style word sets its style; one that needs ticks says so, and an unknown one names the known.
#[test]
fn every_style_word_sets_its_style_or_says_why_it_cannot_draw() {
    for (word, style) in [
        ("candles", ChartStyle::Candles),
        ("bars", ChartStyle::Bars),
        ("hollow_candles", ChartStyle::HollowCandles),
        ("volume_candles", ChartStyle::VolumeCandles),
        ("line", ChartStyle::Line),
        ("line_markers", ChartStyle::LineMarkers),
        ("step_line", ChartStyle::StepLine),
        ("area", ChartStyle::Area),
        ("hlc_area", ChartStyle::HlcArea),
        ("baseline", ChartStyle::Baseline),
        ("columns", ChartStyle::Columns),
        ("high_low", ChartStyle::HighLow),
        ("heikin", ChartStyle::Heikin),
        ("renko", ChartStyle::Renko),
        ("line_break", ChartStyle::LineBreak),
        ("kagi", ChartStyle::Kagi),
        ("point_figure", ChartStyle::PointFigure),
        ("range", ChartStyle::Range),
    ] {
        match set(json!({ "style": word })) {
            Ok(AppVerb::SetView {
                style: Some(got), ..
            }) => assert_eq!(got, style, "{word}"),
            other => panic!("{word}: {other:?}"),
        }
        assert_eq!(serde_json::to_value(style).unwrap(), json!(word));
    }
    for (word, says) in [
        ("volume_footprint", "volume_footprint: needs tick data"),
        ("tpo", "tpo: needs tick data"),
        (
            "session_volume_profile",
            "session_volume_profile: needs tick data",
        ),
        ("hollow", "hollow_candles"),
    ] {
        let (status, body) = set(json!({ "style": word })).unwrap_err();
        assert_eq!(status, 400, "{word}");
        assert!(body.contains(says), "{word}: {body}");
    }
}

/// `scale`, `adjust_dividends` (ADJ) and `session` (a `get/bars` word) are view words the
/// agent and the window post alike, each alone enough; a value its word does not take is 400.
#[test]
fn a_scale_an_adjustment_and_a_session_are_view_words() {
    for (word, scale) in [
        ("linear", Scale::Linear),
        ("log", Scale::Log),
        ("percent", Scale::Percent),
        ("indexed", Scale::Indexed),
    ] {
        match set(json!({ "scale": word, "invert": true })) {
            Ok(AppVerb::SetView {
                scale: Some(got),
                invert: Some(true),
                ..
            }) => assert_eq!(got, scale, "{word}"),
            other => panic!("{word}: {other:?}"),
        }
    }
    for on in [true, false] {
        match set(json!({ "adjust_dividends": on })) {
            Ok(AppVerb::SetView {
                adjust_dividends: Some(got),
                ..
            }) => assert_eq!(got, on),
            other => panic!("{on}: {other:?}"),
        }
    }
    for (word, session) in [
        ("regular", EquitySession::Regular),
        ("extended", EquitySession::Extended),
        ("24h", EquitySession::H24),
        ("pre", EquitySession::Pre),
        ("post", EquitySession::Post),
    ] {
        match set(json!({ "session": word })) {
            Ok(AppVerb::SetView {
                session: Some(got), ..
            }) => assert_eq!(got, session, "{word}"),
            other => panic!("{word}: {other:?}"),
        }
    }
    for bad in [
        json!({ "adjust_dividends": "on" }),
        json!({ "session": "overnight" }),
        json!({ "session": true }),
    ] {
        assert_eq!(set(bad.clone()).unwrap_err().0, 400, "{bad}");
    }
}

/// A setting the agent posts patches the chart's; one of another type, or out of its range, is 400.
#[test]
fn every_setting_patches_and_refuses_a_value_it_does_not_take() {
    let patched = |patch: &serde_json::Value| {
        let Ok(AppVerb::SetView {
            settings: Some(fields),
            ..
        }) = set(json!({ "settings": patch }))
        else {
            panic!("{patch} refused");
        };
        serde_json::to_value(ChartSettings::default().patched(&fields).unwrap()).unwrap()
    };
    let patch = json!({
        "bar_up": "#000001", "bar_down": "#000002", "hlc_bars": true,
        "line_color": "#000003", "area_line": "#000004",
        "hlc_high": "#000005", "hlc_low": "#000006", "hlc_close": "#000007",
        "baseline_top": "#000008", "baseline_bottom": "#000009", "baseline_level": 30,
        "column_up": "#00000a", "column_down": "#00000b", "column_prev_close": false,
        "high_low_color": "#00000c", "brick_up": "#00000d", "brick_down": "#00000e",
        "line_break_lines": 2, "pnf_reversal": 1, "pnf_one_step_back": true, "box_percent": 2.5,
    });
    let back = patched(&patch);
    for (key, value) in patch.as_object().unwrap() {
        assert_eq!(&back[key], value, "{key}");
    }
    let defaults = serde_json::to_value(ChartSettings::default()).unwrap();
    for (field, default) in [
        ("ext_value", true),
        ("ext_line", true),
        ("session_breaks", false),
        ("symbol_label", false),
        ("prev_close_value", false),
        ("prev_close_line", false),
        ("bid_ask_value", false),
        ("bid_ask_line", false),
        ("indicator_labels", false),
        ("indicator_value_labels", true),
        ("no_overlap", true),
    ] {
        let back = patched(&json!({ field: !default }));
        assert_eq!(back[field], json!(!default), "{field}");
        assert_eq!(defaults[field], json!(default), "{field}");
        assert_eq!(
            set(json!({ "settings": { field: "no" } })).unwrap_err().0,
            400,
            "{field}"
        );
    }
    for bad in [
        json!({ "baseline_level": 101 }),
        json!({ "line_break_lines": 0 }),
        json!({ "box_percent": 101 }),
    ] {
        assert_eq!(set(json!({ "settings": bad })).unwrap_err().0, 400, "{bad}");
    }
}
