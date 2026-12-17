// SPY's option statistics as the kernel serves them: `get/statistics` unranged, the newest row per stat in
// `data-statistics.json`'s columns, each off the best-ranked linked provider holding it and naming it, a derived row
// `computed: ["price"]`; `data/coverage`'s served `fills.statistics`, a
// scene setting only which providers are linked, and the `statistics` catalog row's readiness off them; a year of daily bars with the IV rank and put/call indicators' lower
// panes. The four indicators' catalog rows, readiness included, are `catalog.json`'s as served.
import type { Row } from "@taji/plugin";
import type { Indicator, Meta } from "../../../plugins/chart/ui/marks";
import type { StatRead } from "../../../plugins/options/ui/strip";

type Tree = Record<string, unknown>;
type CoverageRow = { provider: string; class: string; linked: boolean; fills: Record<string, string[] | undefined> };
type Coverage = { data: CoverageRow[] };

/** `base` with each equity and index provider that states statistics (its served `fills.statistics`) linked only where `linked` names it. */
export function statsCoverage<C extends Coverage>(base: C, linked: string[]): C {
  return {
    ...base,
    data: base.data.map((row) => ((row.class !== "equity" && row.class !== "index") || !row.fills.statistics?.length ? row : { ...row, linked: linked.includes(row.provider) })),
  };
}

/** 10:42 ET on the scenes' day, in nanoseconds. */
const STAMP = Date.UTC(2026, 8, 30, 14, 42) * 1e6;
/** SPY's figures at 10:42: IV 15% (rank 25 and percentile 40 over its daily IV), HV 12%. */
const FIGURES: Record<string, string> = {
  iv: "0.15",
  iv_rank: "25",
  iv_percentile: "40",
  hv: "0.12",
  call_volume: "3000000",
  put_volume: "4000000",
  put_call_volume: "1.33",
  call_oi: "8000000",
  put_oi: "12000000",
  put_call_oi: "1.5",
};
/** What the kernel derives off one provider's own figures (`derived.rs`): a rank and percentile from its daily IV, a ratio from its two sides. */
const DERIVED = ["iv_rank", "iv_percentile", "put_call_volume", "put_call_oi"];
/** The stats each provider's answer holds: its served `fills.statistics` among the strip's, and what the kernel derives from them. */
const ANSWERS: Record<string, string[]> = {
  ibkr: ["iv", "iv_rank", "iv_percentile", "hv", "call_volume", "put_volume", "put_call_volume", "call_oi", "put_oi", "put_call_oi"],
  massive: ["call_oi", "put_oi", "put_call_oi"],
  alpaca: ["call_volume", "put_volume", "put_call_volume"],
};

/** SPY's contracts' IV beside the strip's 15%: about 15% at the money, puts' skew rising below it, a little more term. */
export const SPY_SMILE = (m: number, t: number) => 0.15 - 0.9 * m + 2.5 * m * m + 0.01 * Math.sqrt(t);

/** `get/statistics?symbols=equity:SPY` off `providers` in walk order, each stat the first's holding it, as the window
 *  decodes its Arrow. */
export function statsAnswer(providers: string[]): StatRead & { lapsed: null; lost: number } {
  const by = new Map<string, string>();
  for (const provider of providers) for (const stat of ANSWERS[provider]!) if (!by.has(stat)) by.set(stat, provider);
  const rows = [...by].map(([stat, provider]) => ({
    symbol: "SPY",
    ts_event: STAMP,
    ts_init: STAMP,
    ts_ref: null,
    stat,
    price: FIGURES[stat]!,
    quantity: null,
    update_action: "new",
    computed: DERIVED.includes(stat) ? ["price"] : [],
    provider,
  }));
  return { rows, lapsed: null, lost: 0 };
}

/** The linked providers of each strip scene, in walk order: IBKR, every figure served; Alpaca and IBKR, Alpaca's
 *  volumes and IBKR's IV and open interest; Massive, open interest alone; none. */
const LINKED = { ready: ["ibkr"], mixed: ["alpaca", "ibkr"], partial: ["massive"], none: [] };

const NAMES: Record<string, string> = { alpaca: "Alpaca", databento: "Databento", ibkr: "Interactive Brokers", massive: "Massive", "robinhood-web": "Robinhood Web", tradestation: "TradeStation" };
const list = (ids: string[], last: string) => ids.map((id) => NAMES[id]!).reduce((so, one, at) => (at === 0 ? one : at === ids.length - 1 ? `${so} ${last} ${one}` : `${so}, ${one}`), "");
/** `head` and at most two names, the rest counted, as the kernel's `words::few`. */
const few = (head: string, ids: string[]) => {
  const names = ids.map((id) => NAMES[id]!);
  return names.length === 0 ? head : `${head} · ${names.slice(0, 2).join(", ")}${names.length > 2 ? ` +${names.length - 2}` : ""}`;
};

/** `catalog/product/statistics`: its readiness on each class `covered`'s providers state statistics on, as the kernel words it (`plugin/readiness.rs`). */
export function statsRow(covered: Coverage): Tree {
  const readiness = ["equity", "index"].map((cls) => {
    const on = covered.data.filter((row) => row.class === cls && row.fills.statistics?.length);
    const ids = (linked: boolean) => on.filter((row) => row.linked === linked).map((row) => row.provider).sort();
    const [asked, would] = [ids(true), ids(false)];
    const words = cls === "equity" ? "equities" : "indexes";
    if (asked.length > 0) return { class: cls, missing: [], sentence: `Ready: option statistics from ${list(asked, "or")}`, short: few("Ready", asked) };
    return { class: cls, missing: [{ product: "statistics", providers: would, span: "now" }], sentence: `Needs option statistics on ${words}: link ${list(would, "or")}`, short: few("Needs a source", would) };
  });
  return { id: "statistics", kind: "product", title: "Option statistics", about: "Open interest, settlement prices and other figures an exchange publishes.", origin: "taji", needs: [], schema: null, columns: null, readiness };
}

/** The strip's scene `state` over `tree` (the SPY chain under its chart) and `base` coverage. */
export function statsStrip(tree: Tree, base: Coverage, state: keyof typeof LINKED): Tree {
  const linked = LINKED[state];
  const data = statsCoverage(base, linked);
  const covered = { ...tree, "data/coverage": data, "catalog/product/statistics": statsRow(data) };
  return linked.length === 0 ? covered : { ...covered, "get/statistics": statsAnswer(linked) };
}

// A year of SPY sessions, the IV and put/call history beside them.

/** A seeded random in [0, 1). */
function seeded(seed: number) {
  let at = seed;
  return () => ((at = (at * 1_664_525 + 1_013_904_223) % 4_294_967_296) / 4_294_967_296);
}
/** `n` weekday UTC midnights ending at `last`'s. */
function sessions(n: number, last: number): number[] {
  const days: number[] = [];
  for (let t = last - (last % 86_400); days.length < n; t -= 86_400) if (![0, 6].includes(new Date(t * 1000).getUTCDay())) days.push(t);
  return days.reverse();
}
const round = (n: number, digits: number) => Number(n.toFixed(digits));

/** 504 sessions to the scenes' day: SPY's bars, its 30-day IV leaning against its moves, and the day's put/call volume. */
function history(now: number) {
  const random = seeded(20_260_930);
  const gauss = () => Math.sqrt(-2 * Math.log(1 - random())) * Math.cos(2 * Math.PI * random());
  let close = 452;
  let iv = 0.16;
  let tilt = 0;
  return sessions(504, now).map((t) => {
    const move = 0.0004 + 0.0085 * gauss();
    const open = close * (1 + 0.002 * gauss());
    close *= 1 + move;
    iv = Math.max(0.095, iv + 0.08 * (0.15 - iv) - 1.1 * move * iv * 3 + 0.006 * gauss());
    const reach = close * (0.003 + 0.004 * random());
    const row: Row = { t, o: round(open, 2), h: round(Math.max(open, close) + reach, 2), l: round(Math.min(open, close) - reach, 2), c: round(close, 2), v: Math.round(48e6 + 30e6 * random()) };
    // Puts lean with a fall and the lean fades over days.
    tilt = 0.75 * tilt - 9 * move + 0.05 * gauss();
    return { row, iv, putCall: round(Math.max(0.7, 1.18 + tilt), 2) };
  });
}

/** The last 252 of the 504 sessions: the bars, each session's IV rank over the 252 before it (the last the strip's 25),
 *  its put/call volume. */
export function statsHistory(now: number) {
  const days = history(now);
  const year = days.slice(252);
  const rank = year.map((_, i) => {
    const window = days.slice(i + 1, i + 253).map((one) => one.iv);
    const [low, high] = [Math.min(...window), Math.max(...window)];
    return round(((window.at(-1)! - low) / (high - low)) * 100, 2);
  });
  rank[rank.length - 1] = 25;
  return { rows: year.map((one) => one.row), rank, putCall: year.map((one) => one.putCall) };
}

const SHOWN: Meta["show"] = { values: true, inputs: true, scale_labels: true, lines: true, boxes: true, labels: true, tables: true, interval: true };
const IV_RANK_ID = "0199a1b2-0000-7000-8000-000000000b01";
const PUT_CALL_ID = "0199a1b2-0000-7000-8000-000000000b02";
/** One lower pane's output as the kernel streams it: its look, `legend` the words after its name, `provider` who served its reads. */
function pane(id: string, definition: string, name: string, legend: Meta["legend"], provider: string[], color: string, v: number[], precision: number): Indicator {
  const meta: Meta = { name, definition, legend, levels: [], fills: [], show: SHOWN, precision, provider };
  return { id, name: definition, pane: "subplot", color: null, kind: "line", style: "line", meta, plot: { title: name, color, offset: 0, width: 2, visible: true }, v };
}

/** IV rank off IBKR and put/call volume off Alpaca under `chart`'s bars: their outputs and binding nodes. */
export function statsPanes(chart: string, history: ReturnType<typeof statsHistory>): { indicators: Indicator[]; nodes: Tree } {
  const indicators = [
    pane(IV_RANK_ID, "iv_rank", "IV rank", [], ["ibkr"], "#2962FF", history.rank, 2),
    pane(PUT_CALL_ID, "put_call", "Put/call ratio", [{ text: "Volume", key: "basis" }], ["alpaca"], "#FF9800", history.putCall, 2),
  ];
  const nodes = Object.fromEntries(
    indicators.map((one) => [`${chart}/indicators/${one.id}`, { id: one.id, node: `${chart}/indicators/${one.id}`, definition: { id: one.meta!.definition, params: {}, source: one.meta!.name, pane: "subplot" }, series: [] }]),
  );
  return { indicators, nodes };
}

