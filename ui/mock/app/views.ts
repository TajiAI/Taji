// The kernel's reference views (`plugins/stock/ui/view.fake.ts`) the scenes draw, and made-up answers to what their parts read.
import surface from "../../../engine/crates/taji/tests/fixtures/wire/options-surface.json";
import { EARNINGS, VALUATION } from "../../../plugins/stock/ui/view.fake";
import type { Tree } from "./scenes";

const rows = (list: Record<string, unknown>[]) => ({ rows: list, provider: "yahoo", lapsed: null, lost: 0 });
/** On any words. */
export const VIEW_READS: Tree = {
  "get/statistics": rows([{ symbol: "NVDA", implied_move: "0.0714" }]),
  "get/taji.sessions": rows(Array.from({ length: 48 }, (_, i) => ({ symbol: "NVDA", gap_pct: String((Math.sin(i * 1.7) * 2.4 + Math.cos(i * 0.6)).toFixed(2)) }))),
  "get/mine.dcf": rows(Array.from({ length: 11 }, (_, i) => ({ symbol: "RKLB", fair: String((24 + i * 1.6).toFixed(2)), upside: "18.2" }))),
  "options/surface": surface,
};
export const VIEWS = { earnings: EARNINGS, valuation: VALUATION };
