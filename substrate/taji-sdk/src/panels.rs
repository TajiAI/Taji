//! Cards and the bars panel: figure panels the window draws, in the
//! drawings JSON.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::{Display, Write};

use crate::table::Position;
use crate::text::quote;
use crate::{Out, Pane, Unit};

words! {
    /// A pill's colour.
    Tone {
        Positive = "positive",
        Negative = "negative",
        Neutral = "neutral",
    }
}

/// A card's pill: 1 to 32 characters.
#[derive(Debug, PartialEq)]
pub struct Pill {
    pub text: String,
    pub tone: Tone,
}

taji_ta::clone_fields!(Pill { text, tone });

/// One figure of a card.
#[derive(Debug, PartialEq)]
pub struct CardValue {
    /// 1 to 64 characters.
    pub label: String,
    /// na or infinite draws no figure.
    pub value: f64,
    pub unit: Unit,
    /// Shows a sign on a positive figure.
    pub signed: bool,
}

taji_ta::clone_fields!(CardValue {
    label,
    value,
    unit,
    signed
});

/// A card of 1 to 12 figures: `Card { values, ..Card::default() }`.
#[derive(Debug, Default, PartialEq)]
pub struct Card {
    pub pill: Option<Pill>,
    /// Up to 128 characters.
    pub caption: String,
    /// Marks the figures as estimates.
    pub estimate: bool,
    pub values: Vec<CardValue>,
}

taji_ta::clone_fields!(Card {
    pill,
    caption,
    estimate,
    values
});

/// One bar of a [`BarsPanel`].
#[derive(Debug, Default, PartialEq)]
pub struct BarsCategory {
    /// 1 to 32 characters.
    pub label: String,
    /// na or infinite draws no bar.
    pub value: f64,
    /// Up to 32 characters under the label.
    pub sub: String,
}

taji_ta::clone_fields!(BarsCategory { label, value, sub });

/// A panel of 1 to 50 signed bars, one per category, in an indicator of
/// [`Pane::Own`] with no plots.
#[derive(Debug, PartialEq)]
pub struct BarsPanel {
    /// Up to 128 characters.
    pub caption: String,
    pub unit: Unit,
    pub signed: bool,
    pub estimate: bool,
    pub categories: Vec<BarsCategory>,
}

taji_ta::clone_fields!(BarsPanel {
    caption,
    unit,
    signed,
    estimate,
    categories
});

/// The cards by position and the bars panel.
#[derive(Default)]
pub(crate) struct Panels {
    cards: [Option<Card>; 9],
    bars: Option<BarsPanel>,
}

impl Clone for Panels {
    fn clone(&self) -> Self {
        Panels {
            cards: self.cards.clone(),
            bars: self.bars.clone(),
        }
    }
    fn clone_from(&mut self, source: &Self) {
        for (c, s) in self.cards.iter_mut().zip(&source.cards) {
            c.clone_from(s);
        }
        self.bars.clone_from(&source.bars);
    }
}

#[track_caller]
fn short(what: &str, name: impl Display, t: &str, min: usize, max: usize) {
    let n = t.chars().count();
    if n < min || n > max {
        panic!("{what}: {name} is {min} to {max} characters, not {n}");
    }
}

#[track_caller]
fn count(what: &str, name: &str, n: usize, max: usize) {
    if n < 1 || n > max {
        panic!("{what}: {name} holds 1 to {max}, not {n}");
    }
}

/// A panel's figure: na or infinite is null; else always with a point or
/// an exponent.
fn figure(o: &mut String, x: f64) {
    if x.is_finite() {
        let _ = write!(o, "{x:?}");
    } else {
        o.push_str("null");
    }
}

impl Panels {
    /// A table made at `p` drops the card there.
    pub(crate) fn drop_card(&mut self, p: Position) {
        self.cards[p as usize] = None;
    }

    /// The drawings JSON's `"cards"` and `"bars"` members, each with its
    /// leading comma, each only while one is held.
    pub(crate) fn json(&self, o: &mut String) {
        let held = Position::ALL.iter().zip(&self.cards);
        for (k, (p, c)) in held.filter_map(|(p, c)| Some((p, c.as_ref()?))).enumerate() {
            o.push_str(if k == 0 { ",\"cards\":[" } else { "," });
            let _ = write!(o, "{{\"position\":\"{}\",\"pill\":", p.word());
            match &c.pill {
                Some(pill) => {
                    o.push_str("{\"text\":");
                    quote(o, &pill.text);
                    let _ = write!(o, ",\"tone\":\"{}\"}}", pill.tone.word());
                }
                None => o.push_str("null"),
            }
            o.push_str(",\"caption\":");
            quote(o, &c.caption);
            let _ = write!(o, ",\"estimate\":{},\"values\":[", c.estimate);
            for (i, v) in c.values.iter().enumerate() {
                o.push_str(if i == 0 {
                    "{\"label\":"
                } else {
                    ",{\"label\":"
                });
                quote(o, &v.label);
                o.push_str(",\"value\":");
                figure(o, v.value);
                let _ = write!(
                    o,
                    ",\"unit\":\"{}\",\"signed\":{}}}",
                    v.unit.word(),
                    v.signed
                );
            }
            o.push_str("]}");
        }
        if self.cards.iter().any(Option::is_some) {
            o.push(']');
        }
        let Some(b) = &self.bars else {
            return;
        };
        o.push_str(",\"bars\":{\"caption\":");
        quote(o, &b.caption);
        let _ = write!(
            o,
            ",\"unit\":\"{}\",\"signed\":{},\"estimate\":{},\"categories\":[",
            b.unit.word(),
            b.signed,
            b.estimate
        );
        for (i, g) in b.categories.iter().enumerate() {
            o.push_str(if i == 0 {
                "{\"label\":"
            } else {
                ",{\"label\":"
            });
            quote(o, &g.label);
            o.push_str(",\"sub\":");
            quote(o, &g.sub);
            o.push_str(",\"value\":");
            figure(o, g.value);
            o.push('}');
        }
        o.push_str("]}");
    }
}

impl Out<'_> {
    /// Puts `card` at `position`, replacing the card or table there; `None`
    /// removes the card there.
    #[track_caller]
    pub fn card(&mut self, position: Position, card: Option<Card>) {
        let what = "out.card";
        let Some(c) = card else {
            self.draw.panels.drop_card(position);
            return;
        };
        count(what, "values", c.values.len(), 12);
        for (i, v) in c.values.iter().enumerate() {
            short(what, format_args!("values[{i}].label"), &v.label, 1, 64);
        }
        if let Some(p) = &c.pill {
            short(what, "pill.text", &p.text, 1, 32);
        }
        short(what, "caption", &c.caption, 0, 128);
        self.draw.tables.drop_at(position);
        self.draw.panels.cards[position as usize] = Some(c);
    }

    /// Shows `panel`, in an indicator of [`Pane::Own`] with no plots; `None`
    /// removes it.
    #[track_caller]
    pub fn bars_panel(&mut self, panel: Option<BarsPanel>) {
        let what = "out.bars_panel";
        if self.pane != Pane::Own {
            panic!(
                "{what}: a bars panel draws in a pane of its own: set `const PANE: Pane = Pane::Own;`"
            );
        }
        if !self.decl.plots.is_empty() {
            panic!("{what}: an indicator with plots cannot draw a bars panel");
        }
        if let Some(b) = &panel {
            count(what, "categories", b.categories.len(), 50);
            for (i, g) in b.categories.iter().enumerate() {
                short(what, format_args!("categories[{i}].label"), &g.label, 1, 32);
                short(what, format_args!("categories[{i}].sub"), &g.sub, 0, 32);
            }
            short(what, "caption", &b.caption, 0, 128);
        }
        self.draw.panels.bars = panel;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::tests::{Script, State, at, drawn, run};
    use crate::rt::CLOSED;
    use crate::rt::tests::{caught, line_of};
    use crate::{Bar, Color, Ctx, Declare, Kind, Out, Pane, Position, TableOpts};
    use alloc::string::ToString;
    use alloc::vec;

    fn net() -> Card {
        Card {
            caption: "Net".into(),
            estimate: true,
            pill: Some(Pill {
                text: "LONG".into(),
                tone: Tone::Positive,
            }),
            values: vec![
                CardValue {
                    label: "Gamma".into(),
                    value: 1234.5,
                    unit: Unit::Usd,
                    signed: true,
                },
                CardValue {
                    label: "Skew".into(),
                    value: crate::NA,
                    unit: Unit::Ratio,
                    signed: false,
                },
            ],
        }
    }

    fn oi() -> BarsPanel {
        BarsPanel {
            caption: "OI".into(),
            unit: Unit::Usd,
            signed: true,
            estimate: false,
            categories: vec![
                BarsCategory {
                    label: "Mar".into(),
                    value: 5.0,
                    sub: "27".into(),
                },
                BarsCategory {
                    label: "Apr".into(),
                    value: crate::NA,
                    sub: String::new(),
                },
            ],
        }
    }

    struct Panels;
    impl Script for Panels {
        const PANE: Pane = Pane::Own;
        fn next(_: &mut State, _: &Bar, ctx: &Ctx<'_>, out: &mut Out<'_>) {
            match ctx.index {
                0 => {
                    out.card(Position::TopRight, Some(net()));
                    out.card(Position::TopLeft, Some(net()));
                    let framed = TableOpts {
                        frame: Some(Color::WHITE),
                        frame_width: 2,
                        border: Some(Color::hex(0x808080)),
                        ..TableOpts::default()
                    };
                    out.table(Position::MiddleCenter, 1, 1, framed);
                }
                1 => {
                    out.bars_panel(Some(oi()));
                    out.card(Position::TopRight, None);
                }
                _ => out.bars_panel(None),
            }
        }
    }

    const PANELS: [&str; 3] = [
        r##"{"lines":[],"labels":[],"boxes":[],"polylines":[],"tables":[{"position":"middle_center","columns":1,"rows":1,"bg":null,"frame":"#ffffff","frame_width":2,"border":"#808080","cells":[]}],"cards":[{"position":"top_left","pill":{"text":"LONG","tone":"positive"},"caption":"Net","estimate":true,"values":[{"label":"Gamma","value":1234.5,"unit":"usd","signed":true},{"label":"Skew","value":null,"unit":"ratio","signed":false}]},{"position":"top_right","pill":{"text":"LONG","tone":"positive"},"caption":"Net","estimate":true,"values":[{"label":"Gamma","value":1234.5,"unit":"usd","signed":true},{"label":"Skew","value":null,"unit":"ratio","signed":false}]}]}"##,
        r##"{"lines":[],"labels":[],"boxes":[],"polylines":[],"tables":[{"position":"middle_center","columns":1,"rows":1,"bg":null,"frame":"#ffffff","frame_width":2,"border":"#808080","cells":[]}],"cards":[{"position":"top_left","pill":{"text":"LONG","tone":"positive"},"caption":"Net","estimate":true,"values":[{"label":"Gamma","value":1234.5,"unit":"usd","signed":true},{"label":"Skew","value":null,"unit":"ratio","signed":false}]}],"bars":{"caption":"OI","unit":"usd","signed":true,"estimate":false,"categories":[{"label":"Mar","sub":"27","value":5.0},{"label":"Apr","sub":"","value":null}]}}"##,
        r##"{"lines":[],"labels":[],"boxes":[],"polylines":[],"tables":[{"position":"middle_center","columns":1,"rows":1,"bg":null,"frame":"#ffffff","frame_width":2,"border":"#808080","cells":[]}],"cards":[{"position":"top_left","pill":{"text":"LONG","tone":"positive"},"caption":"Net","estimate":true,"values":[{"label":"Gamma","value":1234.5,"unit":"usd","signed":true},{"label":"Skew","value":null,"unit":"ratio","signed":false}]}]}"##,
    ];

    #[test]
    fn cards_answer_in_position_order_and_the_bars_panel_after_them() {
        let mut r = run::<Panels>();
        for (k, want) in PANELS.iter().enumerate() {
            let got = drawn(&mut r, &at(1.0, 1.0, 0), CLOSED);
            assert_eq!(got.as_deref(), Some(*want), "step {k}");
        }
    }

    struct Bad;
    impl Script for Bad {
        const PANE: Pane = Pane::Own;
        fn next(_: &mut State, bar: &Bar, _: &Ctx<'_>, out: &mut Out<'_>) {
            let mut c = net();
            let mut b = oi();
            let p = Position::TopLeft;
            match bar.phase {
                1 => {
                    c.values.clear();
                    out.card(p, Some(c)); // no values
                }
                2 => {
                    c.values = vec![c.values[0].clone(); 13];
                    out.card(p, Some(c)); // 13 values
                }
                3 => {
                    c.values[1].label = String::new();
                    out.card(p, Some(c)); // label
                }
                4 => {
                    c.pill = Some(Pill {
                        text: "x".repeat(33),
                        tone: Tone::Neutral,
                    });
                    out.card(p, Some(c)); // pill
                }
                5 => {
                    c.caption = "x".repeat(129);
                    out.card(p, Some(c)); // caption
                }
                6 => {
                    b.categories.clear();
                    out.bars_panel(Some(b)); // no categories
                }
                _ => {
                    b.categories[1].sub = "x".repeat(33);
                    out.bars_panel(Some(b)); // sub
                }
            }
        }
    }

    #[test]
    fn a_bad_card_or_bars_panel_panics_at_the_callers_line() {
        let src = include_str!("panels.rs");
        for (phase, mark, message) in [
            (1, "// no values", "out.card: values holds 1 to 12, not 0"),
            (2, "// 13 values", "out.card: values holds 1 to 12, not 13"),
            (
                3,
                "// label",
                "out.card: values[1].label is 1 to 64 characters, not 0",
            ),
            (
                4,
                "// pill",
                "out.card: pill.text is 1 to 32 characters, not 33",
            ),
            (
                5,
                "// caption",
                "out.card: caption is 0 to 128 characters, not 129",
            ),
            (
                6,
                "// no categories",
                "out.bars_panel: categories holds 1 to 50, not 0",
            ),
            (
                7,
                "// sub",
                "out.bars_panel: categories[1].sub is 0 to 32 characters, not 33",
            ),
        ] {
            let mut r = run::<Bad>();
            let got = caught(|| _ = r.step(&at(1.0, 1.0, phase), CLOSED));
            assert_eq!(got, (message.to_string(), line_of(src, mark)));
        }
    }

    struct Priced;
    impl Script for Priced {
        fn next(_: &mut State, _: &Bar, _: &Ctx<'_>, out: &mut Out<'_>) {
            out.bars_panel(Some(oi())); // priced
        }
    }

    struct Plotted;
    impl Script for Plotted {
        const PANE: Pane = Pane::Own;
        fn declare(d: &mut Declare) {
            d.plot("p", Kind::Line);
        }
        fn next(_: &mut State, _: &Bar, _: &Ctx<'_>, out: &mut Out<'_>) {
            out.bars_panel(None); // plotted
        }
    }

    #[test]
    fn a_bars_panel_needs_a_pane_of_its_own_and_no_plots() {
        let src = include_str!("panels.rs");
        let mut r = run::<Priced>();
        assert_eq!(
            caught(|| _ = r.step(&at(1.0, 1.0, 0), CLOSED)),
            (
                "out.bars_panel: a bars panel draws in a pane of its own: set `const PANE: Pane = Pane::Own;`"
                    .to_string(),
                line_of(src, "// priced")
            )
        );
        let mut r = run::<Plotted>();
        assert_eq!(
            caught(|| _ = r.step(&at(1.0, 1.0, 0), CLOSED)),
            (
                "out.bars_panel: an indicator with plots cannot draw a bars panel".to_string(),
                line_of(src, "// plotted")
            )
        );
    }
}
