// The package's realms `index.ts` is what a sandboxed frame may import, `window.ts` what only the
// window's realm may, `host.ts` the shell's; `kit/index.ts` is Taji's parts for a frame. No name is in two, and nothing
// `index.ts` or `kit/index.ts` reaches pulls in a window module.
import { expect, test } from "bun:test";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, relative, resolve, sep } from "node:path";
import { definePlugin, pages, register, type Commands, type FrameCommands, type FramePlugin, type Page, type Plugin, type Slots } from "./plugin";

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

test("index.ts, window.ts, host.ts and kit/index.ts export pairwise disjoint names", () => {
  const entries = ["index.ts", "window.ts", "host.ts", "kit/index.ts"].map((entry) => [entry, exported(entry)] as const);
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
    "ACK_MS", "AccountRow", "Act", "Alignment", "ArrowRow", "Ask", "AwaitingOrder", "AwaitingOrders", "BarFrame", "BarRow", "BarsNode", "BarsQuery",
    "BookAccount", "BookFill", "BookLeg", "BookNode", "BookPlaced", "BookPosition", "BookStop", "BookTotals", "Candidate", "ChainBody",
    "ChainQuery", "ChainRow", "ChevronDown", "CommandAt", "Commands", "Coverage", "DEFAULT_ZONE", "DIVIDENDS", "DayQuote", "DelayedChip", "DetailsRow",
    "DockProps", "Dot", "DownProvider", "DraftVerb", "Draw", "Expiry", "Fill", "FrameCommands", "FramePlugin", "FundamentalRow", "Header", "INDICATIVE", "IconAct",
    "Item", "Items", "LINKS", "Late", "Limit", "LimitsNode", "Link", "LinkNode", "Login", "Logo", "MarkNote", "MenuAt", "Node", "ONE_CLICK_TIP",
    "Page", "Pane", "PaneProps", "PaneSource", "Patch", "Plugin", "PnlUnit", "PositionRow", "PositionTotals", "Positions", "Product", "QUOTED", "Quote",
    "RefreshCw", "Refused", "Row", "RowProduct", "RowsBody", "STAGE_LOADING", "SearchRow", "Segment", "Slots", "SourceMark", "SourceRefused", "Stage", "StyleWords",
    "StyledNode", "StyledRow", "TAJI", "TickWords", "Ticks", "ToolbarProps", "TradingSettings", "Unserved", "Updown", "Versions", "View", "ViewPatch", "act",
    "asOfIn", "ask", "bookAccountOf", "bookPath", "classOf", "clockIn", "compactNumber", "decimalNumber", "definePlugin", "detailsOf", "draft", "fieldPatch",
    "getProduct", "getRows", "invalidate", "itemOf", "items", "keep", "keepPane", "keepPaneOwn", "lastSeq", "late", "latestRow", "markNote", "marksNote",
    "mention", "onFrame", "onSettings", "paneKey", "paneSetting", "pickSymbol", "positionOf", "positionsRefusalOf",
    "providerName", "read", "refusalLine", "rereadChain", "rereadSearches", "rereadWhere", "rowKeys", "rowsBodyOf", "rowsFromArrow", "run", "runsBefore", "say", "sayRefused",
    "schedule", "searchQuery", "seatAt", "seatSaid", "setChartSymbol", "setPaneProps", "setSymbol", "setView", "setting", "settled", "subscribeBars", "switchDesk", "textOf",
    "trackTerms", "tradingSettings", "unservedWords", "useBars", "useBarsEach", "useBarsPick", "useBook", "useChain", "useChainEach", "useChartBars",
    "useConnection", "useDayQuote", "useDetails", "useDisplayTz", "useNode", "useNodes", "useOverlay", "usePaneShown", "usePaneState", "usePickedAccount", "usePin", "usePinnedNode", "usePositions",
    "useProduct", "useProductEach", "useQuote", "useQuotes", "useRows", "useRowsEach", "useScrollRegion", "useStage", "useStageFailure",
    "useStyledBars", "useTape", "useTicks", "useTicksEach", "useTradingSettings", "verb", "verbOnLeave", "wallParts", "wallUtc", "wantsWebGL",
    "whenSeen", "written",
];

const WINDOW = [
    "Answer", "BookStrip", "Draft", "Halt", "HeldAsk", "LIMITS", "PLACE_BUDGET_MS", "Place", "Post", "Refusal", "Slot", "Stats", "SymbolSearch", "TRADING", "Track", "TrackChip", "UNPOSTED",
    "Undoable", "approvalPost", "asOneClick", "bookRows", "cancelOrder", "chooseBook", "closePosition", "displayTzPost", "draftPost",
    "flipped", "heldAsk", "heldWhy", "hold", "inflight", "keepTrading", "kernelNow", "legTicketDrawn", "linePost", "liveClient", "markDomDraft",
    "markSending", "market", "offered", "oneClickOff", "openLink", "openPane", "openView", "placeDraft", "pressSend", "previewTrading",
    "queryClient", "refuse", "resumeTrading", "reversePosition", "routeBook", "rowsState", "sayLine", "sayNote", "send", "sendDraft", "setDisplayTz", "setStage",
    "sideHeld", "stageBook", "stageOrder", "stageState", "stopSending", "trackKey", "trade", "undoChart", "unlockAgain", "useBookAccount",
    "useBookPick", "useHalted", "useRouted", "useSending", "useUndoNote",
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

// `@taji/plugin/kit`, a frame's as `index.ts` is: the kit's parts, the view and trading parts, Base UI namespaces and icons.
const KIT = [
    "ArrowDown", "ArrowUp", "AskAgent", "Atm", "Binding", "Calendar", "Camera", "Candles", "Card", "CardProps", "Check", "ChevronLeft", "ChevronRight", "Choice",
    "CircleHelp", "Column", "Columns", "Dialog", "Do", "DraftNode", "DraftOrder", "Dropdown", "Each", "Eye", "EyeOff", "Figure", "Float", "Format",
    "Grid", "GridProps", "Histogram", "Info", "KernelInstrument", "LevelTable", "Levels", "Lines", "Listing", "Live", "Maximize2", "Menu", "Meta",
    "Minus", "NOT_YET", "Net", "NumberInput", "NumberInputProps", "Option", "Payoff", "Pencil", "Plus", "Popover", "Profile", "RotateCcw", "Said",
    "SaidValue", "Section", "SectionProps", "Segmented", "SegmentedOption", "Settings", "Show", "Slider", "SliderProps", "SlidersHorizontal", "Smile",
    "Sort", "Source", "SpreadLeg", "Stack", "StackProps", "Stat", "StatProps", "SurfaceAnswer", "Switch", "SymbolInput", "TabBar", "TabItem", "Table", "Tabs",
    "TakeawayRow", "TakeawayRowProps", "Tick", "Tone", "Trash2", "VolumeRow", "Words", "X", "axisTicks", "enter", "occOption", "percent", "printed", "runs",
    "sortLine", "spell", "surfacePath", "useSaid", "useScoped",
];

test("kit/index.ts exports exactly the listed names, carries the sheet and reaches no window module", () => {
  expect(exported("kit/index.ts").sort()).toEqual(KIT);
  expect(readFileSync(at("kit/index.ts"), "utf8")).toMatch(/^import "@taji\/kit\/chart\/sheet\.css";$/m);
  const reached = closure("kit/index.ts");
  expect(WINDOW_MODULES.filter((file) => reached.has(file))).toEqual([]);
});

// A name `made/next/pane` leaves out is one no later release is held to.
test("the next pane imports every name a written pane may", () => {
  const ui = at("../../engine/crates/taji/tests/fixtures/made/next/pane/ui");
  const text = readdirSync(ui).map((file) => readFileSync(join(ui, file), "utf8")).join("\n");
  for (const [name, entry] of [["plugin", "@taji/plugin"], ["kit", "@taji/plugin/kit"], ["chart", "@taji/plugin/chart"]]) {
    const may = [...readFileSync(at(`pane/${name}.d.ts`), "utf8").matchAll(/^export (?:type|function|const|class) (\w+)/gm)].map((m) => m[1]!);
    const imported = [...text.matchAll(/^import (?:type )?\{([^}]*)\} from "([^"]+)"/gm)].filter((m) => m[2] === entry).flatMap((m) => m[1]!.split(",").map((one) => one.trim()));
    expect(may.length).toBeGreaterThan(0);
    expect([entry, may.filter((one) => !imported.includes(one))]).toEqual([entry, []]);
  }
});

test("index.ts, window.ts and kit/index.ts re-export by name alone: no `export *`, no declaration of their own", () => {
  for (const entry of ["index.ts", "window.ts", "kit/index.ts"]) {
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
true satisfies Same<keyof Plugin, "id" | "panes" | "pages" | "fills" | "items" | "commands">;
true satisfies Same<keyof FramePlugin, "id" | "panes" | "items">;
true satisfies Same<
  keyof FrameCommands,
  "reference.showNews@1" | "reference.showFilings@1" | "reference.showFinancials@1" | "watchlist.openNotes@1" | "chart.showTable@1" | "chart.openSettings@1"
>;
true satisfies Same<keyof Page, "id" | "label" | "order" | "Icon" | "pane">;

test("no_compiled_in_plugin_adds_a_page_or_form", () => {
  const Body = () => null;
  register([{ id: "built-page", pages: [{ id: "built_page", label: "Built", order: 1, pane: "built-page.pane" }] }]);
  expect(pages().map((page) => page.id)).not.toContain("built_page");
  // @ts-expect-error A form comes from an installed plugin's frame alone.
  definePlugin({ id: "built-form", forms: [{ word: "built_form", Body }] });
});
