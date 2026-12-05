import { box, color, indicator, label, line, series, plot, polyline, type Box, type Label, type Line, type Polyline } from "@taji/indicators";

// Each drawing kind by bar index, moved through its setters every bar, its
// getters plotted; `poly_count` counts the polylines still held. The style labels, drawn
// on `barstate.islast`, are drawn once at bar 30 instead: on every live bar they would pile up, and no trace reads them.
const LABEL_STYLES = ["arrowup", "arrowdown", "label_up", "label_down", "triangleup", "triangledown", "circle", "xcross", "flag", "label_center"] as const;

export default indicator({
  name: "Drawings probe",
  pane: "price",
  max_polylines: 100,
  plots: {
    bar_index: plot.line(),
    mv_x1: plot.line(),
    mv_y1: plot.line(),
    mv_y2: plot.line(),
    fut_x2: plot.line(),
    lb_x: plot.line(),
    lb_y: plot.line(),
    lb_text_len: plot.line(),
    lbf_x: plot.line(),
    bx_top: plot.line(),
    bx_bottom: plot.line(),
    bx_left: plot.line(),
    bx_right: plot.line(),
    poly_count: plot.line(),
  },
  setup: () => ({
    closes: [] as number[],
    highs: [] as number[],
    lows: [] as number[],
    mv: null as Line | null,
    fut: null as Line | null,
    lb: null as Label | null,
    lbf: null as Label | null,
    bx: null as Box | null,
    polys: [] as Polyline[],
  }),
  next(bar, s, { ctx }) {
    const i = ctx.index;
    s.closes.push(bar.close);
    s.highs.push(bar.high);
    s.lows.push(bar.low);
    if (s.closes.length > 10) {
      s.closes.shift();
      s.highs.shift();
      s.lows.shift();
    }
    const n = s.closes.length;
    // `var`: made on the first bar.
    if (i === 0) {
      s.mv = line.new({ x1: i, y1: bar.close, x2: i, y2: bar.close, extend: "right", color: "#ff9800", style: "arrow_right", width: 2 });
      s.fut = line.new({ x1: i, y1: bar.close, x2: i + 10, y2: bar.close, color: "#e040fb", width: 2 });
      s.lb = label.new({ x: i, y: bar.high, text: "x", style: "label_down" });
      s.lbf = label.new({ x: i + 10, y: bar.high, text: "future", style: "label_left" });
      s.bx = box.new({ left: i, top: bar.high, right: i, bottom: bar.low, extend: "right", bg: color.new("#089981", 80), border_color: "#089981" });
    }
    const [mv, fut, lb, lbf, bx] = [s.mv!, s.fut!, s.lb!, s.lbf!, s.bx!];
    // close[5] is the oldest of six held closes.
    mv.set({ x1: i - 5, y1: i >= 5 ? s.closes[n - 6] : NaN });
    mv.set({ x2: i, y2: bar.close });
    fut.set({ x1: i, y1: bar.close });
    fut.set({ x2: i + 10, y2: bar.close });
    lb.set({ x: i, y: bar.high });
    lb.set({ text: series.tostring(bar.close) });
    lbf.set({ x: i + 10, y: bar.high });
    const full = n === 10;
    bx.set({ left: i - 10, top: full ? Math.max(...s.highs) : NaN });
    bx.set({ right: i, bottom: full ? Math.min(...s.lows) : NaN });
    if (i % 50 === 0) {
      s.polys.push(polyline.new({ points: [{ x: i, y: bar.low }, { x: i + 5, y: bar.high }, { x: i + 10, y: bar.low }], line_color: "#ffeb3b" }));
    }
    s.polys = s.polys.filter((p) => p.get() !== null);
    if (i === 30) {
      LABEL_STYLES.forEach((style, k) => label.new({ x: i - 30 + k * 3, y: bar.low - 2, text: style, style, size: "normal" }));
    }
    const [m, f, l, lf, b] = [mv.get()!, fut.get()!, lb.get()!, lbf.get()!, bx.get()!];
    return {
      bar_index: i,
      mv_x1: m.x1,
      mv_y1: m.y1,
      mv_y2: m.y2,
      fut_x2: f.x2,
      lb_x: l.x,
      lb_y: l.y,
      lb_text_len: l.text.length,
      lbf_x: lf.x,
      bx_top: b.top,
      bx_bottom: b.bottom,
      bx_left: b.left,
      bx_right: b.right,
      poly_count: s.polys.length,
    };
  },
});
