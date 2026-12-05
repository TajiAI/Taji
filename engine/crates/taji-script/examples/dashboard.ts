import { indicator, table, ta, type Table } from "@taji/indicators";

// The default cell text, #363a45, is unreadable on a dark chart.
const text = "#d1d4dc";

export default indicator({
  name: "Dashboard",
  pane: "price",
  setup: () => ({ rsi: ta.rsi(14), ema: ta.ema(20), table: null as Table | null }),
  next(bar, s, { ctx }) {
    const rows: [string, number][] = [
      ["RSI 14", s.rsi.next(bar.close)],
      ["EMA 20", s.ema.next(bar.close)],
      ["Close", bar.close],
    ];
    if (!ctx.last) return;
    s.table ??= table.new("top_right", 2, 3, { bg: "#1e222d" });
    for (let r = 0; r < rows.length; r++) {
      s.table.cell(0, r, { text: rows[r][0], color: text });
      s.table.cell(1, r, { text: rows[r][1].toFixed(2), color: text });
    }
  },
});
