// The package's realms `index.ts` is what a sandboxed frame may import, `window.ts` what only the
// window's realm may, `host.ts` the shell's. No name is in two, and nothing `index.ts` reaches pulls in a window module.
import { expect, test } from "bun:test";
import { existsSync, readFileSync, statSync } from "node:fs";
import { dirname, join, relative, resolve, sep } from "node:path";
import type { Commands, FrameCommands, FramePlugin, Page, Plugin, Slots } from "./plugin";

const at = (file: string) => join(import.meta.dir, file);

function exported(entry: string): string[] {
  return [...readFileSync(at(entry), "utf8").matchAll(/^export (?:type )?\{([^}]*)\}/gm)].flatMap((m) =>
    m[1]!
      .split(",")
      .map((name) => name.trim().replace(/^type /, ""))
      .filter(Boolean)
      .map((name) => name.split(" as ").at(-1)!),
  );
}

const IMPORT = /^\s*(?:import|export)\s[^;]*?\sfrom\s*"(\.[^"]*)"|^\s*import\s*"(\.[^"]*)"|\bimport\(\s*"(\.[^"]*)"\s*\)/gm;

function closure(entry: string): Set<string> {
  const seen = new Set<string>();
  const walk = (file: string) => {
    if (seen.has(file)) return;
    seen.add(file);
    if (!/\.tsx?$/.test(file)) return;
    for (const m of readFileSync(file, "utf8").matchAll(IMPORT)) {
      const base = resolve(dirname(file), (m[1] ?? m[2] ?? m[3])!);
      const found = [base, `${base}.ts`, `${base}.tsx`, `${base}/index.ts`].find((path) => existsSync(path) && statSync(path).isFile());
      if (found === undefined) throw new Error(`${relative(import.meta.dir, file)} imports ${base}, which does not resolve`);
      walk(found);
    }
  };
  walk(at(entry));
  return new Set([...seen].map((file) => relative(import.meta.dir, file).split(sep).join("/")));
}

test("index.ts, window.ts and host.ts export pairwise disjoint names", () => {
  const entries = ["index.ts", "window.ts", "host.ts"].map((entry) => [entry, exported(entry)] as const);
  const shared: string[] = [];
  for (const [i, [a, names]] of entries.entries()) {
    for (const [b, others] of entries.slice(i + 1)) for (const name of names) if (others.includes(name)) shared.push(`${name} in ${a} and ${b}`);
  }
  expect(entries.every(([, names]) => names.length > 0)).toBe(true);
  expect(shared).toEqual([]);
});

// The public surface. `index.ts` is the frame contract: a name leaves or changes only as a declared API change, made in this
// list (while the version is 0.x, `docs/reference/compatibility.md`); `window.ts` is Taji's own, and an addition to either is declared here.
const INDEX = [
    "ACCENTS", "ACCENT_KEY", "ACK_MS", "AccountRow", "Alignment", "ArrowRow", "BarFrame", "BarRow", "BarsNode", "BarsQuery", "BookAccount",
    "BookFill", "BookLeg", "BookNode", "BookPlaced", "BookPosition", "BookStop", "BookTotals", "Candidate", "ChainBody", "ChainQuery",
    "ChainRow", "CommandAt", "Commands", "Coverage", "DEFAULT_ZONE", "DIVIDENDS", "DayQuote", "DetailsRow", "DockProps", "Dot", "Draw",
    "Expiry", "Fill", "FrameCommands", "FramePlugin", "FundamentalRow", "Header", "Item", "Items", "LINKS", "Limit", "LimitsNode", "Link",
    "LinkNode", "Login", "MarkNote", "MenuAt", "Node", "ONE_CLICK_TIP", "Page", "Pane", "PaneProps", "Patch", "Plugin", "PnlUnit",
    "PositionRow", "PositionTotals", "Positions", "Product", "QUOTED", "Quote", "Refused", "Row", "RowProduct", "RowsBody", "STAGE_LOADING",
    "SearchRow", "Segment", "Slots", "Stage", "StyleWords", "StyledNode", "StyledRow", "ToolbarProps", "TradingSettings", "Unserved",
    "View", "ViewPatch", "act", "bookAccountOf", "bookPath", "definePlugin", "fieldPatch", "getProduct", "getRows", "invalidate", "items",
    "keep", "keepPane", "keepPaneOwn", "lastSeq", "look", "markNote", "marksNote", "onFrame", "onLook", "onSettings", "paneKey",
    "paneSetting", "pickSymbol", "positionOf", "positionsRefusalOf", "read", "rereadChain", "rereadSearches", "rereadWhere", "rowsBodyOf",
    "rowsFromArrow", "run", "say", "schedule", "searchQuery", "setSymbol", "setView", "setting", "settled", "subscribeBars", "switchDesk",
    "tradingSettings", "unservedWords", "useBars", "useBarsEach", "useBarsPick", "useBook", "useChain", "useChainEach", "useChartBars",
    "useConnection", "useDayQuote", "useDisplayTz", "useNode", "useNodes", "useOverlay", "usePaneShown", "usePickedAccount", "usePositions",
    "useProduct", "useProductEach", "useQuote", "useQuotes", "useRows", "useRowsEach", "useStage", "useStageFailure", "useStyledBars",
    "useTicks", "useTicksEach", "useTradingSettings", "verb", "verbOnLeave", "wallParts", "wallUtc", "wantsWebGL", "whenSeen", "written",
];

const WINDOW = [
    "Answer", "BookStrip", "Draft", "HeldAsk", "LIMITS", "PLACE_BUDGET_MS", "Place", "Post", "Refusal", "Slot", "Stats", "SymbolSearch", "TRADING", "UNPOSTED",
    "Undoable", "approvalPost", "asOneClick", "bookRows", "cancelOrder", "chooseBook", "closePosition", "displayTzPost", "draftPost",
    "flipped", "heldAsk", "heldWhy", "hold", "inflight", "keepTrading", "legTicketDrawn", "linePost", "liveClient", "markDomDraft",
    "markSending", "market", "offered", "oneClickOff", "openLink", "openPane", "openView", "placeDraft", "pressSend", "previewTrading",
    "queryClient", "refuse", "reversePosition", "routeBook", "rowsState", "sayRefused", "send", "sendDraft", "setDisplayTz", "setStage",
    "sideHeld", "stageBook", "stageOrder", "stageState", "stopSending", "trade", "undoChart", "unlockAgain", "useBookAccount",
    "useBookPick", "useRouted", "useSending", "useUndoNote",
];

test("index.ts exports exactly the listed names", () => {
  expect(exported("index.ts").sort()).toEqual(INDEX);
});

test("window.ts exports exactly the window-realm names", () => {
  expect(exported("window.ts").sort()).toEqual(WINDOW);
});

const WINDOW_MODULES = ["trade/float.ts", "trade/sending.ts", "trade/oneclick.ts", "trade/send.ts", "ui/undo.ts", "ui/SymbolSearch.tsx", "ui/refused.ts", "ui/shell.ts", "slot.tsx"];

test("index.ts's relative-import closure reaches no window module", () => {
  const reached = closure("index.ts");
  expect(reached.has("state/store.ts")).toBe(true);
  expect(WINDOW_MODULES.filter((file) => reached.has(file))).toEqual([]);
});

// `@taji/plugin/chart`, a frame's as `index.ts` is: `Chart` and the pure functions a pane hands it.
test("chart/index.tsx exports exactly Chart, treemap, stepped, PlotTokens and Units, and reaches no window module", () => {
  expect(exported("chart/index.tsx").sort()).toEqual(["Chart", "PlotTokens", "Units", "stepped", "treemap"]);
  const reached = closure("chart/index.tsx");
  expect(reached.has("chart/plot.ts")).toBe(true);
  expect(WINDOW_MODULES.filter((file) => reached.has(file))).toEqual([]);
});

test("index.ts and window.ts re-export by name alone: no `export *`, no declaration of their own", () => {
  for (const entry of ["index.ts", "window.ts"]) {
    const source = readFileSync(at(entry), "utf8");
    expect(source.match(/^export\s+(?!(?:type\s+)?\{)/gm)).toBeNull();
  }
});

// The shapes a plugin writes against, pinned by `tsc --noEmit` (the package's type-check): a key added or removed
// breaks the build here, under the same rule as the lists above.
type Same<A, B> = [A] extends [B] ? ([B] extends [A] ? true : false) : false;
true satisfies Same<
  keyof Slots,
  "toolbar.left@1" | "toolbar.center@1" | "toolbar.right@1" | "toolbar.trade@1" | "details.sections@1" | "details.news@1"
>;
true satisfies Same<
  keyof Commands,
  | "chart.showTable@1"
  | "chart.downloadData@1"
  | "chart.openSettings@1"
  | "chart.wantAlert@1"
  | "chart.wantSelected@1"
  | "chart.autoTimeframe@1"
  | "reference.showNews@1"
  | "reference.showFilings@1"
  | "reference.showFinancials@1"
  | "watchlist.openNotes@1"
>;
true satisfies Same<keyof Plugin, "id" | "panes" | "pages" | "fills" | "items" | "commands" | "forms">;
true satisfies Same<keyof FramePlugin, "id" | "panes" | "items">;
true satisfies Same<
  keyof FrameCommands,
  "reference.showNews@1" | "reference.showFilings@1" | "reference.showFinancials@1" | "watchlist.openNotes@1" | "chart.showTable@1" | "chart.openSettings@1"
>;
true satisfies Same<keyof Page, "id" | "label" | "order" | "Icon">;
