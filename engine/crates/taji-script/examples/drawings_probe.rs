use taji::*;

// Each drawing kind by bar index, moved by its fields every bar, those fields plotted; `poly_count` counts the polylines
// still held. The style labels are drawn once at bar 30: on every live bar they would pile up, and no trace reads them.
const LABEL_STYLES: [(LabelStyle, &str); 10] = [
    (LabelStyle::ArrowUp, "arrowup"),
    (LabelStyle::ArrowDown, "arrowdown"),
    (LabelStyle::LabelUp, "label_up"),
    (LabelStyle::LabelDown, "label_down"),
    (LabelStyle::TriangleUp, "triangleup"),
    (LabelStyle::TriangleDown, "triangledown"),
    (LabelStyle::Circle, "circle"),
    (LabelStyle::XCross, "xcross"),
    (LabelStyle::Flag, "flag"),
    (LabelStyle::LabelCenter, "label_center"),
];

#[derive(Clone)]
pub struct DrawingsProbe {
    bar_index: Plot,
    mv_x1: Plot,
    mv_y1: Plot,
    mv_y2: Plot,
    fut_x2: Plot,
    lb_x: Plot,
    lb_y: Plot,
    lb_text_len: Plot,
    lbf_x: Plot,
    bx_top: Plot,
    bx_bottom: Plot,
    bx_left: Plot,
    bx_right: Plot,
    poly_count: Plot,
    closes: Vec<f64>,
    highs: Vec<f64>,
    lows: Vec<f64>,
    // `var`: made on the first bar.
    drawn: Option<[Mark; 5]>,
    polys: Vec<Mark>,
}

impl Indicator for DrawingsProbe {
    const NAME: &'static str = "Drawings probe";
    const PANE: Pane = Pane::Price;
    const CAPS: Caps = Caps {
        max_polylines: 100,
        ..Caps::DEFAULT
    };

    fn new(d: &mut Declare) -> Self {
        d.drawings();
        DrawingsProbe {
            bar_index: d.plot("bar_index", Kind::Line),
            mv_x1: d.plot("mv_x1", Kind::Line),
            mv_y1: d.plot("mv_y1", Kind::Line),
            mv_y2: d.plot("mv_y2", Kind::Line),
            fut_x2: d.plot("fut_x2", Kind::Line),
            lb_x: d.plot("lb_x", Kind::Line),
            lb_y: d.plot("lb_y", Kind::Line),
            lb_text_len: d.plot("lb_text_len", Kind::Line),
            lbf_x: d.plot("lbf_x", Kind::Line),
            bx_top: d.plot("bx_top", Kind::Line),
            bx_bottom: d.plot("bx_bottom", Kind::Line),
            bx_left: d.plot("bx_left", Kind::Line),
            bx_right: d.plot("bx_right", Kind::Line),
            poly_count: d.plot("poly_count", Kind::Line),
            closes: Vec::new(),
            highs: Vec::new(),
            lows: Vec::new(),
            drawn: None,
            polys: Vec::new(),
        }
    }

    fn next(&mut self, bar: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
        let i = ctx.index;
        let x = i as f64;
        self.closes.push(bar.close);
        self.highs.push(bar.high);
        self.lows.push(bar.low);
        if self.closes.len() > 10 {
            self.closes.remove(0);
            self.highs.remove(0);
            self.lows.remove(0);
        }
        let n = self.closes.len();
        let [mv, fut, lb, lbf, bx] = *self.drawn.get_or_insert_with(|| {
            [
                out.line(Line {
                    x1: x,
                    y1: bar.close,
                    x2: x,
                    y2: bar.close,
                    extend: Extend::Right,
                    color: Color::hex(0xff9800),
                    style: LineStyle::ArrowRight,
                    width: 2,
                    ..Line::default()
                }),
                out.line(Line {
                    x1: x,
                    y1: bar.close,
                    x2: x + 10.0,
                    y2: bar.close,
                    color: Color::hex(0xe040fb),
                    width: 2,
                    ..Line::default()
                }),
                out.label(Label {
                    x,
                    y: bar.high,
                    text: "x".into(),
                    style: LabelStyle::LabelDown,
                    ..Label::default()
                }),
                out.label(Label {
                    x: x + 10.0,
                    y: bar.high,
                    text: "future".into(),
                    style: LabelStyle::LabelLeft,
                    ..Label::default()
                }),
                out.boxed(Boxed {
                    left: x,
                    top: bar.high,
                    right: x,
                    bottom: bar.low,
                    extend: Extend::Right,
                    bg: Some(Color::hex(0x089981).with_transp(80.0)),
                    border_color: Some(Color::hex(0x089981)),
                    ..Boxed::default()
                }),
            ]
        });
        // close[5] is the oldest of six held closes.
        let (mv_x1, mv_y1) = (x - 5.0, if i >= 5 { self.closes[n - 6] } else { NA });
        if let Some(l) = out.edit_line(mv) {
            (l.x1, l.y1, l.x2, l.y2) = (mv_x1, mv_y1, x, bar.close);
        }
        if let Some(l) = out.edit_line(fut) {
            (l.x1, l.y1, l.x2, l.y2) = (x, bar.close, x + 10.0, bar.close);
        }
        let text = text::to_string(bar.close, text::Fmt::Shortest, NA);
        let text_len = text.encode_utf16().count();
        if let Some(l) = out.edit_label(lb) {
            (l.x, l.y, l.text) = (x, bar.high, text);
        }
        if let Some(l) = out.edit_label(lbf) {
            (l.x, l.y) = (x + 10.0, bar.high);
        }
        let (mut top, mut bottom) = (NA, NA);
        if n == 10 {
            top = f64::NEG_INFINITY;
            bottom = f64::INFINITY;
            for k in 0..n {
                top = top.max(self.highs[k]);
                bottom = bottom.min(self.lows[k]);
            }
        }
        if let Some(b) = out.edit_boxed(bx) {
            (b.left, b.top, b.right, b.bottom) = (x - 10.0, top, x, bottom);
        }
        if i % 50 == 0 {
            let points = vec![
                Point { x, y: bar.low },
                Point {
                    x: x + 5.0,
                    y: bar.high,
                },
                Point {
                    x: x + 10.0,
                    y: bar.low,
                },
            ];
            self.polys.push(out.polyline(Polyline {
                points,
                line_color: Some(Color::hex(0xffeb3b)),
                ..Polyline::default()
            }));
        }
        self.polys.retain(|p| out.edit_polyline(*p).is_some());
        if i == 30 {
            for (k, (style, word)) in LABEL_STYLES.iter().enumerate() {
                out.label(Label {
                    x: x - 30.0 + (k * 3) as f64,
                    y: bar.low - 2.0,
                    text: (*word).into(),
                    style: *style,
                    size: Size::Normal,
                    ..Label::default()
                });
            }
        }
        out.set(self.bar_index, x);
        out.set(self.mv_x1, mv_x1);
        out.set(self.mv_y1, mv_y1);
        out.set(self.mv_y2, bar.close);
        out.set(self.fut_x2, x + 10.0);
        out.set(self.lb_x, x);
        out.set(self.lb_y, bar.high);
        out.set(self.lb_text_len, text_len as f64);
        out.set(self.lbf_x, x + 10.0);
        out.set(self.bx_top, top);
        out.set(self.bx_bottom, bottom);
        out.set(self.bx_left, x - 10.0);
        out.set(self.bx_right, x);
        out.set(self.poly_count, self.polys.len() as f64);
    }
}

taji::export!(DrawingsProbe);
