//! `set_view`'s style, scale and per-style settings words, as the agent posts them.

use serde_json::json;
use taji_brokerage::EquitySession;
use taji_pane_layout::{ChartSettings, ChartStyle, Scale};
use taji_types::DeskId;

use super::{AppVerb, viewing};

fn set(body: serde_json::Value) -> Result<AppVerb, (u16, String)> {
    viewing(
        DeskId(uuid::Uuid::now_v7()),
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

#[test]
fn every_style_word_sets_its_style() {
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
}

#[test]
fn a_tick_style_says_why_it_cannot_draw() {
    for word in ["volume_footprint", "tpo", "session_volume_profile"] {
        let (status, body) = set(json!({ "style": word })).unwrap_err();
        assert_eq!(status, 400);
        assert!(
            body.contains(&format!("{word}: needs tick data; Taji charts 1m and up")),
            "{body}"
        );
    }
    let (status, body) = set(json!({ "style": "hollow" })).unwrap_err();
    assert_eq!(status, 400);
    assert!(body.contains("hollow_candles"), "{body}");
}

#[test]
fn every_scale_word_sets_its_mode() {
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
}

#[test]
fn each_style_setting_patches() {
    let patch = json!({
        "bar_up": "#000001", "bar_down": "#000002", "hlc_bars": true,
        "line_color": "#000003", "area_line": "#000004",
        "hlc_high": "#000005", "hlc_low": "#000006", "hlc_close": "#000007",
        "baseline_top": "#000008", "baseline_bottom": "#000009", "baseline_level": 30,
        "column_up": "#00000a", "column_down": "#00000b", "column_prev_close": false,
        "high_low_color": "#00000c", "brick_up": "#00000d", "brick_down": "#00000e",
        "line_break_lines": 2, "pnf_reversal": 1, "pnf_one_step_back": true, "box_percent": 2.5,
    });
    let Ok(AppVerb::SetView {
        settings: Some(fields),
        ..
    }) = set(json!({ "settings": patch }))
    else {
        panic!("settings refused");
    };
    let next = ChartSettings::default().patched(&fields).unwrap();
    let back = serde_json::to_value(next).unwrap();
    for (key, value) in patch.as_object().unwrap() {
        assert_eq!(&back[key], value, "{key}");
    }
    for bad in [
        json!({ "baseline_level": 101 }),
        json!({ "line_break_lines": 0 }),
        json!({ "box_percent": 101 }),
    ] {
        assert_eq!(set(json!({ "settings": bad })).unwrap_err().0, 400);
    }
}

/// A boolean pane setting the agent sets: one test per field.
fn sets_a_bool(field: &str, default: bool) {
    let Ok(AppVerb::SetView {
        settings: Some(fields),
        ..
    }) = set(json!({ "settings": { field: !default } }))
    else {
        panic!("{field} refused");
    };
    let back = serde_json::to_value(ChartSettings::default().patched(&fields).unwrap()).unwrap();
    assert_eq!(back[field], json!(!default), "{field}");
    assert_eq!(
        serde_json::to_value(ChartSettings::default()).unwrap()[field],
        json!(default),
        "{field}"
    );
    assert_eq!(
        set(json!({ "settings": { field: "no" } })).unwrap_err().0,
        400,
        "{field}"
    );
}

#[test]
fn ext_value_is_set_by_the_agent() {
    sets_a_bool("ext_value", true);
}

#[test]
fn ext_line_is_set_by_the_agent() {
    sets_a_bool("ext_line", true);
}

#[test]
fn session_breaks_is_set_by_the_agent() {
    sets_a_bool("session_breaks", false);
}

#[test]
fn symbol_label_is_set_by_the_agent() {
    sets_a_bool("symbol_label", false);
}

#[test]
fn prev_close_value_is_set_by_the_agent() {
    sets_a_bool("prev_close_value", false);
}

#[test]
fn prev_close_line_is_set_by_the_agent() {
    sets_a_bool("prev_close_line", false);
}

#[test]
fn bid_ask_value_is_set_by_the_agent() {
    sets_a_bool("bid_ask_value", false);
}

#[test]
fn bid_ask_line_is_set_by_the_agent() {
    sets_a_bool("bid_ask_line", false);
}

#[test]
fn indicator_labels_is_set_by_the_agent() {
    sets_a_bool("indicator_labels", false);
}

#[test]
fn indicator_value_labels_is_set_by_the_agent() {
    sets_a_bool("indicator_value_labels", true);
}

#[test]
fn no_overlap_is_set_by_the_agent() {
    sets_a_bool("no_overlap", true);
}

/// ADJ is a view word the agent and the window post alike: a bool, alone enough.
#[test]
fn adjust_dividends_is_a_view_word() {
    for on in [true, false] {
        match set(json!({ "adjust_dividends": on })) {
            Ok(AppVerb::SetView {
                adjust_dividends: Some(got),
                ..
            }) => assert_eq!(got, on),
            other => panic!("{on}: {other:?}"),
        }
    }
    assert_eq!(set(json!({ "adjust_dividends": "on" })).unwrap_err().0, 400);
}

/// `session` is a `get/bars` word, alone enough; another word is 400.
#[test]
fn session_is_a_view_word() {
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
    for bad in [json!("overnight"), json!(true)] {
        assert_eq!(set(json!({ "session": bad })).unwrap_err().0, 400);
    }
}
