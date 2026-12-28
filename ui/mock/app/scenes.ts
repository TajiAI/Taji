// The app's scenes: each a tree of wire nodes keyed by path, the kernel's own
// fixtures patched to the values a blind check is keyed to. The fake kernel
// answers `/read/<path>` from the longest key that prefixes the path.
import { defaultMessage, type Kind, type Watch } from "@taji/kit/chart/alerts";
import { textOf } from "@taji/kit/state/item";
import { defaultLevels, type DrawingTool } from "../../../plugins/chart/ui/drawings";
import { fitted, ratioOf } from "../../../plugins/chart/ui/scale";
import { DEFAULT_SPACING, RIGHT_PAD } from "../../../plugins/chart/ui/timescale";
import { EQUITY, type Spec, type WireSpec } from "@taji/kit/chart/instrument";
import { itemizeTree, itemized, tradesAs } from "./items";
import type { Fill, Glyph, Indicator, Meta, Plot, PlotStyle, ScriptBars, ScriptCard, ScriptTable } from "../../../plugins/chart/ui/marks";
import type { Row, BarsNode, Candidate, Draw, Limit, Login, AccountRow, LinkNode, Plugin } from "@taji/plugin";
import type { StackPane } from "@taji/kit/chart/view";
import type { Dir, LayoutNode, Node, PaneKind } from "@taji/kit/shell/layout";
import type { DeskRow } from "@taji/kit/shell/layout";
import WIRE_CATALOG from "../../../engine/crates/taji/tests/fixtures/wire/catalog.json";
import type { CatalogRow } from "../../../plugins/chart/ui/Catalog";
import type { DraftNode, Preview, TicketNode, TicketRead } from "@taji/kit/trade/ticket";
import type { StoredTable } from "@taji/kit/state/study";
import type { Verdict } from "@taji/kit/ui/Badge";
import type { Page } from "playwright-core";
import type { components } from "@taji/wire";
import wireCoverage from "../../../engine/crates/taji/tests/fixtures/wire/data-coverage.json";
import datasets from "../../../engine/crates/taji/tests/fixtures/wire/data-datasets.json";
import panels from "../../../engine/crates/taji/tests/fixtures/wire/data-panels.json";
import pluginRows from "../../../engine/crates/taji/tests/fixtures/wire/plugins.json";
import panelsMassive from "../../../engine/crates/taji/tests/fixtures/wire/data-panels-massive.json";
import desk from "../../../engine/crates/taji/tests/fixtures/wire/desk.json";
import deskStudy from "../../../engine/crates/taji/tests/fixtures/wire/desk-study.json";
import watchlist from "../../../engine/crates/taji/tests/fixtures/wire/desk-watchlist.json";
import unlocked from "../../../engine/crates/taji/tests/fixtures/wire/link-unlocked.json";
import linkForms from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import capability from "../../../engine/crates/taji/tests/fixtures/wire/trading-capability.json";
import optionsPresets from "../../../engine/crates/taji/tests/fixtures/wire/options-presets.json";
import { CLASSES, type CoverageNode, type RecordingsNode } from "../../src/connections/model";
import type { ChannelRow } from "../../src/connections/Channels";
import type { RemoteDevice, RemoteNode } from "../../src/connections/Remote";
import type { Flow, FlowAt, FlowStep, FlowsNode } from "../../src/link/flows";
import type { Coverage } from "../../src/data/model";
import type { Ended, Role, Status } from "../../src/agent/voiceState";
import type { CardOrder } from "../../src/agent/transcript";
import type { Freshness } from "@taji/kit/connections/fresh";
import { COVERAGE, FRESHNESS } from "../fixtures";
import { clockOf, fold, GLOBEX, RTH, type Hours } from "./fold";
import { barsPath, chainPath, earningsAnswer, economicAnswer, plain, type DayJson, type Quarter } from "@taji/plugin/test/data";
import { optionsChain, optionsSurface, optionsFinder, TAKEAWAY_UNSET } from "./kernel";
import { priced, shares } from "./ticket";
import { filing, FILINGS, filingScenes, type Kit } from "./filings";
import { holdingsScenes } from "./holdings";
import { ownershipScenes } from "./ownership";
import { secDepthScenes } from "./secdepth";
import { APPS_OFFERS, APPS_ROWS, APPS_STATES, featureSheet, OFFERS, PLUGIN_ROWS, pluginScenes, writtenRow } from "./plugins";
import { featureCatalog, featureRows, SSGA_OFF_READINESS } from "./readiness";
import { SPY_SMILE, statsHistory, statsPanes, statsStrip } from "./optstats";
import { heatBars, heatDepth, heatPrints, HEAT_PLUGIN, type HeatSpec } from "./heat";
import { layerDecl, pluginRow, stubPlugin } from "./manifests";
import { siteScenes } from "./site";
import type { FilmState } from "./site/film/state";
import { siteLevelsScenes } from "./siteLevels";
import { siteEdgeScenes } from "./siteEdge";
import { siteTrade } from "./siteTrade";
import { CARD as GEX_CARD, EXPIRY_NET, LEVELS as GEX_LEVELS, NET_SERIES, PRODUCTS as GEX_PRODUCTS, ROWS as GEX_ROWS } from "./gexdata";
import { AAPL_BALANCE, AAPL_CASH_FLOW, XOM_QUARTERLY_INCOME } from "./statements";
import type { ShaderModule } from "@taji/plugin/layer";
import PROFILE_WGSL from "../../../plugins/taji-gex/ui/profile.wgsl?raw";
import HEAVY_WGSL from "../../walk/frame/outsider/ui/heavy.wgsl?raw";
import { ABOVE, STATED, UNDER } from "../../../plugins/stock/ui/card.fake";

/** The fixture's link rows, their `state` read as the word it is. */
const ROWS = root.link.accounts as (AccountRow & { arm: string })[];
export type Tree = Record<string, unknown>;
/** `replies` answers a verb by path, else `{}`; `held` are verbs never answered (a sign-in waiting on the browser); `book` is the page's own pick of account (`chooseBook`), which no node holds; `tab` a `tab` role (by exact name, else a name holding it) selected, left so if it is; `hover` a selector the pointer then rests on; `type` text it fills; `press` the buttons or links (or radios, by exact name, which win over a button holding the name) it then clicks; `move` the pointer moved to a page point, then `click` a click at a page point, then `drag` a held drag, in order (a name matches as a substring); `key` a chord pressed last. */
export type Scene = {
  /** The chart layers this scene shows switched off on purpose (reach fails any other a chart turns off). */
  off?: string[];
  id: string;
  title: string;
  url: string;
  tree: Tree;
  /** A packaged plugin's `plugin.tsx`, registered before the app boots and drawn in the window rather than its frame so a gate reads its pane's own elements. */
  plugin?: () => Promise<{ default: Plugin }>;
  /** The dry `desks/new`'s plan, as the kernel plans it off the `link` node now: a desk's requirements sheet. */
  plan?: (link: unknown) => unknown;
  /** The Agent's own window is bridged (`window.taji.agent`): Pop out shows, and `taji.agent` `"window"` holds. */
  popout?: true;
  replies?: Tree;
  /** Verbs answered with this status and body: `positions/AMD261218C00100000/close` 409 `venue closed`; `after` ms late, so what the
   *  page does on its own before the answer (an optimistic patch rendered) never races it. */
  answers?: Record<string, { status: number; body: unknown; after?: number }>;
  /** Reads refused by path, whatever the query (`get/depth` answered 501 `not_served`), or by path and query (`get/chains?symbols=…&expiry=…`). */
  unread?: Record<string, { status: number; body: unknown }>;
  /** Reads answered late, ms: every `GET /`, `/read/*`, `/get/*` (a socket `get` too) and `/held`, or by path as `unread` keys it,
   *  each key a prefix (`desk/`) or a `/regex/` (a parent answered, its child stalled), the longest stall that matches; a `get/`
   *  read matches on its whole ask too (`get/chains?symbols=…&expiry=…`). `Infinity` holds a read until the page aborts it.
   *  `?stall=` sets it (kernel.ts `stallOfQuery`). */
  stall?: number | Record<string, number>;
  /** Reads refused 500 `io` (kernel.ts `REFUSED`), after any stall: `true` every read `stall` covers, else those whose path the
   *  regex source matches. `?refuse=` sets it (kernel.ts `refuseOfQuery`). */
  refuse?: true | string;
  held?: string[];
  /** A browser tab: no `window.taji.sheet` or `frames`, so a link form draws its note in the pane and an installed plugin's
   *  window half says where it runs. */
  browser?: true;
  /** The window's view never opens (`ui/sheet` refused): each open closes at once, as `window/src/sheet.ts`'s failed open. */
  noView?: true;
  /** A `draft/stage` or `draft/edit` post seats the draft and ticket it leaves in the tree under a new `rev`, as the kernel does; a `draft/place` naming the ticket's `rev` on a draft that `replaces` a working order removes that order and clears both, and one naming another is the kernel's refusal. */
  seat?: true;
  /** With `seat`, an option's or a spread's stage and edit are priced off the scene's chain rows, and `draft/clear` clears (`legs.ts`). */
  legs?: true;
  /** Quotes streams that fall behind: each symbol's stream first frames this stale day over the scene's, then
   *  `lagged`; the window's reread (`get` on the socket) answers the scene's day. */
  lagged?: Record<string, Partial<DayJson>>;
  /** Quotes streams that are not live, by symbol: the frame the stream gets in place of rows, the kernel's refusal
   *  (`{type: "error", status, error}`) or `status` (`provider: "failed"`, `liveness: "disconnected"`); the window's seed
   *  `get` still answers the scene's day. */
  quoteOff?: Record<string, Record<string, unknown>>;
  /** Quotes and trades streams the kernel says are delayed, by symbol: a `status` `liveness: "delayed"` with this
   *  provider and `delay_s`, a quotes stream's after the scene's day. */
  quoteLate?: Record<string, { provider: string; delay_s: number }>;
  book?: string;
  /** `read/agent`'s `hands`, which the wire fixture does not hold yet: the kernel answers them over the scene's `agent`. */
  hands?: NonNullable<Flow["hand"]>[];
  tab?: string;
  press?: string[];
  hover?: string;
  /** The element at `selector` scrolled `left` px across and `top` px down (past its end, to its end), after `press`. */
  scroll?: { selector: string; left?: number; top?: number };
  /** Text filled into the field at `selector`, after `hover` and before `press`. */
  type?: { selector: string; text: string };
  /** Text filled into the field at `selector` after `click`, before `after`; `key` then pressed, a field's commit as it is left. */
  enter?: { selector: string; text: string; key?: string };
  /** A press at the first target dragged to the second (from a selector's centre, by the second's x and y; a selector
   *  its centre) and held there, after `press`. */
  drag?: [Target, [number, number] | AtPrice | string];
  /** The drag released where it ends. */
  drop?: true;
  /** The pointer moved to a page point after `press`, before `click`: the crosshair follows it. */
  move?: [number, number];
  /** A click at a page point, or on the element a selector names, after `press` and before `drag`. */
  click?: { at: [number, number] | string; button?: "left" | "right" };
  /** Buttons (or a `<summary>`) pressed after `click`, as `press` names them. */
  after?: string[];
  /** A double-click on the element at `selector`, before `press`. */
  dblclick?: string;
  /** Keys pressed last, in order. */
  key?: string | string[];
  /** The kernel's `ui/settings` before the app boots (the search's recents, the kept intervals). */
  settings?: Record<string, unknown>;
  /** Custom properties set on the root before the app boots: a token's value under test. */
  css?: Record<string, string>;
  /** `/ws/live` frames sent once the page has drawn, each after writing its `set` nodes into the tree. */
  frames?: { event: "changed" | "failed"; path: string; err?: string; set?: Tree }[];
  /** A phone's browser, an iPhone's user agent: its own page (no nonce), opened on `path` and the QR's `pair` fragment;
   *  `old` below the passkey floor (no `PublicKeyCredential.parseCreationOptionsFromJSON`); `booted` the app as a paired
   *  phone has it; `offline` the sidecar's offline page in place of the app. */
  phone?: { path?: string; pair?: string; old?: true; booted?: true; offline?: true };
  /** `/ws/live` never opens: the page's link is down, as with the device unreachable. */
  unreachable?: true;
  /** `/ws/live` opens but beats no more, and the page's clock moves this many seconds past its last frame once drawn. */
  silent?: number;
  /** A touch screen (`hasTouch`, `isMobile`: `(pointer: coarse)` matches): `reach.ts` also measures what the phone's page must hold. */
  touch?: true;
  /** Pairs of selectors, an element and a box: every element the first names lies wholly inside what is seen of the
   *  second's content box (its border and padding off, cut by its clipping ancestors and the viewport); `reach.ts`. */
  inside?: [string, string][];
  /** The window's width when not 1280 (the narrow widths: `ui/src/shell/frame.css` § Narrow). */
  width?: number;
  /** The window's height when not 832 (the walk's short window, 676). */
  height?: number;
  /** The shot's clock, UTC seconds, when not `NOW` (a surface's `clock` shift does not apply). */
  now?: number;
  /** The bars node a `set_timeframe` to each timeframe swaps in. */
  timeframes?: Record<string, BarsNode>;
  /** Ms a bars stream of each timeframe waits before its history, as a cold vendor read does. */
  slow?: Record<string, number>;
  /** A `set_visible_range` starting before the pane's first bar answers 202 and loads nothing: the kernel past its held history. */
  nothingOlder?: boolean;
  /** What an `add_indicator` of each catalog definition binds: its one series, the kernel's id added. */
  binds?: Record<string, Omit<Indicator, "id">>;
  /** What an `update_indicator` of a binding draws, as the kernel recomputes it: its outputs for the posted params (the kernel's
   *  id added), or the words of the kernel's refusal. Each post is kept in the binding's node and frames the binding. */
  recompute?: (id: string, params: Record<string, unknown>) => Omit<Indicator, "id">[] | string;
  /** A drawing's `add_annotation` seats it in the chart's objects and `update_annotation` restyles it, as the kernel does. */
  annotate?: true;
  /** A watchlist `create` makes an empty list active, an `add` appends its row, a `remove` drops it and a `flag` sets or clears its symbol's flag, as the kernel does. */
  lists?: true;
  /** The layout verbs (`focus_pane`, `add_pane`, `move_pane`, `resize`, `close_pane`, `popup`) and `layouts/add` change the
   *  layout as the kernel does. */
  focus?: true;
  /** The nodes a `draft/edit` post writes into the tree, each then framed: the kernel's answer to a spread's moved leg. */
  edited?: Tree;
  /** The nodes a `plans/legs/create` post writes into the tree, each then framed: the kernel's answer to a chip dropped off the position. */
  created?: Tree;
  /** The `/ws/agent` frames a `agent/prompt` is answered with, as `[event, data]`. */
  agent?: [string, unknown][];
  /** Each desk's Agent chat as the kernel holds it: `agent/start` on the desk answers its `session` (`new`, `<desk>-new`), and its stream opens on its `frames`. */
  chats?: Record<string, { session: string; frames: [string, unknown][] }>;
  /** A recorded `/ws/agent` jsonl under /app/ served as the active desk's chat (kernel.ts `replayed`); `?frames=` sets it. */
  recorded?: string;
  /** The voice session `voiceState.ts`'s opener is seated with: what an open says at once. Absent, none is seated. */
  voice?: VoiceSay[];
  /** The audio inputs `navigator.mediaDevices.enumerateDevices` lists. */
  microphones?: { id: string; label: string }[];
  /** On a `site-*` scene, the film layer's state at mount (`site/film`), its first `__film` call. */
  film?: FilmState;
};

/** One thing the scripted voice session says (kernel.ts `scripted`), as the page hears it: `ready` gets the open's desk and a
 *  fixed session; `played` stands for the player; `working` sets the desk's first chat working or not, as the chat says it. */
export type VoiceSay =
  | ["ready", { provider: string; name: string; voice: string }]
  | ["level", number, number]
  | ["speaking", boolean]
  | ["caption", Role, string, string, boolean]
  | ["audio", string, number]
  | ["played", string, number]
  | ["cut"]
  | ["status", Status["state"], boolean]
  | ["working", boolean]
  | ["ended", Ended];

/** `x` across the page at the height of `price` on the first chart's price axis: a level whatever the scale drew. */
type AtPrice = { x: number; price: number };
/** What a step presses: a page point, the centre of the element a selector names, or a price's height. */
export type Target = [number, number] | string | AtPrice;

/** The first chart's price axis, whose ticks a price's height is read off. */
export const PRICE_AXIS = '.pane[data-kind="chart"] .axis-p';

/** A target's page point, as the page stands (`play.ts` `pointAt` waits for what it names). A price's is read off the axis's
 *  own ticks, their leading run one step apart (a strip's follow). */
export async function pointOf(page: Page, at: Target): Promise<[number, number]> {
  if (Array.isArray(at)) return at;
  if (typeof at !== "string") {
    const axis = page.locator(PRICE_AXIS).first();
    const y = await axis.evaluate((el, price) => {
      const ticks = [...el.querySelectorAll<HTMLElement>(".tk")].map((tk) => ({ p: Number(tk.textContent!.replace(/,/g, "").replace("\u2212", "-")), y: parseFloat(tk.style.top) }));
      const step = ticks[1]!.p - ticks[0]!.p;
      let n = 2;
      while (n < ticks.length && Math.abs(ticks[n]!.p - ticks[n - 1]!.p - step) < Math.abs(step) * 1e-6) n++;
      const [a, b] = [ticks[0]!, ticks[n - 1]!];
      return el.getBoundingClientRect().top + a.y + ((price - a.p) * (b.y - a.y)) / (b.p - a.p);
    }, at.price);
    return [at.x, y];
  }
  const box = (await page.locator(at).first().boundingBox())!;
  return [box.x + box.width / 2, box.y + box.height / 2];
}

export const DESK = root.active;
/** A page point inside the drawings desk's long position: its target zone, halfway along. */
const POSITION_AT: [number, number] = [420, 340];
/** The kernel's Alpaca paper row in `root.json`'s link, so a scene's trading paths name a row its link holds. */
const PAPER = root.link.accounts.find((row) => row.brokerage === "alpaca" && !row.live)!.id;
/** The `rev` a scene's seated ticket carries, which its Send names. */
const SHOWN_REV = "01a1d1b3-aa55-76d7-a9a4-000000000001";
const LIVE = "alpaca_live_000013";
/** An order card's `order` with nothing resolved: a place, no legs. */
const CARD_ORDER: CardOrder = { act: "place", account: null, live: null, routed: false, legs: [], net: null, exits: [], filled: false, tif: null, session: null, constraints: [], chase: null, to: null, replaces: [], withdraws: null, item: null, said: null };
/** What Alpaca's adapter declares it trades: a bound Alpaca row's `classes`. */
const ALPACA_CLASSES = ["equity", "option", "crypto"];
/** Every order door's `route` answering `account`. */
const ROUTE = (account: string) =>
  Object.fromEntries(["equity", "option", "future", "crypto", "future_option"].map((cls) => [`trading/orders/${cls}/route`, { account }]));
/** The Watchlist pane's row for `key`, a class and symbol (`equity:AAPL`). */
const WL_ROW = (key: string) => `[data-eid="watchlist.row"][data-symbol="${key}"]`;
/** The book pane on Everything's `tab`, as a viewer left it (`plugins/book/ui/panel.ts`). */
function tradingOpen(tab: "positions" | "orders" | "history" | "balance" | "activity" | "trades" | "analytics"): Record<string, unknown> {
  return { "taji.trading.tab": tab, "taji.trading.scope": "everything" };
}
const TRADING_OPEN = tradingOpen("positions");
/** `data/coverage` with the economic block FRED's calendar adds. */
const coverage = {
  ...wireCoverage,
  economic: {
    provider: "fred",
    linked: false,
    releases: [
      "nfp", "cpi", "ppi", "jolts", "eci", "import_prices", "claims", "gdp", "pce", "trade", "retail", "housing_starts",
      "new_home_sales", "durable_goods", "factory_orders", "construction", "industrial_production", "fomc",
    ],
    source: "https://fred.stlouisfed.org/docs/api/fred/",
    as_of: "2026-10-25",
  },
};

/** The paper account's equity: `deskScene`'s money, and what a ticket's % balance is measured against. */
const PAPER_EQUITY = 100312;

/** The scenes' frozen clock: Wed 2026-09-30 15:45 ET. */
export const NOW = Date.UTC(2026, 8, 30, 19, 45) / 1000;
/** Days from `NOW`'s New York date to the date `expiry`. */
const dteOf = (expiry: string) => (Date.parse(`${expiry}T00:00:00Z`) - Date.parse(`${new Date(NOW * 1000).toLocaleDateString("en-CA", { timeZone: "America/New_York" })}T00:00:00Z`)) / 86_400_000;

/** `ui/sources` with none posted. */
export const SOURCES_UNSET = { desk: null, items: [], chat: null, at_utc: null };

/** The kernel's own nodes at their paths: the fixtures not already under `GET /`. */
export const FIXTURES: Tree = {
  "": root,
  [`desk/${DESK}`]: desk,
  [`desk/${DESK}/watchlist`]: watchlist,
  "data/coverage": coverage,
  "data/panels": panels,
  "data/datasets": datasets,
  plugins: pluginRows,
  "ui/point": { desk: null, pane: null, time: null, price: null, label: null, at_utc: null },
  "ui/sources": SOURCES_UNSET,
};

/** The fixture for `path`, if the kernel has one: a file above, the per-account capability, the book across accounts and
 *  its lists, else under `GET /`. */
export function fixtureOf(path: string): unknown {
  if (path in FIXTURES) return FIXTURES[path];
  if (/^desk\/[^/]+\/takeaway$/.test(path)) return TAKEAWAY_UNSET;
  if (/^trading\/[^/]+\/capability$/.test(path)) return capability;
  const booked = /^trading\/book(?:\/(trades|fills))?(?:\?|$)/.exec(path);
  if (booked) return booked[1] === "trades" ? LIVE_TRADES : booked[1] === "fills" ? LIVE_FILLS : LIVE_BOOK;
  return path.split("/").reduce<unknown>((node, key) => (node as Record<string, unknown> | undefined)?.[key], root);
}

const clone = <T>(value: T): T => structuredClone(value);

/** A desk alert as `GET desk/<id>/watches` serves it: active, never fired, its message the default. */
function alertRow(id: string, symbol: string, when: Watch["when"], price: number | Kind, more: Partial<Watch> = {}): Watch {
  const row: Watch = { id, symbol, when, price, upper: null, trigger: "once", expires_utc: null, message: "", name: null, notify: { toast: true, sound: false, sound_secs: 0, schedule: "24/7" }, state: "active", added_utc: NOW - 86_400, fires: [], fired: null, spot: 185.22, source: "alpaca", refused: null, ...more };
  return { ...row, message: row.message || defaultMessage(textOf(symbol), when, price, row.upper), fired: row.fires.at(-1) ?? null };
}

/** The scenes' linked data sources: the lanes re-split so these are `sources` and every other an `extend`. */
const LINKED = ["alpaca", "databento"];

function linkedLanes(cov: Coverage): Coverage {
  return {
    ...cov,
    rows: cov.rows.map((row) => {
      const sources = [
        ...row.sources.filter((s) => LINKED.includes(s.source)),
        ...row.extend
          .filter((e) => LINKED.includes(e.link))
          .map((e) => ({ source: e.link, from: e.from, rolling_days: null, adjustment: null, total_return: false, sessions: ["regular"], history: e.history })),
      ];
      const extend = [
        ...row.extend.filter((e) => !LINKED.includes(e.link)),
        ...row.sources
          .filter((s) => !LINKED.includes(s.source))
          .map((s) => ({ link: s.source, from: s.from, cost: "free" as const, history: s.history })),
      ];
      const from = sources.map((s) => s.from).filter((d): d is string => d !== null).sort()[0] ?? null;
      return { ...row, from, sources, extend };
    }),
  };
}

/** `data/freshness` over the linked sources: the keyed ones, and keyless Yahoo, which serves unlinked. */
function linkedFresh({ rows, delays }: Freshness): Freshness {
  const serving = [...LINKED, "yahoo"];
  return {
    rows: rows.flatMap((row) => {
      const sources = row.sources.filter((s) => serving.includes(s.source));
      const best = [...sources].sort((a, b) => a.lag_s - b.lag_s)[0];
      return best ? [{ ...row, sources, freshest: { source: best.source, lag_s: best.lag_s } }] : [];
    }),
    delays: Object.fromEntries(Object.entries(delays).filter(([source]) => serving.includes(source))),
  };
}

/** `get/details` on `symbol` as the kernel answers it: one flat row, every column the details schema holds (`kernel.ts`
 *  nulls the ones left out), decimals as text, `sources` naming who stated each column. */
function details(symbol: string, of: Record<string, unknown>, stats: Record<string, string>, provider = "alpaca") {
  const row = { symbol, currency: "USD", country: "US", price_decimals: 2, ...of, ...stats };
  const sources = Object.keys(row).filter((key) => key !== "symbol").map((column) => ({ column, provider }));
  return { rows: [{ ...row, sources }] };
}

/** Pages beyond the fixtures read these; none has a kernel fixture. The data sections read theirs off `../fixtures`. */
export const BASE: Tree = {
  ...FIXTURES,
  // No newer release: the fixture's names one, whose toolbar note would hang over every desk's first pane head.
  update: null,
  // The details under the Watchlist, for the symbols its scenes pick; any other answers 501 (kernel.ts).
  "get/details?symbols=equity:SPY": details(
    "SPY",
    { name: "SPDR S&P 500 ETF TRUST", kind: "etf", exchange: "AMEX", sector: "Miscellaneous", industry: "Investment Trusts/Mutual Funds" },
    { avg_volume_30d: "70000000", dividend_yield: "1.0", high_52w: "700.00", low_52w: "500.00" },
  ),
  "get/details?symbols=equity:AAPL": details(
    "AAPL",
    { name: "Apple Inc.", kind: "stock", exchange: "NASDAQ", sector: "Electronic Technology", industry: "Telecommunications Equipment", employees: 150_000 },
    { market_cap: "3000000000000", pe: "30.0", float: "15000000000", avg_volume_30d: "50000000", dividend_yield: "0.5", next_earnings: "2026-10-29" },
  ),
  ...Object.fromEntries(CLASSES.map((c) => [`data/coverage/${c.id}`, linkedLanes(COVERAGE[c.id]!)])),
  "data/freshness": linkedFresh(FRESHNESS),
  "data/liveness": { state: "none", last_tick_utc: null, upstreams: [] },
  [`desk/${DESK}/watches`]: [],
  // Quit reads the exits Taji holds once an account is bound: none held.
  "trading/exits": { rows: [], notices: [] },
  // A fresh Desk: nothing to undo or redo.
  [`desk/${DESK}/undo`]: { undo: false, redo: false },
  // The summary's `layout` is a count, not the node.
  [`desk/${DESK}/layout`]: root.desk.layout,
  // The sim row the kernel binds at first boot, its book empty.
  "trading/taji_sim/account": {
    account: "taji_sim",
    arm: "sim",
    positions: [],
    halt: false,
    halt_reason: null,
    day: { since_utc: Date.UTC(2026, 8, 30, 4) / 1000, fills: 0, venue_fills: 0, unpriced: 0, realized: "0", unrealized: null, fees: "0", fee_rows: [], pnl: null, pct: null },
    open_risk: null,
    money: null,
    margin: null,
    clock: null,
    routes: null,
    as_of: null,
    paused_until: null,
    refresh_failed: null,
  },
  "trading/taji_sim/orders": [],
  "trading/taji_sim/fills": [],
  "trading/taji_sim/ticket": { staged: false },
  "trading/taji_sim/draft": null,
  "trading/taji_sim/plans": [],
  "trading/taji_sim/capability": capability,
};

/** The kernel's `link.prefer`; its JSON import types `routing` as a string. */
const PREFER: NonNullable<LinkNode["prefer"]> = { ...clone(root.link.prefer), routing: "auto" };
const linkWith = (patch: Partial<LinkNode>) => ({ ...(clone(root.link) as LinkNode), prefer: clone(PREFER), accounts: clone(ROWS), ...patch }) satisfies LinkNode;
/** This Mac's Touch ID as `link.vault.device` reads it: its slot in the vault, or none yet. */
const SLOT = { kind: "touchid", enrolled: true, bound: false } as const;
const NO_SLOT = { kind: "touchid", enrolled: false, bound: false } as const;

/** Opening range on paper, eight minutes before the vault locks: the toolbar at its fullest. */
function lockingSoon(): Tree {
  const tree = deskScene("paper", 0);
  return { ...tree, link: { ...(tree.link as LinkNode), vault: { state: "unlocked", locks_at: NOW + 8 * 60, ttl_hours: 12, device: NO_SLOT } } };
}

/** 5-minute AAPL bars, two sessions to `end` (a bar start, UTC seconds), closing at 185.22. Pure arithmetic, no randomness. */
function bars(end: number, forming: boolean): Row[] {
  const day = (y: number, m: number, d: number) => Date.UTC(y, m - 1, d, 13, 30) / 1000;
  const starts = [day(2026, 9, 29), day(2026, 9, 30)].flatMap((open) =>
    Array.from({ length: 78 }, (_, i) => open + i * 300).filter((t) => t <= end),
  );
  const n = starts.length;
  const close = (i: number) => (i === n - 1 ? 185.22 : 180.6 + (4.2 * i) / n + 0.9 * Math.sin(i / 5) + 0.35 * Math.sin(i * 1.7));
  return starts.map((t, i) => {
    const c = Number(close(i).toFixed(2));
    const o = Number((i === 0 ? 180.4 : close(i - 1)).toFixed(2));
    const reach = 0.12 + 0.1 * Math.abs(Math.sin(i * 0.9));
    return {
      t,
      o,
      h: Number((Math.max(o, c) + reach).toFixed(2)),
      l: Number((Math.min(o, c) - reach).toFixed(2)),
      c,
      v: 40_000 + ((i * 7919) % 60_000),
      ...(forming && i === n - 1 ? { closed: false } : {}),
    };
  });
}

/** The desk "Opening range": one AAPL 5m pane, 100 AAPL held at 182.10, a working sell stop at 180.50. */
/** A pane's view picks as a fresh kernel holds them. */
const VIEW_PICKS = { scale: "linear", style: "candles", box: null, compare: [] as string[], profile: false, invert: false, ratio: null, axis: "right" };

/** The paper desk with what the venue holds and Taji did not place: an AAPL buy limit, drawn as a line its drag adopts, an MSFT position whose Close adopts it, and its MSFT fill beside Taji's AAPL fill. */
function venueHeldScene(): Tree {
  const tree = deskScene("paper", 0);
  const trading = `trading/${PAPER}`;
  const account = tree[`${trading}/account`] as { positions: unknown[]; day: object };
  const unrealized = "0.15";
  const fills = tree[`${trading}/fills`] as { at: number }[];
  const venue = { id: null, leg: null, fee: null, source: "Venue" };
  return {
    ...tree,
    [`${trading}/account`]: {
      ...account,
      positions: [...account.positions, { symbol: "MSFT", net: "15", basis: "410", venue_held: true, mark: "410.01", unrealized, pct: "0.00", ticks: "1", pnl_per_point: "15", tick: "0.01", desk_id: null }],
      day: { ...account.day, fills: 5, venue_fills: 4, unpriced: 1, realized: "11.85", unrealized: `312${unrealized.slice(1)}`, pnl: "324.00" },
    },
    [`${trading}/orders`]: [
      ...(tree[`${trading}/orders`] as unknown[]),
      { order_id: "v-9001", venue_held: true, symbol: "AAPL", side: "BUY", exec: "LMT", price: "183.00", limit: "183.00", stop: null, qty: "10", tif: null, state: "accepted", cancelable: true, group: [] },
    ],
    // The NVDA sell closes a lot bought before Taji saw the account, so its cost is unknown: the day's one unpriced close.
    [`${trading}/fills`]: [
      ...fills,
      { ...venue, instrument: { Equity: { symbol: "MSFT" } }, side: "Buy", qty: "20", price: "410.00", at: fills[0]!.at + 600, order_id: "v-8001", execution_id: "e-8001", realized: null },
      { ...venue, instrument: { Equity: { symbol: "MSFT" } }, side: "Sell", qty: "5", price: "412.50", at: fills[0]!.at + 1200, order_id: "v-8002", execution_id: "e-8002", realized: "11.85" },
      { ...venue, instrument: { Equity: { symbol: "NVDA" } }, side: "Sell", qty: "3", price: "120.00", at: fills[0]!.at + 1800, order_id: "v-8003", execution_id: "e-8003", realized: null },
      { ...venue, instrument: { Crypto: { pair: "BTC/USD" } }, side: "Sell", qty: "0.0002", price: "80000.00", at: fills[0]!.at + 2400, order_id: "v-8004", execution_id: "e-8004", realized: "0.0005" },
    ],
  };
}

/** The paper desk after a reboot onto a venue that echoes no ref: 10 TSLA filled off an order Taji lost while down, venue-held and marked Unconfirmed. */
function unconfirmedScene(): Tree {
  const tree = deskScene("paper", 0);
  const trading = `trading/${PAPER}`;
  const account = tree[`${trading}/account`] as { positions: unknown[] };
  const tsla = { symbol: "TSLA", item: "equity:TSLA", net: "10", basis: "250.00", venue_held: true, unconfirmed: true, mark: "251.30", unrealized: "13.00", pct: "0.52", ticks: "130", pnl_per_point: "10", tick: "0.01", desk_id: null };
  return { ...tree, [`${trading}/account`]: { ...account, positions: [...account.positions, tsla] } };
}

/** The desk scene with three desks, the active one second: the left bar's desks. */
function barScene(): Tree {
  const tree = deskScene("paper", 0);
  const [active] = tree.desks as DeskRow[];
  const other = (id: string, name: string): DeskRow => ({ ...active!, id, name, active: false });
  const [swing, wheel] = [other("01994f5c-8f00-7000-8000-00000000d1b4", "Swing"), other(WHEEL, "The Wheel")];
  return { ...tree, desks: [swing, active!, wheel] };
}

/** A chat of the book, `ago` seconds old. */
const barChat = (n: number, agent: "claude" | "codex", title: string | null, ago: number) => ({
  session: `00000000-0000-4000-8000-00000000b${String(n).padStart(3, "0")}`,
  agent,
  title,
  at: new Date((NOW - ago) * 1000).toISOString(),
  pinned: false,
});
/** The chat's hand, Claude Code's or Codex's. */
const barHand = (chat: ReturnType<typeof barChat>, state: NonNullable<Flow["hand"]>["state"], why: string | null = null, last: string | null = null): NonNullable<Flow["hand"]> => ({
  session: chat.session,
  agent: chat.agent,
  name: chat.agent === "claude" ? "Claude Code" : "Codex",
  state,
  why,
  last: last === null ? null : { text: last, at_utc: NOW - 4 },
  flow: null,
});
const BAR_AGENTS = [
  { id: "claude", name: "Claude Code", installed: true, why: null, last: true },
  { id: "codex", name: "Codex", installed: true, why: null, last: false },
];
/** `threadScene` with Main's Trade around the FOMC, and the kernel's `agent/search` rows for fomc: that chat, Place the AAPL buy and Swing's SPY levels for Friday. */
function deepScene(): ReturnType<typeof threadScene> {
  const scene = threadScene();
  const swing = (barScene().desks as DeskRow[])[0]!.id;
  const day = scene.tree[`agent/chats/${DESK}`] as ReturnType<typeof barChat>[];
  const levels = (scene.tree[`agent/chats/${swing}`] as ReturnType<typeof barChat>[])[0]!;
  const titled = barChat(9, "claude", "Trade around the FOMC", 500);
  const hit = (desk: string, chat: ReturnType<typeof barChat>, snippet: string) => ({ desk, session: chat.session, agent: chat.agent, title: chat.title, snippet });
  const search = [
    hit(DESK, day[1]!, "…held until after the FOMC statement at 14:00, when the spread usually settles…"),
    hit(swing, levels, "…SPY levels hold above 520 unless the FOMC minutes surprise…"),
    hit(DESK, titled, "…Trade around the FOMC window…"),
  ];
  return { ...scene, tree: { ...scene.tree, [`agent/chats/${DESK}`]: [titled, ...day], "agent/search": search } };
}
/** `threadScene` with Backtest the breakout on SPY and How volatile is SPY lately? pinned, in that order. */
function pinnedScene(): ReturnType<typeof threadScene> {
  const scene = threadScene();
  const day = scene.tree[`agent/chats/${DESK}`] as ReturnType<typeof barChat>[];
  const pins = [day[3]!, day[5]!].map((row) => ({ ...row, pinned: true }));
  return { ...scene, tree: { ...scene.tree, [`agent/chats/${DESK}`]: [...pins, ...day.filter((row) => !pins.some((pin) => pin.session === row.session))] } };
}
/** An MCP act on the open desk, `ago` seconds old; `undo` its desk's undo frame. */
const mcpAct = (seq: number, title: string, ago: number, undo = false) => ({ seq, at_utc: NOW - ago, title, node: `desk/${DESK}/chart`, undo: undo ? { desk: DESK, seq: seq + 1 } : null });
/** `barScene` with the open desk's two chats, then the two MCP sessions that acted on it: Claude Code's three acts (the newest undoable) and Zed's one. */
function mcpScene(): Tree {
  const session = (n: number, name: string, title: string | null, mark: string | null, acts: ReturnType<typeof mcpAct>[]) => ({
    session: `00000000-0000-4000-8000-0000000c${String(n).padStart(4, "0")}`,
    name,
    version: name === "zed" ? "0.212.4" : "2.1.4",
    title,
    mark,
    first_at_utc: acts.at(-1)!.at_utc,
    last_at_utc: acts[0]!.at_utc,
    acts,
  });
  return {
    ...barScene(),
    "agent/adapters": BAR_AGENTS,
    [`agent/chats/${DESK}`]: [barChat(1, "claude", "Size the opening range breakout", 40), barChat(2, "codex", "Which expiry for the roll?", 1800)],
    [`agent/clients/${DESK}`]: [
      session(1, "claude-code", "Claude Code", "claude", [mcpAct(30, "add indicator", 120, true), mcpAct(20, "add alert", 600), mcpAct(10, "layout set layout", 900)]),
      session(2, "zed", "Zed", null, [mcpAct(5, "add drawing", 3600)]),
    ],
  };
}
/** `barScene` with the open desk's seven chats (one in each of the six hand states, one with no hand; the first is shown by the Agent), Swing's one, The Wheel none. */
function threadScene(): Pick<Scene, "tree" | "hands" | "chats" | "settings"> {
  const swing = (barScene().desks as DeskRow[])[0]!;
  const day = [
    barChat(1, "claude", "Size the opening range breakout", 40),
    barChat(2, "claude", "Place the AAPL buy", 300),
    barChat(3, "codex", "Which expiry for the roll?", 1800),
    barChat(4, "claude", "Backtest the breakout on SPY", 7200),
    barChat(5, "codex", "Scan for gappers", 20000),
    barChat(6, "claude", "How volatile is SPY lately?", 86400),
    barChat(7, "claude", null, 172800),
  ];
  const levels = barChat(8, "claude", "SPY levels for Friday", 90000);
  const tree = barScene();
  // Swing is a copy of the open desk, so opening its chat from the bar lands on a desk that draws.
  const copy = Object.entries(tree).filter(([key]) => key.startsWith(`desk/${DESK}/`));
  return {
    tree: { ...tree, ...Object.fromEntries(copy.map(([key, value]) => [key.replace(DESK, swing.id), value])), "agent/adapters": BAR_AGENTS, [`agent/chats/${DESK}`]: day, [`agent/chats/${swing.id}`]: [levels] },
    hands: [
      barHand(day[0]!, "working", null, "Reading AAPL bars"),
      barHand(day[1]!, "asking", "AAPL · BUY · LIMIT 185.00 · 10 shares · DAY"),
      barHand(day[2]!, "needs_you", "Pick the expiry to roll into."),
      barHand(day[3]!, "stopped"),
      barHand(day[4]!, "failed", "The scanner lost its data connection."),
      barHand(day[5]!, "done"),
      barHand(levels, "done"),
    ],
    chats: { [DESK]: { session: day[0]!.session, frames: [] } },
    settings: { "taji.agent": "float", "taji.agent.adapter": "claude" },
  };
}

/** The first parked act of `approvalsScene`, the live AAPL buy. */
const APPROVED = "01a1d1b3-aa55-76d7-a9a4-0000000000a1";
/** The phone's door past five minutes of its last Face ID. */
const STEP_UP = { status: 401, body: { error: "passkey", reason: "Face ID again to do this" } };

type Stakes = components["schemas"]["Stakes"];
/** What an act puts at stake, as the kernel writes it: every figure null and no rows unless `more` sets them. */
const staked = (verb: string, sentence: string, side: Stakes["side"], more: Partial<Stakes> = {}): Stakes => ({
  verb,
  sentence,
  side,
  standing: false,
  notional: null,
  buying_power_pct: null,
  stops: [],
  risk: null,
  fee: null,
  rationale: null,
  details: [],
  ...more,
});
const shown = (label: string, value: string, warn = false) => ({ label, value, warn });
/** The live AAPL buy's order line, as the ticket words it. */
const AAPL_BUY = "AAPL · BUY · LIMIT 185.00 · 10 shares · DAY";
/** 10 AAPL at 185.00 against the Alpaca rows' 163,580.00 equity buying power. */
const AAPL_STAKES = staked("Place order", "Buy 10 AAPL at 185.00 limit · $1,850.00 · 1.13% of buying power · no stop", "live", {
  notional: "1850.00",
  buying_power_pct: "1.13",
  details: [shown("Order", AAPL_BUY), shown("Cost", "$1,850.00"), shown("Buying power", "1.13%"), shown("Stop", "None", true)],
});
/** The same buy with a stop at 182.10 under it: (185.00 − 182.10) × 10 at risk. */
const AAPL_BRACKET = (side: Stakes["side"]) =>
  staked("Place order", "Buy 10 AAPL at 185.00 limit · $1,850.00 · 1.13% of buying power · stop 182.10 · risk $29.00", side, {
    notional: "1850.00",
    buying_power_pct: "1.13",
    stops: ["182.10"],
    risk: "29.00",
    details: [shown("Order", `${AAPL_BUY} · take 195.00 · stop 182.10`), shown("Cost", "$1,850.00"), shown("Buying power", "1.13%"), shown("Stop", "182.10"), shown("Risk to stop", "$29.00")],
  });
/** 100 MSFT at 410.00 on an account whose buying power the card does not know. */
const MSFT_STAKES = staked("Place order", "Buy 100 MSFT at 410.00 limit · $41,000.00 · no stop", "live", {
  notional: "41000.00",
  details: [shown("Order", "MSFT · BUY · LIMIT 410.00 · 100 shares · DAY"), shown("Cost", "$41,000.00"), shown("Stop", "None", true)],
});
const strategyStakes = (arm: boolean) =>
  staked(arm ? "Arm strategy" : "Resume strategy", `Let orb ${arm ? "place orders" : "trade again"} on its own with real money · up to $1,000.00 at a time`, "live", {
    standing: true,
    notional: "1000.00",
    details: [shown("Strategy", "trend · orb"), shown("Cap", "$1,000.00 at a time"), shown("Orders a minute", "2")],
  });

/** The clip's SPY sell, which reduces the 10 shares held: no share of buying power and no stop asked for. */
const clipStakes = (limit: string, act: string) => {
  const proceeds = `$${(10 * Number(limit)).toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 })}`;
  return staked("Place order", `Sell 10 SPY at ${limit} limit · ${proceeds} · reduces your position`, "live", {
    notional: (10 * Number(limit)).toFixed(2),
    details: [shown("Order", act), shown("Proceeds", proceeds)],
  });
};

/** An act parked for approval two minutes ago, as `approvals` reads it. */
const parked = (id: string, route: string, body: unknown, account: string | null, act: string, preview: unknown, agent: unknown, why: string, stakes: Stakes) => ({
  id,
  route,
  body,
  account,
  act,
  summary: account === null ? act : `${act} on ${account}`,
  preview,
  state: "pending",
  parked_at: NOW - 2 * 60,
  expires_at: NOW + 58 * 60,
  by: null,
  result: null,
  agent,
  pane: null,
  why,
  origin: [],
  stakes,
});

/** `trading/<acct>/awaiting`'s row for a parked AAPL buy of 10 at 185.00, its exits `stops` and `takes`. */
const aaplAwaiting = (approval: string, stops: string[], takes: string[]) => ({
  rows: [{ approval, draft_rev: null, order_type: "limit", price: "185.00", qty: "10", side: "buy", stops, takes, symbol: "equity:AAPL" }],
});

const AAPL_PREVIEW = { venue: null, fill: { model: "last", verdict: "fills", price: "185.22", bar_utc: NOW }, net: null, natural: null, payoff: null, contract: null, warnings: [] };

/** The live-stage desk with the agent's two parked acts: an equity buy on the live account, a plan arm on the paper one. */
function approvalsScene(): Tree {
  const tree = deskScene("live", 0);
  const link = tree.link as LinkNode;
  return {
    ...tree,
    link: { ...link, accounts: link.accounts.map((row) => (row.id === LIVE ? { ...row, approvals: true } : row)) },
    [`trading/${LIVE}/awaiting`]: aaplAwaiting(APPROVED, [], []),
    approvals: [
      parked(
        APPROVED,
        "orders/equity/place",
        { account: LIVE, symbol: "AAPL", side: "buy", qty: "10", type: "limit", limit: "185.00" },
        LIVE,
        AAPL_BUY,
        AAPL_PREVIEW,
        { session: "s1", agent: "claude", name: "Claude Code" },
        "Approvals are on for this live account.",
        AAPL_STAKES,
      ),
      parked(
        "01a1d1b3-aa55-76d7-a9a4-0000000000a2",
        "link/venue/link",
        { venue: "ibkr", env: "paper" },
        null,
        "link ibkr paper",
        null,
        null,
        "Links and their settings are yours to approve.",
        staked("Link account", "Link an IBKR paper account", null, { details: [shown("Brokerage", "IBKR"), shown("Account type", "Paper")] }),
      ),
    ],
  };
}

/** `approvalsScene` with the agent's parked arm of `orb` on the live account and a resume of a halted one. */
function approvalsArm(): Tree {
  const tree = approvalsScene();
  const form: components["schemas"]["StrategyForm"] = {
    by_hand: true,
    digest: "d".repeat(64),
    lines: [
      { n: 1, text: `trend's orb places orders on ${LIVE} with real money, on its own.` },
      { n: 2, text: "It may risk up to 1000 USD notional, at most 2 orders a minute." },
      { n: 2, text: "AAPL: at most 10 shares." },
    ],
    refusals: [],
    says: "Opening range breakout, long only, flat by the close.",
  };
  const halted: Strategy = { ...AUTO_ARMED, state: "held", account: LIVE, side: "live", holds: { person: null, agent: "halted by your agent", source: null, kernel: null }, conditions: ["plugin_off"] };
  const chat = { session: "s1", agent: "claude", name: "Claude Code" };
  return {
    ...tree,
    approvals: [
      parked("01a1d1b3-aa55-76d7-a9a4-0000000000b1", `strategies/${DESK}/trend/orb/arm`, { digest: form.digest }, LIVE, "arm orb", form, chat, "Approvals are on for this live account.", strategyStakes(true)),
      parked("01a1d1b3-aa55-76d7-a9a4-0000000000b2", `strategies/${DESK}/trend/orb/resume`, {}, LIVE, "resume orb", halted, chat, "Approvals are on for this live account.", strategyStakes(false)),
      ...(tree.approvals as unknown[]).slice(0, 1),
    ],
  };
}

const CHAT = { session: "s1", agent: "claude", name: "Claude Code" };

/** The paper-stage desk, its paper account's approvals on, with the agent's AAPL bracket parked on it. */
function approvalsPaper(): Tree {
  const tree = deskScene("paper", 0);
  const link = tree.link as LinkNode;
  const body = { account: PAPER, symbol: "AAPL", side: "buy", qty: "10", type: "limit", limit: "185.00" };
  return {
    ...tree,
    link: { ...link, accounts: link.accounts.map((row) => (row.id === PAPER ? { ...row, approvals: true } : row)) },
    approvals: [parked("01a1d1b3-aa55-76d7-a9a4-0000000000c1", "orders/equity/place", body, PAPER, AAPL_BUY, AAPL_PREVIEW, CHAT, "Approvals are on for this account.", AAPL_BRACKET("paper"))],
  };
}

/** Five pending: `approvalsArm`'s arm, resume and live buy, the IBKR link, and `approvalsPaper`'s paper bracket. */
function approvalsMany(): Tree {
  const tree = approvalsArm();
  const [, link] = approvalsScene().approvals as unknown[];
  const [paper] = approvalsPaper().approvals as unknown[];
  return { ...tree, approvals: [...(tree.approvals as unknown[]), link, paper] };
}

/** `approvalsScene` with the live buy the agent's staged draft, a stop under it and its reason given, placed and parked. */
function approvalsReason(): Tree {
  const tree = approvalsScene();
  const reason =
    "AAPL reclaimed the opening range high at 184.60 on twice its 20-bar average volume. A limit at 185.00 buys the first retest; the stop sits under the range low at 182.10, and the take at 195.00 is the prior swing high.";
  return {
    ...tree,
    approvals: [
      parked(
        "01a1d1b3-aa55-76d7-a9a4-0000000000a3",
        `trading/${LIVE}/draft/place`,
        { rev: "0193f1c2-7a00-7000-8000-000000000004" },
        LIVE,
        `${AAPL_BUY} · take 195.00 · stop 182.10`,
        AAPL_PREVIEW,
        CHAT,
        "Approvals are on for this live account.",
        { ...AAPL_BRACKET("live"), rationale: reason },
      ),
    ],
  };
}

/** `approvalsScene` with the live buy alone, the AAPL chart left and a narrow `agent` pane right. */
function approvalsPane(): Tree {
  const tree = approvalsScene();
  const layout = tree[`desk/${DESK}/layout`] as LayoutNode;
  return {
    ...tree,
    approvals: (tree.approvals as unknown[]).slice(0, 1),
    [`desk/${DESK}/layout`]: {
      ...layout,
      layout: { kind: "tree", value: { root: { split: { id: 3, dir: "row", at: 18, a: { stack: { panes: [1], active: 1 } }, b: { stack: { panes: [2], active: 2 } } } }, focused: 1 } },
      panes: [...layout.panes, { paneId: 2, kind: "agent" }],
    },
  };
}

function deskScene(stage: "paper" | "live", lag: number): Tree {
  const account = stage === "live" ? LIVE : PAPER;
  const rows = bars(NOW - lag * 60, lag === 0);
  const last = rows.at(-1)!.t;
  const bought = Date.UTC(2026, 8, 30, 17, 42, 7) / 1000;
  const live: AccountRow & Record<string, unknown> = {
    ...clone(ROWS[1]!),
    id: LIVE,
    alias: "Alpaca live ····00009",
    tail: "00009",
    state: "bound",
    bound: true,
    classes: ALPACA_CLASSES,
    live: true,
    approved: false,
  };
  const accounts = clone(ROWS).map((row) => (row.id === PAPER ? { ...row, state: "bound" as const, bound: true, classes: ALPACA_CLASSES } : row));
  const layout: LayoutNode = {
    layout: {
      kind: "tree",
      value: { root: { stack: { panes: [1], active: 1 } }, focused: 1 },
    },
    popup: null,
    chart_pane_id: 1,
    sync: { symbol: false, interval: false, crosshair: true },
    panes: [{ paneId: 1, kind: "chart", symbol: "AAPL", timeframe: "5m" }],
  };
  const desks: DeskRow[] = clone(root.desks).map((row) => ({ ...row, name: "Opening range" }));
  const chart = `desk/${DESK}/chart/1`;
  const trading = `trading/${account}`;
  return {
    ...BASE,
    ...emptyBook(PAPER),
    ui: { ...root.ui, stage },
    desks,
    catalog: CATALOG,
    link: linkWith({
      accounts: stage === "live" ? [...accounts, live] : accounts,
      venues: { alpaca: { ...root.link.venues.alpaca, sealed: { paper: true, live: stage === "live" } } },
    }),
    [`desk/${DESK}`]: { ...clone(desk), name: "Opening range" },
    [`desk/${DESK}/layout`]: layout,
    [`${chart}/view`]: {
      symbol: "AAPL",
      timeframe: "5m",
      visible_range: null,
      bar_count: rows.length,
      price_range: { low: String(Math.min(...rows.map((r) => r.l))), high: String(Math.max(...rows.map((r) => r.h))) },
      ...VIEW_PICKS,
    },
    [`${chart}/series`]: {
      count: rows.length,
      sha: "mock",
      extent: { first_utc: rows[0]!.t, last_utc: last },
      source: "alpaca",
      error: null,
      liveness: lag === 0 ? "live" : "delayed",
      delay_s: lag === 0 ? null : lag * 60,
      last_tick_utc: NOW - lag * 60,
      session: "extended",
      adjusted: true,
      instrument: wireSpec(EQUITY, "equity:AAPL"),
      rows,
      indicators: [],
    },
    [`${chart}/objects`]: [],
    "data/liveness": {
      state: "live",
      last_tick_utc: NOW - lag * 60,
      upstreams: [{ provider: "alpaca", symbol: "AAPL", timeframe: "5m", state: "live", last_tick_utc: NOW - lag * 60 }],
    },
    [`${trading}/account`]: {
      account,
      arm: stage,
      positions: [
        // The sell stop at 180.50 below holds all 100, as `open_risk` reads: (182.10 − 180.50) × 100.
        { symbol: "AAPL", net: "100", basis: "182.10", venue_held: false, mark: "185.22", unrealized: "312.00", pct: "1.71", ticks: "312", pnl_per_point: "100", tick: "0.01", desk_id: null, stopped: "100", stops: [{ price: "180.50", qty: "100", held: "venue", order_id: "0199a1b2-0000-7000-8000-00000000057f" }] },
      ],
      halt: false,
      halt_reason: null,
      day: { since_utc: Date.UTC(2026, 8, 30, 4) / 1000, fills: 1, venue_fills: 0, unpriced: 0, realized: "0", unrealized: "312.00", fees: "0", fee_rows: [], pnl: "312.00", pct: "0.31" },
      open_risk: "160.00",
      money: {
        cash: "81790.00",
        equity: PAPER_EQUITY.toFixed(2),
        buying_power: "163580.00",
        regt_buying_power: "163580.00",
        options_buying_power: "81790.00",
        non_marginable_buying_power: "81790.00",
        maintenance_margin: "5463.00",
        options_level: "2",
        shorting_enabled: true,
        asof_utc: NOW,
      },
      margin: null,
      clock: { is_open: true, next_open: "2026-10-01T09:30:00-04:00", next_close: "2026-09-30T16:00:00-04:00", asof_utc: NOW },
      routes: null,
    },
    [`${trading}/orders`]: [
      {
        intent_id: "0199a1b2-0000-7000-8000-00000000057f",
        at_utc: bought + 3,
        intent: { kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Sell", qty: "100", entry: { Stop: "180.50" }, tif: "Gtc" } } },
        state: "Acked",
        line_state: "WORKING",
        filled_qty: "0",
        limit_now: null,
        stop_now: "180.50",
        price_now: "180.50",
        resting_qty: "100",
        held: null,
        answer: null,
        why: null,
        account,
        live: stage === "live",
        route_why: null,
      },
    ],
    [`${trading}/fills`]: [
      {
        id: "0199a1b2-0000-7000-8000-0000000000b1",
        instrument: { Equity: { symbol: "AAPL" } },
        leg: { role: "entry", tranche: null },
        side: "Buy",
        qty: "100",
        price: "182.10",
        at: bought,
        order_id: "v-0001",
        execution_id: "e-0001",
        fee: null,
        realized: null,
        source: "BrokerWire",
      },
    ],
    [`${trading}/ticket`]: { staged: false } satisfies TicketRead,
    [`${trading}/draft`]: null satisfies DraftNode | null,
    [`${trading}/plans`]: [],
    [`${trading}/capability`]: capability,
  };
}

/** Bars `step` seconds apart ending at NOW's bar, closes drifting around `mid` on a grid of `tick`; `skip` drops a bar by its start. */
function walk(n: number, step: number, mid: number, swing: number, tick: number, skip: (t: number) => boolean = () => false): Row[] {
  const on = (p: number) => Number((Math.round(p / tick) * tick).toFixed(8));
  const close = (i: number) => mid + swing * (0.6 * Math.sin(i / 9) + 0.3 * Math.sin(i / 3.7) + 0.1 * Math.sin(i * 1.3));
  const end = NOW - (NOW % step);
  const starts: number[] = [];
  for (let t = end; starts.length < n; t -= step) if (!skip(t)) starts.push(t);
  return starts.reverse().map((t, i) => {
    const o = on(close(i - 1));
    const c = on(close(i));
    const reach = swing * (0.04 + 0.05 * Math.abs(Math.sin(i * 0.9)));
    return { t, o, h: on(Math.max(o, c) + reach), l: on(Math.min(o, c) - reach), c, v: 900 + ((i * 7919) % 2400) };
  });
}

/** Wilder's RSI over the closes, `null` through its warm-up. */
function rsi(rows: Row[], period: number): (number | null)[] {
  let gain = 0;
  let loss = 0;
  return rows.map((row, i) => {
    if (i === 0) return null;
    const d = row.c - rows[i - 1]!.c;
    const [up, down] = [Math.max(d, 0), Math.max(-d, 0)];
    if (i <= period) {
      gain += up / period;
      loss += down / period;
      if (i < period) return null;
    } else {
      gain = (gain * (period - 1) + up) / period;
      loss = (loss * (period - 1) + down) / period;
    }
    return loss === 0 ? 100 : 100 - 100 / (1 + gain / loss);
  });
}

function sma(rows: Row[], period: number): (number | null)[] {
  return rows.map((_, i) => (i + 1 < period ? null : rows.slice(i + 1 - period, i + 1).reduce((sum, r) => sum + r.c, 0) / period));
}

/** `spec` as the kernel's bars node carries it: its facts as text, one tick rung; `trades_as` the spec's, else the item's own, a roll's absent (being read). */
function wireSpec(spec: Spec, item: string): WireSpec {
  const facts: WireSpec["facts"] = {};
  if (spec.multiplier !== null) facts.multiplier = String(spec.multiplier);
  if (spec.tick !== null) facts.ticks = [{ from: "0", increment: String(spec.tick) }];
  if (spec.qty_step !== null) facts.qty_step = spec.qty_step;
  if (spec.min_qty !== null) facts.min_qty = spec.min_qty;
  const trades = "trades_as" in spec ? spec.trades_as : item.startsWith("continuous:") ? undefined : tradesAs(item);
  return {
    item,
    class: spec.class,
    price_format: spec.price_format,
    ...(trades === undefined ? {} : { trades_as: trades }),
    ...(spec.trades_as_why === undefined ? {} : { trades_as_why: spec.trades_as_why }),
    ...(spec.charted === undefined ? {} : { charted: spec.charted }),
    facts,
  };
}

/** The source a class's bars come from where Alpaca, the desk's, serves none: a CME future Databento's, an index TradeStation's. */
const FEEDS: Partial<Record<string, string>> = { future: "databento", index: "tradestation" };

/** The paper desk's one pane on `symbol` instead: its bars, instrument and indicators. */
function chartScene(symbol: string, timeframe: string, rows: Row[], instrument: Spec, indicators: unknown[]): Tree {
  const tree = deskScene("paper", 0);
  const source = FEEDS[instrument.class] ?? "alpaca";
  const chart = `desk/${DESK}/chart/1`;
  const layout = clone(tree[`desk/${DESK}/layout`] as LayoutNode);
  layout.panes = [{ paneId: 1, kind: "chart", symbol, timeframe }];
  return {
    ...tree,
    [`desk/${DESK}/layout`]: layout,
    [`${chart}/view`]: {
      symbol,
      timeframe,
      visible_range: null,
      bar_count: rows.length,
      price_range: { low: String(Math.min(...rows.map((r) => r.l))), high: String(Math.max(...rows.map((r) => r.h))) },
      ...VIEW_PICKS,
    },
    [`${chart}/series`]: {
      ...(tree[`${chart}/series`] as Record<string, unknown>),
      count: rows.length,
      extent: { first_utc: rows[0]!.t, last_utc: rows.at(-1)!.t },
      source,
      instrument: wireSpec(instrument, itemized(symbol)),
      rows,
      indicators,
    },
    "data/liveness": {
      state: "live",
      last_tick_utc: NOW,
      upstreams: [{ provider: source, symbol, timeframe, state: "live", last_tick_utc: NOW }],
    },
    [`trading/${PAPER}/orders`]: [],
  };
}

/** NQZ26 on 5m through the overnight and today's cash session, Globex's 17:00–18:00 ET pause skipped, RSI 14 in its strip and SMA 20 on the price. */
function futuresScene(): Tree {
  const paused = (t: number) => {
    const hour = new Date((t - 4 * 3600) * 1000).getUTCHours();
    return hour === 17;
  };
  const rows = walk(220, 300, 21_480, 60, 0.25, paused);
  return chartScene("NQZ26", "5m", rows, { ...EQUITY, class: "future", tick: 0.25, multiplier: 20 }, [
    ...looked("rsi@1", { length: 14 }, [{ id: "0199a1b2-0000-7000-8000-0000000000a1", name: "rsi", pane: "subplot", v: rsi(rows, 14) }]),
    ...looked("sma@1", { period: 20 }, [{ id: "0199a1b2-0000-7000-8000-0000000000a2", name: "SMA", pane: "overlay", v: sma(rows, 20) }]),
  ]);
}

const GEX_NET_ID = "0199a1b2-0000-7000-8000-0000000005f0";
const GEX_EXPIRIES_ID = "0199a1b2-0000-7000-8000-0000000005f4";
const GEX_ASK = "symbols=index:$SPX&lens=gamma&expiries=all&units=usd&rate_pct=4";
/** A layer bound on a chart: its binding's id, its layer's id, its product's read, its style and the shader path its declaration names. */
type LayerBinding = { id: string; layer: string; name: string; product: string; query: string; style: Record<string, unknown>; shader?: string };
/** `taji-gex`'s layers bound on the chart, each its layer's id, its product's read and its style (the manifest's defaults, but `buckets`, which the scene shows on). */
const GEX_LAYERS: LayerBinding[] = [
  { id: "0199a1b2-0000-7000-8000-0000000005f1", layer: "taji-gex.walls", name: "GEX levels", product: "taji-gex.levels", query: GEX_ASK, style: {} },
  { id: "0199a1b2-0000-7000-8000-0000000005f2", layer: "taji-gex.profile", name: "GEX profile", product: "taji-gex.strikes", query: `${GEX_ASK}&window_pct=15`, style: { buckets: true } },
  { id: "0199a1b2-0000-7000-8000-0000000005f3", layer: "taji-gex.curve", name: "GEX curve", product: "taji-gex.curve", query: `${GEX_ASK}&window_pct=15`, style: {} },
];
/** `taji-gex`'s `GET /read/plugins` row as far as the chart reads it: its `[[ui.layers]]` and the `[[products]]` they draw. */
const GEX_PLUGIN = pluginRow("taji-gex", { products: ["taji-gex.levels", "taji-gex.strikes", "taji-gex.curve"] });
/** `gex_net`'s card as `drawings.cards` serves it: the regime pill, then each figure a number with its unit (billions of USD as dollars). */
const GEX_NET_CARD: ScriptCard = {
  position: "top_left",
  pill: { text: GEX_CARD.net >= 0 ? "Long gamma" : "Short gamma", tone: GEX_CARD.net >= 0 ? "positive" : "negative" },
  caption: "USD per 1% move",
  estimate: true,
  values: [
    ...(["Net", "Same-day", "Calls", "Puts"] as const).map((label, k) => ({ label, value: [GEX_CARD.net, GEX_CARD.sameDay, GEX_CARD.calls, GEX_CARD.puts][k]! * 1e9, unit: "usd" as const, signed: true })),
    { label: "Magnet", value: GEX_LEVELS.magnet, unit: "price", signed: false },
    { label: "Flip", value: GEX_LEVELS.flip, unit: "price", signed: false },
    { label: "Above spot", value: GEX_CARD.above * 1e9, unit: "usd", signed: true },
    { label: "Below spot", value: GEX_CARD.below * 1e9, unit: "usd", signed: true },
  ],
};
/** `gex_expiries`' panel as `drawings.bars` serves it. */
const GEX_EXPIRIES_BARS: ScriptBars = {
  caption: "net by expiry, USD per 1% move",
  unit: "usd",
  signed: true,
  estimate: true,
  categories: EXPIRY_NET.map((e) => ({ label: e.label, sub: e.days === 0 ? "0DTE" : `${e.days}d`, value: e.net * 1e9 })),
};
const GEX_PROFILE_SHADED: LayerBinding = { ...GEX_LAYERS[1]!, style: {}, shader: "ui/profile.wgsl" };

/** The kernel's `GET /plugin/<id>/shader/<word>` answer for `source` on a layer drawing `product` with style rows `style`, as
 *  `engine/crates/taji/src/plugin/shader.rs` generates it (not validated here): the row fields, the style words, the prelude
 *  before the source, and the wrapper the window calls. */
function shaderModule(product: { columns: { name: string; type: string; nullable: boolean }[] }, style: { name: string; type: string }[], source: string): ShaderModule {
  const row = product.columns.filter((c) => !c.nullable && c.name !== "ts_utc" && c.name !== "ts_ms" && !["string", "bool", "date"].includes(c.type)).map((c) => c.name);
  const words = ["opacity", ...style.filter((w) => w.name !== "opacity" && w.type !== "string").map((w) => w.name)];
  const fields = (names: string[]) => names.map((n) => `${n}: f32`).join(", ");
  const [r, s] = [row.map((n) => `r_${n}`), words.map((n) => `s_${n}`)];
  return {
    wrapper: `fn layer_shade(${[...r, ...s].map((p) => `${p}: f32, `).join("")}quv: vec2f, size_px: vec2f, t: f32, base: vec4f, up: vec4f, down: vec4f, ink: vec4f, accent: vec4f, muted: vec4f) -> vec4f { return shade(ShadeIn(Row(${r.join(", ")}), Style(${s.join(", ")}), Tokens(up, down, ink, accent, muted), quv, size_px, t, base)); }\n`,
    module: `struct Row { ${fields(row)} }\nstruct Style { ${fields(words)} }\nstruct Tokens { up: vec4f, down: vec4f, ink: vec4f, accent: vec4f, muted: vec4f }\nstruct ShadeIn { row: Row, style: Style, tokens: Tokens, uv: vec2f, size_px: vec2f, t: f32, base: vec4f }\n${source}`,
    row,
    style: words,
  };
}
const PROFILE_MODULE = shaderModule(GEX_PLUGIN.products.find((one) => one.product === "taji-gex.strikes")!, layerDecl("taji-gex.profile").style ?? [], PROFILE_WGSL);

/** A packed custom builder written out (what `ui/pack.ts` emits around `serveLayer`): `build`, a function's source, answers each input on the port the host posts with `ms` as its build time: stated, not spent, as a scene's page measures no time on its held clock (`play.ts` `holdClock`).
 *  `SPAN` is four hours in ms: a rect starting before the first bar is dropped, so a rect starts no earlier than that before its row. */
const builderScript = (build: string, ms = 0) =>
  `(() => { const SPAN = 4 * 3600 * 1000; const build = ${build}; const heard = (e) => { if (e.source !== parent || e.data?.type !== "taji.layer" || !e.ports[0]) return; removeEventListener("message", heard); const port = e.ports[0]; port.onmessage = ({ data: { id, input } }) => { port.postMessage({ id, shapes: build(input), ms: ${ms} }); }; }; addEventListener("message", heard); })();`;
/** A stand-in for `ui/walk/frame/outsider/`: `heavy`, eight faint rects over the view under `heavy.wgsl`, which runs over the GPU budget; `slow`, a band at its row's price built in 80 ms.
 *  The frame's document and script load over HTTP, which the in-page mock kernel does not answer: a shot routes them from `OUTSIDER_TREE`. */
const OUTSIDER_PLUGIN = {
  ...stubPlugin("outsider", "Outsider"),
  layers: [
    { id: "outsider.heavy", label: "Heavy", product: "outsider.levels", renderer: "ui/heavy.js", shader: "ui/heavy.wgsl", slot: "behind", streams: true, style: [] },
    { id: "outsider.slow", label: "Slow", product: "outsider.levels", renderer: "ui/slow.js", shader: null, slot: "above", streams: true, style: [] },
  ],
  products: [
    {
      product: "outsider.levels",
      figures: null,
      spans: ["history", "live"],
      words: [],
      description: "A toy ladder: three resting sizes around $TOY's last close.",
      shape: "values",
      columns: [{ name: "ts_utc", type: "int", nullable: false }, { name: "price", type: "decimal", nullable: false }, { name: "size", type: "float", nullable: true }],
    },
  ] satisfies components["schemas"]["PluginProduct"][],
};
const OUTSIDER_TREE: Tree = {
  "plugin/outsider/shader/heavy": shaderModule(OUTSIDER_PLUGIN.products[0]!, [], HEAVY_WGSL),
  "plugin/outsider/ui/heavy.js": builderScript(
    "({ rows, view }) => { const last = rows.length - 1; if (last < 0) return {}; const full = (v) => new Float64Array(8).fill(v); return { rects: { x0: full(Math.max(view.x0, rows.ts_utc[last] * 1000 - SPAN)), x1: full(view.x1), y0: full(view.y0), y1: full(view.y1), rgba: new Uint32Array(8).fill(0x2f6fd806), row: new Uint32Array(8).fill(last) } }; }",
  ),
  "plugin/outsider/ui/slow.js": builderScript(
    "({ rows, view, tokens }) => { const last = rows.length - 1; if (last < 0) return {}; const p = rows.price[last]; return { rects: { x0: Float64Array.of(Math.max(view.x0, rows.ts_utc[last] * 1000 - SPAN)), x1: Float64Array.of(view.x1), y0: Float64Array.of(p - 3), y1: Float64Array.of(p + 3), rgba: Uint32Array.of(((tokens.accent & 0xffffff00) | 0x40) >>> 0), row: Uint32Array.of(last) } }; }",
    80,
  ),
};
const OUTSIDER_ROWS = { "outsider.levels": [{ ts_utc: GEX_ROWS.at(-1)!.t, price: 6_035, size: 12 }] };
const OUTSIDER_ASK = "symbols=index:$SPX";
/** The line the kernel's module route answers 422 with for a looped `ui/profile.wgsl` edited on disk. */
const LOOPED = "line 3: loops are not allowed: the cost of a layer shader must be static. Unroll it, or compute the value in the backend and serve it as a column.";

/** The chart `layersChart` draws on: SPX 5m over one session. */
const GEX_CHART = { symbol: "$SPX", timeframe: "5m", rows: GEX_ROWS, spec: { ...EQUITY, class: "index", tick: 0.01, multiplier: null, qty_step: null, min_qty: null } as Spec };

/** `on` with `layers` bound: each a valueless overlay reading its product (`products` answering it: rows, or a node of its own),
 *  `meta.shader` the path its declaration names; `plugins` the `GET /read/plugins` rows declaring them. */
function layersChart(layers: LayerBinding[], plugins: unknown[], products: Record<string, Record<string, unknown>[] | Record<string, unknown>>, on = GEX_CHART): Tree {
  const tree = chartScene(on.symbol, on.timeframe, on.rows, on.spec, []);
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as { indicators: Indicator[] };
  const bound = layers.map(({ id, layer, name, product, query, shader }): Indicator => ({
    id,
    name: "",
    valueless: true,
    pane: "overlay",
    color: null,
    kind: "line",
    style: "line",
    meta: { name, definition: layer, legend: product.startsWith("taji-gex.") ? [{ text: "gamma", key: "lens" }] : [], levels: [], fills: [], show: SHOWN, reads: [{ product, query }], ...(shader && { shader }) },
    plot: { title: name, color: "", offset: 0, width: 1, visible: true },
    v: on.rows.map(() => null),
  }));
  return {
    ...tree,
    [`${chart}/series`]: { ...bars, indicators: bound },
    ...Object.fromEntries(layers.map(({ id, layer, name, style }) => [`${chart}/indicators/${id}`, { id, node: `${chart}/indicators/${id}`, definition: { id: layer, params: { style }, source: name, pane: "overlay" }, series: [] }])),
    ...Object.fromEntries(Object.entries(products).map(([product, node]) => [`get/${product}`, Array.isArray(node) ? { rows: node } : node])),
    plugins,
  };
}

/** `gex` with `taji-gex.profile` under the draft `ui/profile.wgsl` at its default style (no buckets: each bar up or down by its net). */
const gexShaded = (): Tree => ({ ...gexScene([GEX_LAYERS[0]!, GEX_PROFILE_SHADED, GEX_LAYERS[2]!]), "plugin/taji-gex/shader/profile": PROFILE_MODULE });

/** `taji-gex`'s levels, no docks, on the chart with a working buy limit at the magnet's strike: its pill on its level label's row, the label ending left of it. */
function gexPill(): Tree {
  const orders = `trading/${PAPER}/orders`;
  const [row] = deskScene("paper", 0)[orders] as Record<string, unknown>[];
  const price = GEX_LEVELS.magnet.toFixed(2);
  const order = { ...row!, intent: { kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Buy", qty: "50", entry: { Limit: price }, tif: "Day" } } }, limit_now: price, stop_now: null, price_now: price, resting_qty: "50" };
  return { ...layersChart([GEX_LAYERS[0]!], [GEX_PLUGIN], GEX_PRODUCTS, { ...GEX_CHART, symbol: "AAPL", spec: EQUITY }), [orders]: [order] };
}

/** SPX 5m with `taji-gex`'s layers alone, its call wall, magnet and max pain all at the call wall's strike. */
const gexCoincident = (): Tree =>
  layersChart(GEX_LAYERS, [GEX_PLUGIN], {
    ...GEX_PRODUCTS,
    "taji-gex.levels": GEX_PRODUCTS["taji-gex.levels"]!.map((row) => ({ ...row, magnet: GEX_LEVELS.callWall, max_pain: GEX_LEVELS.callWall })),
  });

/** SPX 5m with two of `taji-gex`'s layers: `GEX levels` on a stream whose status says it runs 15 min late, `GEX curve` whose newest row became knowable 10 min before `NOW`. */
const layerDelayed = (): Tree =>
  layersChart([GEX_LAYERS[0]!, GEX_LAYERS[2]!], [GEX_PLUGIN], {
    "taji-gex.levels": { rows: GEX_PRODUCTS["taji-gex.levels"]!.map((row) => ({ ...row, knowable_utc: row.ts_utc })), status: { liveness: "delayed", delay_s: 900 } },
    "taji-gex.curve": GEX_PRODUCTS["taji-gex.curve"]!.map((row) => ({ ...row, knowable_utc: NOW - 600 })),
  });

/** SPX 5m with a layer off for each reason: `taji-gex.profile`'s module refused (422, the looped draft), `outsider.heavy`
 *  over the GPU budget once about 90 frames are drawn (a pan), `outsider.slow` built past 50 ms; `GEX levels` draws as it does. */
const layerOff = (): Tree => ({
  ...layersChart(
    [
      GEX_LAYERS[0]!,
      GEX_PROFILE_SHADED,
      { id: "0199a1b2-0000-7000-8000-0000000005f6", layer: "outsider.heavy", name: "Heavy", product: "outsider.levels", query: OUTSIDER_ASK, style: {}, shader: "ui/heavy.wgsl" },
      { id: "0199a1b2-0000-7000-8000-0000000005f7", layer: "outsider.slow", name: "Slow", product: "outsider.levels", query: OUTSIDER_ASK, style: {} },
    ],
    [GEX_PLUGIN, OUTSIDER_PLUGIN],
    { ...GEX_PRODUCTS, ...OUTSIDER_ROWS },
  ),
  "plugin/taji-gex/shader/profile": LOOPED,
  ...OUTSIDER_TREE,
});

/** SPX 5m over one session, `taji-gex`'s levels, profile and curve drawn as layers off mock reads, `gex_net` in its strip with its card and `gex_expiries` in its own with its bars; `mock/app/gex.ts` adds the scripts' plugin badge. */
function gexScene(layers = GEX_LAYERS): Tree {
  const tree = layersChart(layers, [GEX_PLUGIN], GEX_PRODUCTS);
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as { indicators: Indicator[] };
  const meta: Meta = { name: "GEX net", definition: "gex_net@1", legend: [], levels: [{ title: "Zero gamma", value: 0, color: "#787b86", line: "dashed" }], fills: [], show: SHOWN, precision: 2 };
  const entry: Indicator = { id: GEX_NET_ID, name: "net", pane: "subplot", color: null, kind: "line", style: "line", meta: { ...meta, drawings: { lines: [], tables: [], cards: [GEX_NET_CARD] } }, plot: { title: "Net", color: "#6494f2", offset: 0, width: 2, visible: true }, v: NET_SERIES };
  const panel: Indicator = {
    id: GEX_EXPIRIES_ID,
    name: "",
    valueless: true,
    pane: "subplot",
    color: null,
    kind: "line",
    style: "line",
    meta: { name: "GEX expiries", definition: "gex_expiries@1", legend: [], levels: [], fills: [], show: SHOWN, drawings: { lines: [], tables: [], bars: GEX_EXPIRIES_BARS } },
    plot: { title: "GEX expiries", color: "", offset: 0, width: 1, visible: true },
    v: GEX_ROWS.map(() => null),
  };
  return {
    ...tree,
    [`${chart}/series`]: { ...bars, indicators: [entry, panel, ...bars.indicators] },
    [`${chart}/indicators/${GEX_EXPIRIES_ID}`]: { id: GEX_EXPIRIES_ID, node: `${chart}/indicators/${GEX_EXPIRIES_ID}`, definition: { id: "gex_expiries@1", params: {}, source: "GEX expiries", pane: "subplot" }, series: [] },
    [`${chart}/indicators/${GEX_NET_ID}`]: { id: GEX_NET_ID, node: `${chart}/indicators/${GEX_NET_ID}`, definition: { id: "gex_net@1", params: {}, source: "GEX net", pane: "subplot" }, series: ["net"] },
    ...withCustoms(tree, customRow("gex_net", "GEX net", {}, [{ name: "net", title: "Net", kind: "line", color: "#6494f2" }]), customRow("gex_expiries", "GEX expiries", {}, [], "subplot")),
  };
}

/** `taji-orderflow` on ESZ26 1m: a recorded span of seconds ending at NOW, a book 100 levels a side of the touch, 4 prints a second. */
export const HEAT_BASE: HeatSpec = { seed: 7, mid0: 6030, tick: 0.25, half: 100, from: NOW - 90 * 60, to: NOW, gaps: [], shut: [], rate: 4 };
/** The recorder down for six minutes. */
export const HEAT_GAP: HeatSpec = { ...HEAT_BASE, gaps: [[NOW - 40 * 60, NOW - 34 * 60]] };
/** The 23 hours of ES's Globex day ending at NOW: 24 hours less the 17:00 to 18:00 ET halt (21:00 UTC). A day is too many rows to hold: its nodes carry `heat`, and a read is made from it. */
const HEAT_DAY: HeatSpec = { ...HEAT_BASE, from: NOW - 24 * 3600, shut: [[Date.UTC(2026, 8, 29, 21) / 1000, Date.UTC(2026, 8, 29, 22) / 1000]] };
const heatChart = (spec: HeatSpec) => ({ symbol: "ESZ26", timeframe: "1m", rows: heatBars(spec), spec: { ...EQUITY, class: "future", tick: 0.25, multiplier: 50 } as Spec });
const HEAT_LAYERS: LayerBinding[] = [
  { id: "0199a1b2-0000-7000-8000-0000000005c1", layer: "taji-orderflow.liquidity", name: "Liquidity", product: "taji-orderflow.depth", query: "symbols=future:ESZ26", style: {} },
  { id: "0199a1b2-0000-7000-8000-0000000005c2", layer: "taji-orderflow.prints", name: "Prints", product: "taji-orderflow.prints", query: "symbols=future:ESZ26", style: {} },
];

/** ESZ26 1m with the heatmap (and, with `bubbles`, the trade bubbles over it) at `style`, the price scale locked about the last bars so the book's walls above and below stay in frame. */
function heatScene(spec: HeatSpec, style: Record<string, unknown> = {}, bubbles = false): Tree {
  const on = heatChart(spec);
  const lazy = spec.to - spec.from > 3 * 3600;
  const read = (rows: () => Record<string, unknown>[]) => (lazy ? { rows: [], heat: spec } : { rows: rows() });
  const tree = layersChart(
    [{ ...HEAT_LAYERS[0]!, style }, ...(bubbles ? [HEAT_LAYERS[1]!] : [])],
    [HEAT_PLUGIN],
    {
      "taji-orderflow.depth": read(() => heatDepth(spec, spec.from, spec.to)),
      ...(bubbles ? { "taji-orderflow.prints": read(() => heatPrints(spec, spec.from, spec.to)) } : {}),
    },
    on,
  );
  // The 960x600 plot's size, as `layerScene` locks its scale by.
  const [plotW, plotH] = [606, 397];
  const end = on.rows.length - 1 + RIGHT_PAD;
  const i0 = Math.max(0, end - plotW / DEFAULT_SPACING);
  const seen = on.rows.slice(Math.ceil(i0));
  const [lo, hi] = [Math.min(...seen.map((r) => r.l)), Math.max(...seen.map((r) => r.h))];
  const [fit0, fit1] = fitted("linear", lo, hi);
  const centre = (fit0 + fit1) / 2;
  const half = (hi - lo) / 2 + Math.max((hi - lo) * 0.6, 6);
  const view = `desk/${DESK}/chart/1/view`;
  tree[view] = { ...(tree[view] as Record<string, unknown>), price_range: { low: String(centre - half), high: String(centre + half) }, ratio: ratioOf(i0, end, centre - half, centre + half, plotW, plotH) };
  return tree;
}

/** The footprint's chart: ESZ26 5m over the 150 minutes ending at NOW. */
const FOOT_SPEC: HeatSpec = { ...HEAT_BASE, from: NOW - 150 * 60 };
/** The bar whose feed dropped four prints, and the print of that bar it dropped them from. */
const FOOT_GAP_BAR = 16;
const FOOT_GAP_AT = 100;
/** The bars shown at a readable zoom, first to last: eleven about 56 px wide, in a stretch whose range leaves each price row 12 px or more. The first sits under the drawing strip. */
const FOOT_READ: [number, number] = [12, 22];

/**
 * `spec`'s 1m bars folded to 5m and `taji-orderflow.footprint`'s per-second rows made from the same prints the bubbles draw: each print
 * of every fourth second (so a cell's size is three digits at most) kept inside its bar's high and low, summed per second and price by its side (0 unknown). A bar's volume is its rows' sum.
 * Four prints of `FOOT_GAP_BAR` from its `FOOT_GAP_AT`th are lost, and the next print's second says `gap` 4.
 */
function footprintData(spec: HeatSpec): { bars: Row[]; rows: Record<string, unknown>[] } {
  const bars: Row[] = [];
  for (const minute of heatBars(spec)) {
    const t = minute.t - (minute.t % 300);
    const last = bars.at(-1);
    if (last?.t === t) Object.assign(last, { h: Math.max(last.h, minute.h), l: Math.min(last.l, minute.l), c: minute.c, v: 0 });
    else bars.push({ ...minute, t, v: 0 });
  }
  const barOf = (ts_utc: number) => Math.floor((ts_utc - bars[0]!.t) / 300);
  const seconds = new Map<number, { at: Map<number, [number, number, number]>; gap: number }>();
  const counted = new Map<number, number>();
  let lost = 0;
  for (const print of heatPrints(spec, spec.from, spec.to)) {
    if (print.ts_utc % 4 !== 0) continue;
    const n = barOf(print.ts_utc);
    const k = counted.get(n) ?? 0;
    counted.set(n, k + 1);
    if (n === FOOT_GAP_BAR && k >= FOOT_GAP_AT && k < FOOT_GAP_AT + 4) {
      lost++;
      continue;
    }
    const second = seconds.get(print.ts_utc) ?? { at: new Map(), gap: 0 };
    seconds.set(print.ts_utc, second);
    second.gap += lost;
    lost = 0;
    const price = Math.min(bars[n]!.h, Math.max(bars[n]!.l, print.price));
    const sizes = second.at.get(price) ?? [0, 0, 0];
    sizes[print.side > 0 ? 0 : print.side < 0 ? 1 : 2] += print.size;
    second.at.set(price, sizes);
    bars[n]!.v += print.size;
  }
  const rows = [...seconds].map(([ts_utc, { at, gap }]) => {
    const prices = [...at.keys()].sort((a, b) => a - b);
    const side = (i: number) => prices.map((price) => at.get(price)![i]!);
    return { ts_utc, span_ms: 1000, price: prices, value: prices.map((price) => at.get(price)!.reduce((sum, size) => sum + size, 0)), buy: side(0), sell: side(1), unknown: side(2), gap };
  });
  return { bars, rows };
}
let foot: ReturnType<typeof footprintData> | undefined;
const footData = () => (foot ??= footprintData(FOOT_SPEC));

/** `HEAT_PLUGIN` with `taji-orderflow.footprint` and the `main` layer that draws it. */
const FOOT_PLUGIN = pluginRow("taji-orderflow", {
  layers: [...HEAT_PLUGIN.layers.map((one) => one.id), "taji-orderflow.footprint"],
  products: [...HEAT_PLUGIN.products.map((one) => one.product), "taji-orderflow.footprint"],
});
const FOOT_LAYER: LayerBinding = { id: "0199a1b2-0000-7000-8000-0000000005c3", layer: "taji-orderflow.footprint", name: "Footprint", product: "taji-orderflow.footprint", query: "symbols=future:ESZ26", style: {} };

/**
 * ESZ26 5m with the footprint on its `main` slot (`under`: the heatmap behind it and the bubbles above), the view on the bars
 * `read` names or all 30. A window reaching the last bar takes the default margin of 10.5 bars, so `read` stops short of it.
 */
function footprintScene(read: [number, number] | null, under = false): Tree {
  const { rows, bars } = footData();
  const tree = layersChart(
    under ? [HEAT_LAYERS[0]!, FOOT_LAYER, HEAT_LAYERS[1]!] : [FOOT_LAYER],
    [FOOT_PLUGIN],
    { "taji-orderflow.footprint": rows, ...(under ? { "taji-orderflow.depth": { rows: [], heat: FOOT_SPEC }, "taji-orderflow.prints": { rows: [], heat: FOOT_SPEC } } : {}) },
    { ...heatChart(FOOT_SPEC), timeframe: "5m", rows: bars },
  );
  const view = `desk/${DESK}/chart/1/view`;
  const [first, last] = read ? [bars[read[0]]!.t - 150, bars[read[1]]!.t + 150] : [bars[0]!.t - 150, bars.at(-1)!.t];
  return { ...tree, [view]: { ...(tree[view] as object), visible_range: { start_utc: first, end_utc: last } } };
}

/** The docs home's order-flow loop (`film/plugins.ts`): ESZ26's book a second, prints and best bid and ask, repeating every
 *  `period` (`FLOW_BARS` minutes), recorded from half an hour before the period ending at `FLOW_NOW`; the reel adds a minute a
 *  beat past it, so a whole period on the chart has scrolled by and the plot is back where it began. `FLOW_NOW` is 10:00 ET:
 *  the take's clock runs in regular hours, and its book, 130 levels a side, fills the plot's every price, so no halt, reopening
 *  or shading of the bars before 09:30 shows mid-loop. Its prints are
 *  few enough that the bubbles' read holds the whole take under the layer's 8,000 rows: past that, each bar the reel adds
 *  rereads the view, faster than the read can finish. */
export const FLOW_BARS = 240;
export const FLOW_NOW = Date.UTC(2026, 8, 30, 14) / 1000;
export const FLOW_SPEC: HeatSpec = { ...HEAT_BASE, seed: 11, half: 130, from: FLOW_NOW - FLOW_BARS * 60 - 1800, to: FLOW_NOW, rate: 0.25, period: FLOW_BARS * 60 };

/** ESZ26 1m under the heatmap on the slate ramp, the trade bubbles and the best bid and ask stepped in place of the candles,
 *  its last `FLOW_BARS` bars in view and the price scale locked about them, so the reel's minutes scroll the plot and nothing
 *  rescales. A period's book is too many rows to hold: its depth and prints nodes carry `heat`. */
function flowScene(): Tree {
  const on = heatChart(FLOW_SPEC);
  const tree = layersChart(
    [{ ...HEAT_LAYERS[0]!, style: { ramp: "slate", scale: "sqrt", lower_percentile: 40 } }, { ...HEAT_LAYERS[1]!, style: { min_size: 70 } }, { id: "0199a1b2-0000-7000-8000-0000000005c4", layer: "taji-orderflow.bbo", name: "Best bid and ask", product: "taji-orderflow.bbo", query: "symbols=future:ESZ26", style: {} }],
    [HEAT_PLUGIN],
    { "taji-orderflow.depth": { rows: [], heat: FLOW_SPEC }, "taji-orderflow.prints": { rows: [], heat: FLOW_SPEC }, "taji-orderflow.bbo": heatDepth(FLOW_SPEC, FLOW_SPEC.from, FLOW_SPEC.to).map(({ ts_utc, bid, ask }) => ({ ts_utc, bid, ask })) },
    on,
  );
  const seen = on.rows.slice(-FLOW_BARS);
  const [lo, hi] = [Math.min(...seen.map((r) => r.l)), Math.max(...seen.map((r) => r.h))];
  const view = `desk/${DESK}/chart/1/view`;
  const was = tree[view] as { settings?: object };
  tree[view] = { ...was, visible_range: { start_utc: seen[0]!.t, end_utc: seen.at(-1)!.t }, price_range: { low: String(lo - 4), high: String(hi + 4) } };
  return loopLook(tree, { body: false, border: false, wick: false, last_value: false, last_line: false, countdown: false });
}

/** A docs-home loop's chart settings: no candle-change words in the legend, its layers folded to one line. */
const LOOP_LOOK = { bar_change: false, indicators_folded: true };
const loopLook = (tree: Tree, settings: object): Tree => {
  const view = `desk/${DESK}/chart/1/view`;
  const was = tree[view] as { settings?: object };
  return { ...tree, [view]: { ...was, settings: { ...was.settings, ...LOOP_LOOK, ...settings } } };
};

/** The docs home's GEX loop: SPX 5m under `taji-gex`'s levels, strike profile and curve, the reel moving the forming bar. */
const gexLoop = (): Tree => loopLook(layersChart(GEX_LAYERS, [GEX_PLUGIN], GEX_PRODUCTS), {});

/** The docs home's dark pool loop: SPY 1m for the 50 minutes to NOW, a block printed off-exchange every few minutes (`DARK.prints`),
 *  their notional by price docked at the axis; the reel moves the forming bar (`DARK.bar`) and reports blocks into the minutes before it. */
const darkBars = walk(50, 60, 672, 2.4, 0.01).map((row, i, all) => (i === all.length - 1 ? { ...row, closed: false } : row));
export const darkPrint = (price: number, k: number, at: number) => {
  const size = 1_600 + ((k * 7919) % 9) * 1_400;
  return { ts_utc: Math.floor(at), ts_ms: Math.round(at * 1000), price, size, notional: price * size, side: 0 };
};
export const DARK = {
  prints: darkBars.slice(0, -1).flatMap((bar, i) => (i % 3 === 1 || i % 7 === 4 ? [darkPrint(Number((bar.l + (bar.h - bar.l) * ((i * 0.618) % 1)).toFixed(2)), i, bar.t + 20 + ((i * 13) % 30))] : [])),
  bars: darkBars,
  bar: darkBars.at(-1)!,
};
/** `taji-darkpool.levels`' row over `prints`: their notional summed by price, at the newest one's second. */
/** The off-exchange levels of `prints` as of second `at` (the newest print's by default). */
export const darkLevels = (prints: typeof DARK.prints, at = prints.at(-1)!.ts_utc) => {
  const by = new Map<number, number>();
  for (const one of prints) by.set(Number(one.price.toFixed(1)), (by.get(Number(one.price.toFixed(1))) ?? 0) + one.notional);
  const price = [...by.keys()].sort((a, b) => a - b);
  return { ts_utc: at, price, value: price.map((p) => by.get(p)!) };
};
const DARK_PLUGIN = pluginRow("taji-darkpool", { layers: ["taji-darkpool.prints", "taji-darkpool.levels"], products: ["taji-darkpool.prints", "taji-darkpool.levels"] });
const darkLoop = (): Tree =>
  loopLook(
    layersChart(
      [
        { id: "0199a1b2-0000-7000-8000-0000000005d1", layer: "taji-darkpool.prints", name: "Off-exchange prints", product: "taji-darkpool.prints", query: "symbols=equity:SPY", style: { min_size: 1 } },
        { id: "0199a1b2-0000-7000-8000-0000000005d2", layer: "taji-darkpool.levels", name: "Off-exchange levels", product: "taji-darkpool.levels", query: "symbols=equity:SPY", style: {} },
      ],
      [DARK_PLUGIN],
      { "taji-darkpool.prints": DARK.prints, "taji-darkpool.levels": [darkLevels(DARK.prints)] },
      { symbol: "SPY", timeframe: "1m", rows: darkBars, spec: EQUITY },
    ),
    {},
  );

/** The docs home's sector loop's members of `$SPX`, by sector: symbol and index weight, %. Their figures are made up. */
const SECTOR_LOOP: [string, [string, number][]][] = [
  ["Information Technology", [["NVDA", 7.2], ["AAPL", 7], ["MSFT", 6.6], ["AVGO", 2.4], ["ORCL", 0.9], ["CRM", 0.6], ["AMD", 0.6], ["CSCO", 0.5], ["ADBE", 0.4]]],
  ["Communication Services", [["GOOGL", 4], ["META", 2.8], ["NFLX", 0.8], ["TMUS", 0.5], ["DIS", 0.4]]],
  ["Consumer Discretionary", [["AMZN", 4.1], ["TSLA", 2], ["HD", 0.8], ["MCD", 0.5], ["BKNG", 0.4], ["NKE", 0.2]]],
  ["Financials", [["BRK.B", 1.7], ["JPM", 1.5], ["V", 1.1], ["MA", 0.9], ["BAC", 0.6], ["WFC", 0.5], ["GS", 0.4]]],
  ["Health Care", [["LLY", 1.4], ["UNH", 0.8], ["JNJ", 0.8], ["ABBV", 0.7], ["MRK", 0.5], ["TMO", 0.4]]],
  ["Industrials", [["GE", 0.6], ["CAT", 0.5], ["RTX", 0.4], ["UBER", 0.4], ["HON", 0.3], ["UNP", 0.3]]],
  ["Consumer Staples", [["WMT", 0.9], ["COST", 0.8], ["PG", 0.7], ["KO", 0.5], ["PEP", 0.4]]],
  ["Energy", [["XOM", 0.9], ["CVX", 0.5], ["COP", 0.3]]],
  ["Utilities", [["NEE", 0.3], ["SO", 0.2], ["DUK", 0.2]]],
  ["Real Estate", [["PLD", 0.2], ["AMT", 0.2], ["EQIX", 0.15]]],
  ["Materials", [["LIN", 0.4], ["SHW", 0.15], ["FCX", 0.1]]],
];
/** The sector loop's beats: each member's change runs one period over them, so the last beat's map is the first's. */
export const SECTOR_BEATS = 10;
/** `get/constituents` at beat `k`: each member's day change a slow swing about a figure of its own, its sector's lean in it. */
export function sectorRows(k: number): Record<string, unknown>[] {
  return SECTOR_LOOP.flatMap(([sector, members], s) =>
    members.map(([symbol, weight], m) => {
      const pct = 1.1 * Math.sin(s * 2.1) + 0.9 * Math.sin(m * 1.7 + s) + 0.8 * Math.sin((2 * Math.PI * k) / SECTOR_BEATS + m * 0.9 + s * 1.3);
      const last = 40 + ((symbol.charCodeAt(0) * 37 + m * 91) % 460);
      return { symbol, name: `${symbol[0]}${symbol.slice(1).toLowerCase()} Inc.`, sector, industry: null, weight: String(weight), last: last.toFixed(2), change: ((last * pct) / 100).toFixed(2), change_pct: pct.toFixed(2), delayed: false, knowable_utc: NOW - 60, sources: ["weight", "sector", "last"].map((column) => ({ column, provider: "fixture" })) };
    }),
  );
}
/** The docs home's sector loop: the sector map alone on the desk. */
function sectorLoop(): Tree {
  return { ...canvasScene(stackOf([2]), [{ paneId: 2, kind: "taji-sectors.map" }], 2), "get/constituents": { rows: sectorRows(0) } };
}

/** ESZ26 daily with the footprint bound: a `main` layer reads nothing off a daily timeframe. */
const footprintDaily = (): Tree => layersChart([FOOT_LAYER], [FOOT_PLUGIN], { "taji-orderflow.footprint": [] }, { ...heatChart(FOOT_SPEC), timeframe: "D", rows: walk(120, 86_400, 6030, 80, 0.25) });

export type CheckLayer = {
  id: string;
  label: string;
  product: string;
  renderer: string;
  shader?: string | null;
  slot: string;
  streams: boolean;
  style?: unknown[];
};

export type CheckProduct = {
  product: string;
  description: string;
  shape?: string | null;
  model?: string | null;
  words?: unknown[];
  columns: { name: string; type?: string; unit?: string; estimated?: boolean; doc?: string; nullable?: boolean; fold?: string }[];
  spans?: string[];
};

export type CheckInput = {
  plugin: { id: string; version: string; name: string; layers: CheckLayer[]; products: CheckProduct[] };
  item: string;
  spots: [number, number][];
  rows: Record<string, Record<string, unknown>[]>;
  layers: string[];
};

/** A check's page clock, UTC s: just past its newest spot or row, where its fixture's world stands; the window reads a layer only to now. */
export function checkNow(input: CheckInput): number {
  let newest = -Infinity;
  for (const [t] of input.spots) newest = Math.max(newest, t);
  for (const rows of Object.values(input.rows)) for (const row of rows) newest = Math.max(newest, Number(row.ts_utc));
  return newest + 1;
}

/** One chart pane with `layer` alone bound at its default style, over 1-minute bars built from `input.spots`. */
export function layerScene(input: CheckInput, layer: string): Tree {
  const decl = input.plugin.layers.find((one) => one.id === layer);
  if (!decl) throw new Error(`no layer "${layer}" in ${input.plugin.id}`);
  const sep = input.item.indexOf(":");
  const cls = sep >= 0 ? input.item.slice(0, sep) : "equity";
  const symbol = sep >= 0 ? input.item.slice(sep + 1) : input.item;
  const spec: Spec = cls === "index" ? { ...EQUITY, class: "index", tick: 0.01, multiplier: null, qty_step: null, min_qty: null } : EQUITY;

  const barRows: Row[] = [];
  let prev: number | null = null;
  for (const [ts, spot] of [...input.spots].sort((a, b) => a[0] - b[0])) {
    const t = Math.floor(ts / 60) * 60;
    const o = prev ?? spot;
    const last = barRows.at(-1);
    if (last && last.t === t) {
      last.c = spot;
      last.h = Math.max(last.h, spot);
      last.l = Math.min(last.l, spot);
    } else {
      barRows.push({ t, o, h: Math.max(o, spot), l: Math.min(o, spot), c: spot, v: 0 });
    }
    prev = spot;
  }
  if (barRows.length === 0) throw new Error(`no spots for ${layer}`);

  const productDecl = input.plugin.products.find((one) => one.product === decl.product);
  const numCols = new Set((productDecl?.columns ?? []).filter((c) => c.type === "decimal" || c.type === "float" || c.type === "int").map((c) => c.name));
  const listNumCols = new Set((productDecl?.columns ?? []).filter((c) => c.type === "list<decimal>" || c.type === "list<float>" || c.type === "list<int>").map((c) => c.name));
  const toNum = (v: unknown) => (typeof v === "string" && v !== "" ? Number(v) : v);
  const productRows = (input.rows[decl.product] ?? []).map((row) => {
    const out: Record<string, unknown> = { ...row };
    for (const col of numCols) if (col in out) out[col] = toNum(out[col]);
    for (const col of listNumCols) if (Array.isArray(out[col])) out[col] = (out[col] as unknown[]).map(toNum);
    return out;
  });

  // A cells row's `step` is a cell's height in price, not a level.
  const priceCols = (productDecl?.columns ?? []).filter((c) => c.unit === "price" && !(productDecl?.shape === "cells" && c.name === "step")).map((c) => c.name);
  const barLo = Math.min(...barRows.map((b) => b.l));
  const barHi = Math.max(...barRows.map((b) => b.h));
  let lo = barLo;
  let hi = barHi;
  const pushPrice = (v: unknown) => {
    if (v === null || v === undefined || v === "") return;
    const n = Number(v);
    if (Number.isFinite(n)) {
      if (n < lo) lo = n;
      if (n > hi) hi = n;
    }
  };
  for (const row of productRows) {
    for (const col of priceCols) {
      const val = row[col];
      if (Array.isArray(val)) val.forEach(pushPrice);
      else pushPrice(val);
    }
  }
  // A `main` layer's cells need the height too: its prices are padded by a tenth of their span, not half a percent of the price.
  const main = decl.slot === "main";
  const pad = main ? (hi - lo) * 0.1 : Math.max((hi - lo) * 0.05, Math.abs((lo + hi) / 2) * 0.005);
  const [wantLo, wantHi] = [lo - pad, hi + pad];
  // Pane.tsx ignores view.price_range on render; view.ratio locks the real price scale about the bars' auto-fit centre
  // across the 960x600 chart plot (606x397) so every unit="price" value stays in frame even when bars span a narrow band.
  // A dock layer's prices never drive it: the pane fits the
  // candles and clips the strikes past them.
  const [plotW, plotH] = [606, 397];
  const [fit0, fit1] = fitted("linear", barLo, barHi);
  const centre = (fit0 + fit1) / 2;
  const half = Math.max(centre - wantLo, wantHi - centre);
  // And the width: the window spans the fixture's bars alone, from the first bar's left edge to just short of the last bar
  // (a window reaching it takes the default right margin), so its numbers fit.
  const end = main ? barRows.length - 1 - 1 / 60 : Math.max(barRows.length - 1, 1) + RIGHT_PAD;
  const i0 = main ? -0.5 : Math.max(0, end - plotW / DEFAULT_SPACING);
  const ratio = ratioOf(i0, end, centre - half, centre + half, plotW, plotH);

  const tree = chartScene(symbol, "1m", barRows, spec, []);
  const chart = `desk/${DESK}/chart/1`;
  const chartBars = tree[`${chart}/series`] as { indicators: Indicator[] };
  const chartView = tree[`${chart}/view`] as Record<string, unknown>;
  const layout = tree[`desk/${DESK}/layout`] as LayoutNode;
  layout.panes[0]!.symbol = input.item;
  const id = "0199a1b2-0000-7000-8000-0000000005f1";
  const indicator: Indicator = {
    id,
    name: "",
    valueless: true,
    pane: "overlay",
    color: null,
    kind: "line",
    style: "line",
    meta: { name: decl.label, definition: decl.id, legend: [], levels: [], fills: [], show: SHOWN, reads: [{ product: decl.product, query: `symbols=${input.item}` }] },
    plot: { title: decl.label, color: "", offset: 0, width: 1, visible: true },
    v: barRows.map(() => null),
  };
  const result: Tree = {
    ...tree,
    [`${chart}/view`]: {
      ...chartView,
      symbol: input.item,
      ...(decl.slot === "dock" ? {} : { price_range: { low: String(wantLo), high: String(wantHi) }, ratio }),
      ...(main ? { visible_range: { start_utc: barRows[0]!.t - 30, end_utc: barRows.at(-1)!.t - 1 } } : {}),
    },
    [`${chart}/series`]: { ...chartBars, indicators: [indicator] },
    [`${chart}/indicators/${id}`]: { id, node: `${chart}/indicators/${id}`, definition: { id: decl.id, params: { style: {} }, source: decl.label, pane: "overlay" }, series: [] },
    [`get/${decl.product}`]: { rows: productRows },
    plugins: [{ ...stubPlugin(input.plugin.id, input.plugin.name, input.plugin.version), ...input.plugin }],
  };
  itemizeTree(result);
  return result;
}

const CRYPTO: Spec = { ...EQUITY, class: "crypto", tick: null, qty_step: null, min_qty: null };
const ZN: Spec = { ...EQUITY, class: "future", tick: 1 / 64, multiplier: 1000, price_format: "32nds" };
/** A roll whose root lists no contract: the kernel answers `trades_as: null` and why. */
const ROLL: Spec = { ...EQUITY, class: "future", tick: 0.25, multiplier: 50, trades_as: null, trades_as_why: "tradestation lists no contract of ES" };
/** `@NQ`, its contract read: NQZ26. */
const NQ_ROLL: Spec = { ...EQUITY, class: "future", tick: 0.25, multiplier: 20, trades_as: { Future: { root: "NQ", year: 2026, month: 12 } } };
/** `@NQ` on a provider with no continuous history: the pane charts NQZ26 under its own name. */
const NQ_CHARTED: Spec = { ...NQ_ROLL, charted: { Future: { root: "NQ", year: 2026, month: 12 } } };
/** `@NQ` whose provider has stated no contract: refused, with its reason. */
const NQ_REFUSED: Spec = { ...NQ_ROLL, trades_as: null, trades_as_why: "yahoo states no contract NQ=F trades as" };
/** `@NQ`, its contract still being read: `trades_as` absent. */
const NQ_READING: Spec = { ...EQUITY, class: "future", tick: 0.25, multiplier: 20 };

/** ZNZ26 on 1h around 110'16, placed so the pointer resting on the axis's middle reads 110'16.5, a tick over the range's centre. */
function treasuryScene(): Tree {
  const rows = walk(200, 3600, 110.5, 0.4, 1 / 64);
  const centre = (Math.min(...rows.map((r) => r.l)) + Math.max(...rows.map((r) => r.h))) / 2;
  const shift = Math.round((110 + 16 / 32 - centre) * 64) / 64;
  return chartScene(
    "ZNZ26",
    "1h",
    rows.map((r) => ({ ...r, o: r.o + shift, h: r.h + shift, l: r.l + shift, c: r.c + shift })),
    ZN,
    [],
  );
}

/** AAPL daily over four years, 40 to about 230: a range whose log scale reads unlike its linear one. The held 100 and the working stop stay. */
function growthScene(): Tree {
  const n = 1000;
  const weekend = (t: number) => [0, 6].includes(new Date(t * 1000).getUTCDay());
  const rows = walk(n, 86_400, 0, 0, 0.01, weekend).map((row, i) => {
    const trend = 40 * Math.exp((Math.log(230 / 40) * i) / (n - 1)) * (1 + 0.06 * Math.sin(i / 23) + 0.03 * Math.sin(i / 7));
    const o = Number((trend * (1 - 0.01 * Math.sin(i * 1.3))).toFixed(2));
    const c = Number(trend.toFixed(2));
    const reach = trend * (0.008 + 0.01 * Math.abs(Math.sin(i * 0.9)));
    return { ...row, o, c, h: Number((Math.max(o, c) + reach).toFixed(2)), l: Number((Math.min(o, c) - reach).toFixed(2)) };
  });
  const orders = `trading/${PAPER}/orders`;
  return { ...chartScene("AAPL", "D", rows, EQUITY, []), [orders]: deskScene("paper", 0)[orders] };
}

/** Two AAPL panes side by side, 5m and D, symbol and crosshair sync on. */
function syncScene(): Tree {
  const tree = deskScene("paper", 0);
  const weekend = (t: number) => [0, 6].includes(new Date(t * 1000).getUTCDay());
  // Daily bars start at midnight ET, as the venue stamps them.
  const rows = walk(90, 86_400, 182, 6, 0.01, weekend).map((row) => ({ ...row, t: row.t + 4 * 3600 }));
  const [one, two] = [`desk/${DESK}/chart/1`, `desk/${DESK}/chart/2`];
  const layout: LayoutNode = {
    layout: {
      kind: "tree",
      value: {
        root: { split: { id: 3, dir: "row", at: 12, a: { stack: { panes: [1], active: 1 } }, b: { stack: { panes: [2], active: 2 } } } },
        focused: 1,
      },
    },
    popup: null,
    chart_pane_id: 1,
    sync: { symbol: true, interval: false, crosshair: true },
    panes: [
      { paneId: 1, kind: "chart", symbol: "AAPL", timeframe: "5m" },
      { paneId: 2, kind: "chart", symbol: "AAPL", timeframe: "D" },
    ],
  };
  return {
    ...tree,
    [`desk/${DESK}/layout`]: layout,
    [`${two}/view`]: {
      ...(tree[`${one}/view`] as Record<string, unknown>),
      timeframe: "D",
      visible_range: null,
      bar_count: rows.length,
      price_range: { low: String(Math.min(...rows.map((r) => r.l))), high: String(Math.max(...rows.map((r) => r.h))) },
    },
    [`${two}/series`]: {
      ...(tree[`${one}/series`] as Record<string, unknown>),
      count: rows.length,
      extent: { first_utc: rows[0]!.t, last_utc: rows.at(-1)!.t },
      rows,
    },
    [`${two}/objects`]: [],
  };
}

/** `chart-delayed`'s pane on simulated SIMAI bars beside a live AAPL pane, each over 520 wide so its legend chip is words, not a dot. */
function simulatedScene(): Tree {
  const tree = deskScene("paper", 15);
  const live = deskScene("paper", 0);
  const [one, two] = [`desk/${DESK}/chart/1`, `desk/${DESK}/chart/2`];
  const layout: LayoutNode = {
    layout: {
      kind: "tree",
      value: {
        root: { split: { id: 3, dir: "row", at: 12, a: { stack: { panes: [1], active: 1 } }, b: { stack: { panes: [2], active: 2 } } } },
        focused: 1,
      },
    },
    popup: null,
    chart_pane_id: 1,
    sync: { symbol: false, interval: false, crosshair: true },
    panes: [
      { paneId: 1, kind: "chart", symbol: "SIMAI", timeframe: "5m" },
      { paneId: 2, kind: "chart", symbol: "AAPL", timeframe: "5m" },
    ],
  };
  return {
    ...tree,
    [`desk/${DESK}/layout`]: layout,
    [`${one}/view`]: { ...(tree[`${one}/view`] as Record<string, unknown>), symbol: "SIMAI" },
    [`${one}/series`]: { ...(tree[`${one}/series`] as Record<string, unknown>), source: "synthetic" },
    [`${two}/view`]: live[`${one}/view`],
    [`${two}/series`]: live[`${one}/series`],
    [`${two}/objects`]: [],
  };
}

/** Two AAPL buy limits ten cents apart, their pills stacked rather than overlapping. */
function twoOrdersScene(): Tree {
  const tree = deskScene("paper", 0);
  const orders = tree[`trading/${PAPER}/orders`] as Record<string, unknown>[];
  const limit = (n: number, price: string, qty: string) => ({
    ...orders[0]!,
    intent_id: `0199a1b2-0000-7000-8000-00000000058${n}`,
    intent: { kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Buy", qty, entry: { Limit: price }, tif: "Day" } } },
    limit_now: price,
    stop_now: null,
    price_now: price,
    resting_qty: qty,
  });
  return { ...tree, [`trading/${PAPER}/orders`]: [limit(1, "183.50", "50"), limit(2, "183.40", "25")] };
}

const NFLX_CALL = "NFLX261120C00082500";

/** `twoOrdersScene` holding an NFLX call and a TSLA loss of four figures beside the AAPL shares. */
function bookExitsScene(): Tree {
  const tree = twoOrdersScene();
  const at = `trading/${PAPER}/account`;
  const account = tree[at] as { positions: unknown[] };
  const call = { symbol: NFLX_CALL, net: "2", basis: "3.10", venue_held: false, mark: "2.85", unrealized: "-50.00", pct: "-8.06", ticks: "-25", pnl_per_point: "200", tick: "0.01", desk_id: null };
  const tsla = { symbol: "TSLA", net: "50", basis: "250.00", venue_held: false, mark: "225.00", unrealized: "-1250.00", pct: "-10.00", ticks: "-2500", pnl_per_point: "50", tick: "0.01", desk_id: null };
  return { ...tree, [at]: { ...account, positions: [...account.positions, call, tsla] } };
}

/** `venueHeldScene` with a second paper account holding the same book: the chart and the panel draw both, each row naming its account. */
function allBookScene(): Tree {
  const tree = venueHeldScene();
  const second = "alpaca_paper_000014";
  const link = tree.link as { accounts: { id: string }[] };
  const row = link.accounts.find((one) => one.id === PAPER)!;
  const copies = Object.entries(tree)
    .filter(([path]) => path.startsWith(`trading/${PAPER}/`))
    .map(([path, node]) => [path.replace(PAPER, second), node]);
  // The chart keys every account's orders by id, so the copies take their own.
  const orders = (tree[`trading/${PAPER}/orders`] as Record<string, unknown>[]).map((one) => ({
    ...one,
    ...(typeof one.intent_id === "string" && { intent_id: one.intent_id.replace(/.{4}$/, "a001") }),
    ...(typeof one.order_id === "string" && { order_id: `${one.order_id}-b` }),
  }));
  return {
    ...tree,
    ...Object.fromEntries(copies),
    [`trading/${second}/orders`]: orders,
    // The sim row stays bound beside them, stating no balance.
    link: {
      ...link,
      accounts: [...link.accounts.map((one) => (one.id === "taji_sim" ? { ...one, alias: "Taji Sim" } : one)), { ...row, id: second, alias: "Alpaca paper ····000010", tail: "000010" }],
    },
  };
}

/** The first working limit of `twoOrdersScene` (Buy 50 AAPL at 183.50) under a seated draft that replaces it: a pair added, or turned market at the spot. */
function replacingScene(order_type: "limit" | "market"): Tree {
  const tree = twoOrdersScene();
  const [order] = tree[`trading/${PAPER}/orders`] as { intent_id: string }[];
  const market = order_type === "market";
  const price = market ? "185.22" : "183.50";
  const pairs = market ? [] : [{ take: "185.00", stop: "182.80", qty: "50" }];
  return {
    ...tree,
    [`trading/${PAPER}/draft`]: {
      rev: SHOWN_REV,
      symbol: "AAPL",
      price,
      spot: "185.22",
      qty: "50",
      side: "Buy",
      order_type,
      trail: null,
      pairs,
      risk_budget: null,
      notional: null,
      tif: "DAY",
      session: "regular",
      object: null,
      replaces: order!.intent_id,
    } satisfies DraftNode & { replaces: string },
    [`trading/${PAPER}/ticket`]: {
      staged: true,
      rev: SHOWN_REV,
      header: `AAPL · Buy ${order_type}`,
      class: "Equity",
      prices: { entry: price, ...priced(Number(price), pairs.map((pair) => ({ take: pair.take, stop: pair.stop, qty: "50" })), 50, shares(PAPER_EQUITY)), funds_pct: "5.65" },
      order_type,
      trail: null,
      route: { account: PAPER, alias: "Alpaca paper ····LE01", live: false, rule: "auto", why: "lowest fee: $0 on this order, files.alpaca.markets/disclosures/library/BrokFeeSched.pdf 2026-09-17", fee: "0" },
      stats: [
        { label: "Quantity", value: "50 shares", basis: "the working order's 50 shares" },
        ...(market
          ? []
          : [
              { label: "Risk to stop", value: "$35.00", basis: "50 shares × 0.70 per share to stop 182.80" },
              { label: "Reward to take", value: "$75.00", basis: "50 shares × 1.50 per share to take 185.00" },
            ]),
        { label: "Notional", value: "$9,261.00", basis: "50 shares × the 185.22 you saw" },
      ],
      disposition: { chip: "ADVISORY · CLEAR", tone: "ok", note: "50 shares, nothing refuses it" },
      drops: null,
      notice: null,
      send: market ? "Replace — Buy 50 AAPL market · TP 185.00 · SL 182.80" : `Replace — Buy 50 AAPL limit ${price} · TP 185.00 · SL 182.80`,
      can_send: true,
    } satisfies TicketNode,
  };
}

/** The paper book whose venue reads have failed for six minutes, also rate limited, last read before. */
function staleBookScene(): Tree {
  const tree = deskScene("paper", 0);
  const account = `trading/${PAPER}/account`;
  const iso = (t: number) => new Date(t * 1000).toISOString();
  return {
    ...tree,
    [account]: {
      ...(tree[account] as object),
      as_of: iso(NOW - 7 * 60),
      paused_until: iso(NOW + 60),
      refresh_failed: { at: iso(NOW - 6 * 60), why: "provider: 503 Service Unavailable" },
    },
  };
}

/** An order of ours as its node reads: the desk's working stop's shape on another kind, state and price. */
function ours(id: string, kind: Record<string, unknown>, state: string, price: string | null, patch: Record<string, unknown> = {}): Record<string, unknown> {
  const [stop] = deskScene("paper", 0)[`trading/${PAPER}/orders`] as Record<string, unknown>[];
  const body = Object.values(kind)[0] as { qty: string };
  return {
    ...stop!,
    intent_id: id,
    intent: { source: "Human", kind },
    state,
    line_state: state === "Acked" ? "WORKING" : null,
    limit_now: price,
    stop_now: null,
    price_now: price,
    resting_qty: state === "Acked" ? body.qty : null,
    ...patch,
  };
}

const AGENT = { Agent: "taji-agent" };
const equity = (symbol: string, side: string, qty: string, entry: unknown, tif = "Day") => ({
  Order: { instrument: { Equity: { symbol } }, side, qty, entry, tif },
});

/** The kernel's `events` row for one order outcome on the paper row, the fields a kind does not carry null. */
function outcomeRow(n: number, kind: string, title: string, patch: Record<string, unknown>): Record<string, unknown> {
  const { alias, brokerage, id } = root.link.accounts.find((row) => row.id === PAPER)!;
  return {
    seq: 1_000 + n,
    at_utc: NOW,
    kind,
    account: { id, alias, brokerage, tail: id.slice(-4), live: false },
    title,
    words: null,
    order: `0199a1b2-0000-7000-8000-0000000006${String(n).padStart(2, "0")}`,
    side: null,
    qty: null,
    price: null,
    stop: null,
    was: null,
    instrument: null,
    source: "Human",
    who: "you",
    sent_by: null,
    draft_rev: null,
    approval: null,
    venue: null,
    ...patch,
  };
}

/** The `events` node holding `rows`, framed by one `changed events` past a baseline of none. */
function eventsFrame(rows: Record<string, unknown>[]): { tree: Tree; frames: NonNullable<Scene["frames"]> } {
  const tree = deskScene("paper", 0);
  tree.events = { seq: 1_000, rows: [] };
  return { tree, frames: [{ event: "changed", path: "events", set: { events: { seq: 1_000 + rows.length, rows } } }] };
}

/** One notice of each kind on the paper desk: the agent's AAPL limit placed, a market buy filled, the stop repriced, the plan's Taji-held target dragged, a MSFT limit cancelled, a TSLA limit rejected, an NVDA place refused. */
function noticesScene(): { tree: Tree; frames: NonNullable<Scene["frames"]> } {
  const aapl = { Equity: { symbol: "AAPL" } };
  return eventsFrame([
    outcomeRow(2, "placed", "Limit order placed on AAPL", { side: "buy", qty: "50", price: "183.00", instrument: aapl, source: AGENT, who: "agent", sent_by: "agent" }),
    outcomeRow(3, "filled", "Market order executed on AAPL", { side: "buy", qty: "100", price: "182.14", instrument: aapl }),
    outcomeRow(5, "modified", "Stop order modified on AAPL", { side: "sell", qty: "100", price: "181.00", was: { price: "180.50", stop: null }, instrument: aapl }),
    outcomeRow(6, "modified", "TP1 modified on AAPL", { qty: "100", price: "186.20", was: { price: "185.80", stop: null }, instrument: aapl }),
    outcomeRow(7, "cancelled", "Limit order cancelled on MSFT", { side: "sell", qty: "20", price: "420.00", instrument: { Equity: { symbol: "MSFT" } } }),
    outcomeRow(8, "rejected", "Limit order rejected on TSLA", { side: "buy", qty: "10", instrument: { Equity: { symbol: "TSLA" } }, words: "insufficient buying power" }),
    outcomeRow(9, "rejected", "Limit order rejected on NVDA", { side: "buy", qty: "5", instrument: { Equity: { symbol: "NVDA" } }, words: "not tradable" }),
  ]);
}

/** The agent works a seven-rung AAPL buy ladder: seven placed notices, three shown. */
function noticesManyScene(): { tree: Tree; frames: NonNullable<Scene["frames"]> } {
  return eventsFrame(
    Array.from({ length: 7 }, (_, n) =>
      outcomeRow(10 + n, "placed", "Limit order placed on AAPL", { side: "buy", qty: "10", price: (184 - 0.1 * n).toFixed(2), instrument: { Equity: { symbol: "AAPL" } }, source: AGENT, who: "agent", sent_by: "agent" }),
    ),
  );
}

/** The kernel's `acted` row for an agent's desk write: the chat that acted (null from the user's own agent app) and its undo. */
const actedRow = (n: number, title: string, agent: { session: string; agent: string; name: string } | null, undo: { desk: string; seq: number } | null) =>
  outcomeRow(n, "acted", title, { account: null, order: null, source: null, who: "agent", agent, node: null, undo });

/** The kernel's `plugin` row: what `plugin` said, a notice only where it declares `notices` and its last was 30 s ago. */
const pluginEvent = (n: number, plugin: string, title: string, words: string, notice: boolean) =>
  outcomeRow(n, "plugin", title, { account: null, order: null, source: null, who: null, words, plugin, notice });

/** GEX's rows: a gamma flip on SPY as its notice, then its walls moving inside the 30 s, kept untoasted. */
function pluginNoticeScene(): { tree: Tree; frames: NonNullable<Scene["frames"]> } {
  return eventsFrame([
    pluginEvent(2, "taji-gex", "Gamma flip on SPY", "SPY crossed its flip at 5,412.50", true),
    pluginEvent(3, "taji-gex", "Walls moved on SPY", "Call wall 5,450, put wall 5,380", false),
  ]);
}

/** Claude Code's chat drew a line on the chart (Undo stands: no change came after it), set three alerts, then the user's own agent app added to the watchlist. */
function actedScene(): { tree: Tree; frames: NonNullable<Scene["frames"]> } {
  const claude = { session: "s1", agent: "claude", name: "Claude Code" };
  return eventsFrame([
    actedRow(2, "add annotation", claude, { desk: DESK, seq: 100_000 }),
    actedRow(3, "add alert", claude, null),
    actedRow(4, "add alert", claude, null),
    actedRow(5, "add alert", claude, null),
    actedRow(6, "add to watchlist", null, null),
  ]);
}

/** Thirty Alpaca trade ticks over the last minute ending at `last`, a tick either way, on the kernel's trades columns, each with `conditions`. */
function prints(symbol: string, last: number, tick: number, conditions: string[] = []): Record<string, unknown>[] {
  return Array.from({ length: 30 }, (_, i) => {
    const ns = (NOW - 2 * (29 - i)) * 1e9;
    const px = i === 29 ? last : Number((last + tick * Math.round(1.6 * Math.sin(i * 1.7))).toFixed(8));
    return {
      symbol,
      price: String(px),
      size: String(1 + ((i * 7) % 9)),
      exchange: null,
      conditions,
      ts_event: String(ns),
      ts_init: String(ns),
      delayed: false,
    };
  });
}

/** BTC/USD's DOM book on Alpaca paper: the last print, the best bid a cent under it and the best ask a cent over, twenty levels a side as Alpaca's orderbooks stream them (`book_row`), a cent apart with one in five missing: deep enough that 5 ticks a row sums several. */
const DOM_LAST = 83_220.25;
const DOM_ID = (n: number) => `0199a1b2-0000-7000-8000-0000000005${String(n).padStart(2, "0")}`;
const btc = (side: string, qty: string, entry: unknown) => ({ Order: { instrument: { Crypto: { pair: "BTC/USD" } }, side, qty, entry, tif: "Gtc" } });
function domScene(): Tree {
  const rows = walk(200, 300, DOM_LAST - 40, 40, 0.01).map((row, i, all) => (i === all.length - 1 ? { ...row, c: DOM_LAST, h: Math.max(row.h, DOM_LAST) } : row));
  return { ...chartScene("BTC/USD", "5m", rows, CRYPTO, []), ...bookAbout("BTC/USD", "crypto", DOM_LAST, "0.0021", (k) => Number((0.0012 + ((k * 7) % 11) * 0.0031).toFixed(4))) };
}

/** `symbol`'s book on Alpaca about the last print `last`, a cent a row, twenty levels a side with one in five missing, each `size(k)`; its prints, and its quote with the last's size `traded`. */
function bookAbout(symbol: string, cls: string, last: number, traded: string, size: (k: number) => number): Tree {
  const cent = (n: number) => Number((last + n * 0.01).toFixed(2));
  const side = (sign: number) =>
    Array.from({ length: 24 }, (_, k) => k)
      .filter((k) => k % 5 !== 3)
      .map((k) => ({ price: cent(sign * (k + 1)), size: size(k + (sign > 0 ? 3 : 0)) }));
  const [bids, asks] = [side(-1), side(1)];
  // The kernel's depth rows (`taji_brokerage::reference` depth): a row per level side, level 0 the best, Alpaca's `count` null.
  const level = (name: "bid" | "ask") => (one: { price: number; size: number }, k: number) => ({ symbol, ts_event: String(NOW * 1e9), ts_init: String(NOW * 1e9), side: name, level: k, price: String(one.price), size: String(one.size), count: null });
  return {
    "get/depth": { provider: "alpaca", rows: [...bids.map(level("bid")), ...asks.map(level("ask"))] },
    "get/trades": { provider: "alpaca", rows: prints(symbol, last, 0.01) },
    "get/quotes": quoteBody(
      symbol,
      cls,
      { price: String(last), size: traded },
      { bid: String(bids[0]!.price), ask: String(asks[0]!.price), bid_size: String(bids[0]!.size), ask_size: String(asks[0]!.size) },
      NOW,
    ),
  };
}

/** The DOM book with three orders of ours: a buy limit four cents under the last, a sell stop seven under it, and a buy limit a dollar under, off the ladder's foot. */
function domOrdersScene(): Tree {
  const tree = domScene();
  const at = (n: number) => (DOM_LAST + n * 0.01).toFixed(2);
  return {
    ...tree,
    [`trading/${PAPER}/orders`]: [
      ours(DOM_ID(1), btc("Buy", "0.01", { Limit: at(-4) }), "Acked", at(-4)),
      ours(DOM_ID(2), btc("Sell", "0.01", { Stop: at(-7) }), "Acked", at(-7), { limit_now: null, stop_now: at(-7) }),
      ours(DOM_ID(3), btc("Buy", "0.02", { Limit: at(-100) }), "Acked", at(-100)),
    ],
  };
}

/** The DOM's orders and a second buy limit, of 0.03, at the first's price: two chips on one row. */
function domStackedScene(): Tree {
  const tree = domOrdersScene();
  const orders = tree[`trading/${PAPER}/orders`] as unknown[];
  const at = (DOM_LAST - 0.04).toFixed(2);
  return { ...tree, [`trading/${PAPER}/orders`]: [...orders, ours(DOM_ID(4), btc("Buy", "0.03", { Limit: at }), "Acked", at)] };
}

/** The DOM book holding 0.01 BTC of ours, bought five cents under the last. */
function domPositionScene(): Tree {
  const tree = domScene();
  const account = `trading/${PAPER}/account`;
  const book = tree[account] as { positions: Record<string, unknown>[] };
  const held = { symbol: "BTC/USD", net: "0.01", basis: (DOM_LAST - 0.05).toFixed(2), venue_held: false, mark: String(DOM_LAST), unrealized: "-0.46", day_pnl: "1.28", pct: "0.00", ticks: null, pnl_per_point: "0.01", tick: null, desk_id: null };
  return { ...tree, [account]: { ...book, positions: [...book.positions, held] } };
}

/** AAPL on Alpaca: no depth for an equity, so the DOM reads the best bid and ask and their sizes off the quote. */
function domL1Scene(): Tree {
  const tree = deskScene("paper", 0);
  const last = (tree[`desk/${DESK}/chart/1/series`] as { rows: Row[] }).rows.at(-1)!.c;
  const at = (n: number) => (last + n * 0.01).toFixed(2);
  return {
    ...tree,
    "get/trades": {
      provider: "alpaca",
      rows: prints("AAPL", last, 0.01, ["@"]),
    },
    "get/quotes": quoteBody("AAPL", "equity", { price: String(last), size: "100" }, { bid: at(-1), ask: at(1), bid_size: "120", ask_size: "40" }),
  };
}

/** A working AAPL buy limit at 184.20 beside the held 100 and its plan: a 185.80 target and a 180.50 stop, both inside the drawn range. */
function planScene(): Tree {
  const tree = deskScene("paper", 0);
  const orders = tree[`trading/${PAPER}/orders`] as Record<string, unknown>[];
  const limit = {
    ...orders[0]!,
    intent_id: "0199a1b2-0000-7000-8000-000000000591",
    intent: { kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Buy", qty: "50", entry: { Limit: "184.20" }, tif: "Day" } } },
    line_state: "WORKING",
    limit_now: "184.20",
    stop_now: null,
    price_now: "184.20",
    resting_qty: "50",
  };
  const leg = (label: string, kind: string, price: string) => ({ label, leg: kind, price, qty: "100", state: "WORKING", symbol: "AAPL" });
  return {
    ...tree,
    [`trading/${PAPER}/orders`]: [...orders, limit],
    [`trading/${PAPER}/plans`]: [{ symbol: "AAPL", side: "Buy", basis: "182.10", legs: [leg("TP1", "Take", "185.80"), leg("SL1", "Stop", "180.50")] }],
  };
}

/** The orders surface's working buy limit's pill, found on the page: a fixed point missed it once the layout moved. */
const BUY_PILL = '[data-eid="ch.pill.entry:0199a1b2-0000-7000-8000-000000000591"]';
/** `planScene` with a sell beside the buy, so the chart draws both execution marks. */
function ordersScene(): Tree {
  const tree = planScene();
  const at = `trading/${PAPER}/fills`;
  const [buy] = tree[at] as Record<string, unknown>[];
  const sell = { ...buy, id: "0199a1b2-0000-7000-8000-0000000000b2", side: "Sell", qty: "40", price: "184.96", at: NOW - 1500, order_id: "v-0002", execution_id: "e-0002" };
  return { ...tree, [at]: [buy, sell] };
}

/** TICKET's draft without its pair: the projected entry alone, its TP and SL chips offered. */
function projectedScene(): Tree {
  const ticket = TICKET[`trading/${PAPER}/ticket`] as TicketNode;
  const draft = TICKET[`trading/${PAPER}/draft`] as DraftNode;
  return { ...TICKET, [`trading/${PAPER}/ticket`]: { ...ticket, prices: { entry: "185.00", ...priced(185, [], 100, shares(PAPER_EQUITY)), funds_pct: "11.31" } }, [`trading/${PAPER}/draft`]: { ...draft, pairs: [] } };
}

/** `tree`'s chart pane 1 in four quarter panes of `symbol` on `timeframe`, pane 1's view and bars copied to the others. */
function quarterPanes(tree: Tree, symbol: string, timeframe: string): Tree {
  const one = `desk/${DESK}/chart/1`;
  const layout: LayoutNode = {
    layout: {
      kind: "tree",
      value: {
        root: {
          split: {
            id: 5,
            dir: "row",
            at: 12,
            a: { split: { id: 6, dir: "col", at: 12, a: { stack: { panes: [1], active: 1 } }, b: { stack: { panes: [2], active: 2 } } } },
            b: { split: { id: 7, dir: "col", at: 12, a: { stack: { panes: [3], active: 3 } }, b: { stack: { panes: [4], active: 4 } } } },
          },
        },
        focused: 1,
      },
    },
    popup: null,
    chart_pane_id: 1,
    sync: { symbol: false, interval: false, crosshair: true },
    panes: [1, 2, 3, 4].map((paneId) => ({ paneId, kind: "chart" as const, symbol, timeframe })),
  };
  const copies = Object.fromEntries(
    [2, 3, 4].flatMap((n) => ["view", "series", "objects"].map((leaf) => [`desk/${DESK}/chart/${n}/${leaf}`, leaf === "objects" ? [] : tree[`${one}/${leaf}`]])),
  );
  return { ...tree, ...copies, [`desk/${DESK}/layout`]: layout };
}

/** `projectedScene` in four AAPL quarter panes under the floating ticket: the staged 185.00 sits in each pane's top band, beside
 * the legend's Sell and Buy keys, so its TP and SL chips and its pill must stay clear of the legend's buttons. */
function quarterProjectedScene(): Tree {
  return quarterPanes(projectedScene(), "AAPL", "5m");
}

/** The held 100 under an armed plan: TP1/SL1 one venue OCO over 50, the 50-share runner's 180.20 stop held by Taji, in view,
 * `suspended` the kernel's reason where Taji suspended it. */
function planHeldScene(suspended: string | null = null): Tree {
  const tree = deskScene("paper", 0);
  const leg = (label: string, kind: string, price: string, state: string, why: string | null = null) => ({ label, leg: kind, price, qty: "50", state, symbol: "AAPL", suspended: why });
  return {
    ...tree,
    // The desk's own 180.50 stop is the plan's SL1 here, drawn off the plan.
    [`trading/${PAPER}/orders`]: [],
    [`trading/${PAPER}/plans`]: [
      {
        symbol: "AAPL",
        side: "Buy",
        basis: "182.10",
        armed: true,
        held: true,
        legs: [leg("TP1", "Take", "185.80", "WORKING"), leg("SL1", "Stop", "180.50", "WORKING"), leg("SL2", "Stop", "180.20", "SUPERVISED", suspended)],
      },
    ],
  };
}

/** The held 100 AAPL at 182.10 with no management: no working stop, no plan. */
function barePositionScene(): Tree {
  return { ...deskScene("paper", 0), [`trading/${PAPER}/orders`]: [], [`trading/${PAPER}/plans`]: [] };
}

/** The plan a TP chip dropped at 184.00 off `barePositionScene`'s position leaves, armed: the lone take over every share. */
function droppedPlan(): Tree {
  const take = { id: "0199a1b2-0000-7000-8000-0000000005a1", label: "TP1", tranche: "tp1", leg: "Take", price: "184.00", qty: "100", state: "WORKING", symbol: "AAPL" };
  return { [`trading/${PAPER}/plans`]: [{ symbol: "AAPL", side: "Buy", basis: "182.10", armed: true, held: false, legs: [take] }] };
}

/** Two position managements on one account, each on its own chart: AAPL's armed pair over 100 held, 185.40 and 182.60, beside MSFT's over 40, 423.60 and 420.60. */
function twoManagementsScene(): Tree {
  const tree = deskScene("paper", 0);
  const [one, two] = [`desk/${DESK}/chart/1`, `desk/${DESK}/chart/2`];
  const layout: LayoutNode = {
    layout: {
      kind: "tree",
      value: {
        root: { split: { id: 3, dir: "row", at: 12, a: { stack: { panes: [1], active: 1 } }, b: { stack: { panes: [2], active: 2 } } } },
        focused: 1,
      },
    },
    popup: null,
    chart_pane_id: 1,
    sync: { symbol: false, interval: false, crosshair: true },
    panes: [
      { paneId: 1, kind: "chart", symbol: "AAPL", timeframe: "5m" },
      { paneId: 2, kind: "chart", symbol: "MSFT", timeframe: "5m" },
    ],
  };
  // MSFT walks AAPL's bars 238 higher.
  const aapl = tree[`${one}/series`] as { rows: { o: number; h: number; l: number; c: number }[] } & Record<string, unknown>;
  const rows = aapl.rows.map((r) => ({ ...r, o: r.o + 238, h: r.h + 238, l: r.l + 238, c: r.c + 238 }));
  const account = tree[`trading/${PAPER}/account`] as { positions: Record<string, unknown>[] } & Record<string, unknown>;
  const leg = (symbol: string, qty: string) => (label: string, kind: string, price: string) => ({ label, leg: kind, price, qty, state: "WORKING", symbol });
  const [aaplLeg, msftLeg] = [leg("AAPL", "100"), leg("MSFT", "40")];
  return {
    ...tree,
    [`desk/${DESK}/layout`]: layout,
    // The desk's own stop is AAPL's plan here.
    [`trading/${PAPER}/orders`]: [],
    [`${two}/view`]: {
      ...(tree[`${one}/view`] as Record<string, unknown>),
      symbol: "MSFT",
      price_range: { low: String(Math.min(...rows.map((r) => r.l))), high: String(Math.max(...rows.map((r) => r.h))) },
    },
    [`${two}/series`]: { ...aapl, instrument: wireSpec(EQUITY, "equity:MSFT"), rows },
    [`${two}/objects`]: [],
    [`trading/${PAPER}/account`]: {
      ...account,
      positions: [
        ...account.positions,
        { symbol: "MSFT", net: "40", basis: "420.10", venue_held: false, mark: "423.22", unrealized: "124.80", pct: "0.74", ticks: "312", pnl_per_point: "40", tick: "0.01", desk_id: null },
      ],
    },
    [`trading/${PAPER}/plans`]: [
      { symbol: "AAPL", side: "Buy", basis: "182.10", armed: true, held: false, legs: [aaplLeg("TP1", "Take", "185.40"), aaplLeg("SL1", "Stop", "182.60")] },
      { symbol: "MSFT", side: "Buy", basis: "420.10", armed: true, held: false, legs: [msftLeg("TP1", "Take", "423.60"), msftLeg("SL1", "Stop", "420.60")] },
    ],
  };
}

function ema(rows: Row[], period: number): number[] {
  const k = 2 / (period + 1);
  let at = rows[0]!.c;
  return rows.map((r) => (at = at + k * (r.c - at)));
}

/** The fixture catalog's indicator and layer rows, what the Indicators dialog asks for. */
const CATALOG = (WIRE_CATALOG.rows as { kind: string }[]).filter((row) => row.kind === "indicator" || row.kind === "layer") as CatalogRow[];

const VOLUME_PARAMS = { ma_length: 20, prev_close: false };
/** The catalog row of the built-in `name` (`rsi`). */
const indicator = (name: string) => CATALOG.find((one) => one.id === `${name}@1`)!;

/** One legend input: a source word (keyed "source", as the kernel keys it), or `[key]` for the param it prints. */
type Part = string | [key: string];
/** Every `show` row ticked, as the kernel serves a binding with no style. */
const SHOWN: Meta["show"] = { values: true, inputs: true, scale_labels: true, lines: true, boxes: true, labels: true, tables: true, interval: true };
/** Ichimoku's Cloud Fill palette: Leading Span A above B, else B above A. */
const CLOUD = ["#43a047", "#f44336"];
const SHAPES: Record<string, { legend: Part[]; levels?: Meta["levels"]; fills?: Meta["fills"] }> = {
  volume: { legend: [] },
  sma: { legend: [["period"], "close"] },
  vwap: { legend: [["anchor"], "hlc3"] },
  rsi: {
    legend: [["length"], "close"],
    // As the kernel serves rsi's: three titled dashed bands, the middle at 50% opacity.
    levels: [
      { title: "RSI Upper Band", value: 70, color: "#787b86", line: "dashed" },
      { title: "RSI Middle Band", value: 50, color: "#787b8680", line: "dashed" },
      { title: "RSI Lower Band", value: 30, color: "#787b86", line: "dashed" },
    ],
    fills: [
      { between: { levels: [0, 2] }, title: "RSI Background Fill", colors: ["#7e57c2"], alpha: 0.1 },
      { between: { plots: [2, 3] }, title: "Bollinger Bands Background Fill", colors: ["#4caf50"], alpha: 0.1 },
    ],
  },
  macd: { legend: ["close", ["fast"], ["slow"], ["signal"]], levels: [{ value: 0, color: "#787b86" }] },
  aroon: { legend: [["length"]] },
  bollinger: { legend: [["period"], ["ma_type"], "close", ["std_dev"]], fills: [{ between: { plots: [1, 2] }, title: "Background", colors: ["#2196F3"], alpha: 0.05 }] },
  ichimoku: { legend: [["conversion_length"], ["base_length"], ["leading_span_b_length"], ["displacement"]], fills: [{ between: { plots: [3, 4] }, title: "Cloud Fill", colors: CLOUD, alpha: 0.1 }] },
  parabolic_sar: { legend: [["start"], ["increment"], ["maximum"]] },
  supertrend: {
    legend: [["atr_length"], ["factor"]],
    fills: [
      { between: { plots: [0, 2] }, title: "Uptrend background", colors: ["#4caf50"], alpha: 0.1 },
      { between: { plots: [1, 2] }, title: "Downtrend background", colors: ["#ff4d5e"], alpha: 0.1 },
    ],
  },
};

/** MACD's histogram colour per row, the kernel's Momentum rule: above or below zero, rising or not, null where it has no value. */
function momentum(hist: (number | null)[]): (string | null)[] {
  const palette = (indicator("macd").indicator.plots![0] as { colors: string[] }).colors;
  return hist.map((v, i) => {
    if (v === null) return null;
    const prev = hist[i - 1];
    return palette[(v >= 0 ? 0 : 2) + (prev !== null && prev !== undefined && prev < v ? 0 : 1)]!;
  });
}

/**
 * `outputs` of the built-in `definition` with the look the kernel streams beside them: its legend printed over `params`, its
 * levels and fill, and each output's plot off the catalog row. A definition `SHAPES` lacks keeps an empty look.
 */
function looked<T extends { name: string; offset?: number; hidden?: true }>(definition: string, params: Record<string, unknown>, outputs: T[]): (T & { meta: Meta; plot: Plot })[] {
  const key = definition.split("@")[0]!;
  const row = indicator(key);
  const shape = SHAPES[key] ?? { legend: [] };
  const held = { ...row.indicator.defaults, ...params } as Record<string, unknown>;
  // The kernel prints a number grouped, an enum param by its schema's title (`x-titles`), else as it stands.
  const word = (key: string) => {
    const value = held[key];
    const prop = (row.schema as unknown as { properties: Record<string, { enum?: unknown[]; "x-titles"?: string[] }> }).properties[key];
    const titled = prop?.["x-titles"]?.[prop.enum?.indexOf(value) ?? -1];
    return titled ?? (typeof value === "number" ? value.toLocaleString("en-US", { maximumFractionDigits: 6 }) : String(value));
  };
  const meta: Meta = {
    name: row.indicator.short,
    definition: row.id,
    legend: shape.legend.map((part) => (typeof part === "string" ? { text: part, key: "source" } : { text: word(part[0]), key: part[0] })),
    levels: shape.levels ?? [],
    fills: shape.fills ?? [],
    show: SHOWN,
  };
  const plots = row.indicator.plots ?? [];
  return outputs.map((one, k) => {
    const colors = (plots[k] as { colors?: string[] } | undefined)?.colors;
    // A painted output's colour is its palette's first.
    const plot: Plot = { title: plots[k]?.title ?? one.name, color: colors?.[0] ?? plots[k]?.color ?? "", ...(colors ? { colors } : {}), offset: one.offset ?? 0, width: 1, visible: !one.hidden };
    return { ...one, meta, plot };
  });
}

/** One binding, on the price unless `pane` says `subplot`: its catalog identity and the series it draws (`bars?indicators=1` entries). */
type Bound = {
  id: string;
  name: string;
  definition: string;
  params: Record<string, unknown>;
  color: string | null;
  pane?: "overlay" | "subplot";
  series: { name: string; kind: "line" | "histogram" | "marker"; style?: PlotStyle; v: (number | null)[]; offset?: number; hidden?: true; colors?: (string | null)[]; fillColors?: Record<number, (string | null)[]> }[];
};

/** Volume's column colour per row, the kernel's Candle rule (`defs.rs`): Growing at or above the open, else Falling. */
function candlePaint(rows: Row[]): string[] {
  const palette = (indicator("volume").indicator.plots![0] as { colors: string[] }).colors;
  return rows.map((r) => palette[r.c >= r.o ? 0 : 1]!);
}

/** Volume as a fresh pane binds it: its histogram, and its MA on the same scale where Style ticks it (`ma`). */
function volumeBound(rows: Row[], ma = false): Bound {
  const { ma_length } = VOLUME_PARAMS;
  const v = rows.map((r) => r.v);
  const avg = v.map((_, i) => (i + 1 < ma_length ? null : v.slice(i + 1 - ma_length, i + 1).reduce((sum, x) => sum + x, 0) / ma_length));
  return {
    id: "0199a1b2-0000-7000-8000-0000000005a0",
    name: "Vol",
    definition: indicator("volume").id,
    params: ma ? { ...VOLUME_PARAMS, style: { plots: { ma: { visible: true } } } } : VOLUME_PARAMS,
    color: null,
    series: [{ name: "Volume", kind: "histogram", v, colors: candlePaint(rows) }, ...(ma ? [{ name: "MA", kind: "line" as const, v: avg }] : [])],
  };
}

/** The opening-range desk with every bar's volume 9,000 or 120,000 in turn: a pan's last visible bar's volume tag reads
 *  9.00 K, then 120.00 K, a bar apart. */
function jitterScene(): Tree {
  const tree = deskScene("paper", 0);
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as { rows: Row[] };
  return { ...tree, [`${chart}/series`]: { ...bars, rows: bars.rows.map((row, i) => ({ ...row, v: i % 2 ? 120_000 : 9_000 })) } };
}

/** The opening-range desk (or `tree`) with `bound` on the price, the catalog and every binding readable; a Bound's `color` is
 *  every output's in its frames and its binding's `params.style`, as the kernel serves a style's colour. */
function boundScene(bound: (rows: Row[]) => Bound[], tree = deskScene("paper", 0)): Tree {
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as { rows: Row[] };
  const rows = bound(bars.rows);
  return {
    ...tree,
    [`${chart}/series`]: {
      ...bars,
      indicators: rows.flatMap(({ id, color, definition, params, pane = "overlay", series }) =>
        looked(definition, params, series.map(({ name, kind, style, v, offset, hidden, colors, fillColors }) => ({ id, name, pane, color, kind, ...(style ? { style } : {}), v, offset, ...(hidden ? { hidden } : {}), ...(colors ? { colors } : {}), ...(fillColors ? { fillColors } : {}) }))),
      ),
    },
    catalog: CATALOG,
    ...Object.fromEntries(
      rows.map(({ id, name, definition, params, color, pane = "overlay", series }) => [
        `${chart}/indicators/${id}`,
        {
          id,
          node: `${chart}/indicators/${id}`,
          definition: { id: definition, params: color ? { ...params, style: { plots: Object.fromEntries(series.map((one) => [one.name, { color }])) } } : params, source: name, pane },
          series: [],
        },
      ]),
    ),
  };
}

/**
 * A fresh pane's Volume, then SMA 20 and VWAP on the price; `vwapColor` is VWAP's picked colour. VWAP emits its line and
 * band #1 under the kernel's ids (`vwap.rs`), the band all-null unless `bands`.
 */
function smaVwap(rows: Row[], vwapColor: string | null = null, bands = false): Bound[] {
  const vwap = ema(rows, 60);
  const band = (k: number) => vwap.map((v) => (bands && v !== null ? v + k : null));
  return [
    volumeBound(rows),
    { id: "0199a1b2-0000-7000-8000-0000000005a1", name: "MA", definition: indicator("sma").id, params: { period: 20 }, color: null, series: [{ name: "SMA", kind: "line", v: sma(rows, 20) }] },
    {
      id: "0199a1b2-0000-7000-8000-0000000005a2",
      name: "VWAP",
      definition: indicator("vwap").id,
      params: { ...indicator("vwap").indicator.defaults, band_1: bands },
      color: vwapColor,
      series: [
        { name: "vwap", kind: "line", v: vwap },
        { name: "upper_1", kind: "line", v: band(1.5) },
        { name: "lower_1", kind: "line", v: band(-1.5) },
      ],
    },
  ];
}

/** The MA's binding on the preview scene: SMA 9 on the price. */
const PREVIEW_MA = "0199a1b2-0000-7000-8000-0000000005a1";

/** Volume and SMA 9 on the price, an `update_indicator` of the MA recomputing it at the posted Length, as the kernel does, or
 *  with `refused` every one refused in those words, as the indicator host refuses params its schema let through. */
function previewScene(refused?: string): Pick<Scene, "tree" | "recompute"> {
  const tree = boundScene((rows) => [volumeBound(rows), { id: PREVIEW_MA, name: "MA", definition: indicator("sma").id, params: { period: 9 }, color: null, series: [{ name: "SMA", kind: "line", v: sma(rows, 9) }] }]);
  const rows = (tree[`desk/${DESK}/chart/1/series`] as { rows: Row[] }).rows;
  return {
    tree,
    recompute: (id, params) => {
      if (refused || id !== PREVIEW_MA) return refused ?? `no indicator ${id}`;
      const period = params.period as number;
      return looked(indicator("sma").id, params, [{ name: "SMA", pane: "overlay" as const, color: null, kind: "line" as const, v: sma(rows, period) }]);
    },
  };
}

/**
 * AAPL with the cache holding its 1m series alone and no source linked, so All
 * takes 4h, whose bars the scene holds; `stranded` starts the pane on a
 * persisted M, whose load failed.
 */
function cachedScene(stranded: boolean): Pick<Scene, "tree" | "timeframes"> {
  const four = chartScene("AAPL", "4h", walk(285, 14_400, 184, 6, 0.01), EQUITY, []);
  const chart = `desk/${DESK}/chart/1`;
  const tree: Tree = {
    ...deskScene("paper", 0),
    "data/coverage": { ...coverage, data: coverage.data.map((row) => ({ ...row, linked: false })) },
    "held?product=bars&symbols=equity:AAPL": [
      { product: "bars", provider: "alpaca", symbol: "AAPL", timeframe: "1m", adjustment: "split-spinoff", spans: [{ from: 1_735_689_600, to: 1_743_465_600, session: "regular" }], rows: 52_332 },
    ],
  };
  if (stranded) {
    const layout = clone(tree[`desk/${DESK}/layout`] as LayoutNode);
    layout.panes = [{ paneId: 1, kind: "chart", symbol: "AAPL", timeframe: "M" }];
    tree[`desk/${DESK}/layout`] = layout;
    tree[`${chart}/view`] = { ...(tree[`${chart}/view`] as object), timeframe: "M", visible_range: null, bar_count: 0, price_range: null };
    tree[`${chart}/series`] = { ...(tree[`${chart}/series`] as object), count: 0, extent: null, rows: [], source: "failed", error: "No data for AAPL: link a data source in Links" };
  }
  return { tree, timeframes: { "4h": four[`${chart}/series`] as BarsNode } };
}

/** Bollinger Bands on 20 closes at 2 deviations: Volume's Bound beside it, the basis, the upper and the lower. */
function bollingerBound(rows: Row[]): Bound {
  const basis = sma(rows, 20);
  const dev = (i: number) => {
    const m = basis[i];
    return m === null || m === undefined ? null : Math.sqrt(rows.slice(i - 19, i + 1).reduce((sum, r) => sum + (r.c - m) ** 2, 0) / 20);
  };
  const band = (k: number) => basis.map((m, i) => (m === null || m === undefined ? null : m + k * 2 * dev(i)!));
  return {
    id: "0199a1b2-0000-7000-8000-0000000005a4",
    name: "BB",
    definition: indicator("bollinger").id,
    params: { period: 20, ma_type: "sma", std_dev: 2 },
    color: null,
    series: [{ name: "basis", kind: "line", v: basis }, { name: "upper", kind: "line", v: band(1) }, { name: "lower", kind: "line", v: band(-1) }],
  };
}

/**
 * Ichimoku at its defaults, streamed unshifted: the leads carry +25 and chikou (the close) -25 (displacement − 1),
 * the window draws them there; the cloud's colour per row the kernel's rule, A above B or not, on the fill's first plot.
 */
function ichimokuBound(rows: Row[]): Bound {
  const mid = (length: number) =>
    rows.map((_, i) => {
      if (i + 1 < length) return null;
      const held = rows.slice(i + 1 - length, i + 1);
      return (Math.max(...held.map((r) => r.h)) + Math.min(...held.map((r) => r.l))) / 2;
    });
  const [tenkan, kijun, b] = [mid(9), mid(26), mid(52)];
  const a = tenkan.map((t, i) => (t === null || kijun[i] === null ? null : (t + kijun[i]!) / 2));
  return {
    id: "0199a1b2-0000-7000-8000-0000000005a6",
    name: "Ichimoku",
    definition: indicator("ichimoku").id,
    params: indicator("ichimoku").indicator.defaults,
    color: null,
    series: [
      { name: "tenkan", kind: "line", v: tenkan },
      { name: "kijun", kind: "line", v: kijun },
      { name: "chikou", kind: "line", v: rows.map((r) => r.c), offset: -25 },
      { name: "senkou_a", kind: "line", v: a, offset: 25, fillColors: { 0: a.map((x, i) => (x === null || b[i] === null ? null : CLOUD[x > b[i]! ? 0 : 1]!)) } },
      { name: "senkou_b", kind: "line", v: b, offset: 25 },
      // The kernel's Kumo lines: `a > b ? a : b` and `a < b ? a : b`, a null `a` yielding `b`; unticked by default.
      { name: "kumo_upper", kind: "line", v: a.map((x, i) => (b[i] === null ? null : x === null ? b[i]! : Math.max(x, b[i]!))), offset: 25, hidden: true },
      { name: "kumo_lower", kind: "line", v: a.map((x, i) => (b[i] === null ? null : x === null ? b[i]! : Math.min(x, b[i]!))), offset: 25, hidden: true },
    ],
  };
}

/** The opening-range desk with its bars swung ±2 over 40 bars, level at the last, so Ichimoku's cloud twists in view. */
function swungDesk(): Tree {
  const tree = deskScene("paper", 0);
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as { rows: Row[] };
  const last = bars.rows.length - 1;
  const rows = bars.rows.map((r, i) => {
    const d = 2 * Math.sin((2 * Math.PI * (i - last)) / 40);
    return { ...r, o: r.o + d, h: r.h + d, l: r.l + d, c: r.c + d };
  });
  return { ...tree, [`${chart}/series`]: { ...bars, rows } };
}

/** MACD 12 26 9 in its own pane: the line, the signal, and the histogram in the kernel's four colours. */
function macdBound(rows: Row[]): Bound {
  const [fast, slow] = [ema(rows, 12), ema(rows, 26)];
  const line = fast.map((v, i) => v - slow[i]!);
  let at = line[0]!;
  const signal = line.map((v) => (at = at + 0.2 * (v - at)));
  const warm = (v: number[]) => v.map((x, i) => (i < 33 ? null : x));
  const hist = warm(line.map((v, i) => v - signal[i]!));
  return {
    id: MACD_ID,
    name: "MACD",
    definition: indicator("macd").id,
    params: indicator("macd").indicator.defaults,
    color: null,
    pane: "subplot",
    series: [{ name: "hist", kind: "histogram", v: hist, colors: momentum(hist) }, { name: "macd", kind: "line", v: warm(line) }, { name: "signal", kind: "line", v: warm(signal) }],
  };
}

const ZIGZAG_ID = "0199a1b2-0000-7000-8000-0000000005ae";
type ZigzagLines = NonNullable<Meta["drawings"]>["lines"];
/**
 * `tree` with the Desk's zero-plot script `zigzag@1` on the price, as `get/indicators` frames it: no outputs, its `lines` in
 * `drawings`; two short legs, as the Zigzag script by default.
 */
function withZigzag(tree: Tree, { name = "Zigzag", params = {}, legend = [], lines }: { name?: string; params?: Record<string, number>; legend?: Meta["legend"]; lines?: (rows: Row[]) => ZigzagLines } = {}): Tree {
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as { rows: Row[]; indicators: Indicator[] };
  const leg = (i: number, j: number) => ({ x1: bars.rows.at(i)!.t, y1: bars.rows.at(i)!.h, x2: bars.rows.at(j)!.t, y2: bars.rows.at(j)!.l, color: "#2962ff", width: 1, style: "solid" as const });
  const meta: Meta = { name, definition: "zigzag@1", legend, levels: [], fills: [], show: SHOWN, drawings: { lines: lines?.(bars.rows) ?? [leg(-40, -25), leg(-25, -10)], tables: [] } };
  const entry: Indicator = { id: ZIGZAG_ID, name: "", valueless: true, pane: "overlay", color: null, kind: "line", style: "line", meta, plot: { title: name, color: "", offset: 0, width: 1, visible: true }, v: bars.rows.map(() => null) };
  return {
    ...tree,
    [`${chart}/series`]: { ...bars, indicators: [...bars.indicators, entry] },
    [`${chart}/indicators/${ZIGZAG_ID}`]: { id: ZIGZAG_ID, node: `${chart}/indicators/${ZIGZAG_ID}`, definition: { id: "zigzag@1", params, source: name, pane: "overlay" }, series: [] },
    ...withCustoms(tree, customRow("zigzag", "Zigzag", {}, [])),
  };
}

/** Parabolic SAR at its defaults, Wilder's, as one `cross` output: the stop below the bars in an uptrend, above them in a downtrend. */
function sarBound(rows: Row[]): Bound {
  const [start, step, max] = [0.02, 0.02, 0.2];
  const long: (number | null)[] = rows.map(() => null);
  const short = [...long];
  let [up, af, ep, at] = [true, start, rows[0]!.h, rows[0]!.l];
  rows.forEach((r, i) => {
    if (i === 0) return void (long[0] = at);
    at += af * (ep - at);
    const [a, b] = [rows[i - 1]!, rows[Math.max(i - 2, 0)]!];
    if (up) at = Math.min(at, a.l, b.l);
    else at = Math.max(at, a.h, b.h);
    if (up ? r.l < at : r.h > at) {
      [up, at, ep, af] = [!up, ep, up ? r.l : r.h, start];
      (up ? long : short)[i] = at;
      return;
    }
    if (up ? r.h > ep : r.l < ep) [ep, af] = [up ? r.h : r.l, Math.min(af + step, max)];
    (up ? long : short)[i] = at;
  });
  return {
    id: "0199a1b2-0000-7000-8000-0000000005a5",
    name: "SAR",
    definition: indicator("parabolic_sar").id,
    params: { start, increment: step, maximum: max },
    color: null,
    series: [{ name: "sar", kind: "line", style: "cross", v: long.map((v, i) => v ?? short[i]!) }],
  };
}

/** Supertrend at its defaults, the kernel's: hl2 ± factor × ATR ratcheted, the lower band while trending up and the upper while down, Body Middle (open + close) / 2 from the second bar, unticked. */
function supertrendBound(rows: Row[]): Bound {
  const [length, factor] = [10, 3];
  let [atr, upper, lower, down] = [NaN, NaN, NaN, true];
  const trs: number[] = [];
  const up: (number | null)[] = [];
  const dn: (number | null)[] = [];
  rows.forEach((r, i) => {
    const pc = rows[i - 1]?.c ?? r.c;
    trs.push(Math.max(r.h - r.l, Math.abs(r.h - pc), Math.abs(r.l - pc)));
    if (i + 1 === length) atr = trs.reduce((sum, x) => sum + x, 0) / length;
    else if (i + 1 > length) atr += (trs[i]! - atr) / length;
    [up[i], dn[i]] = [null, null];
    if (Number.isNaN(atr)) return;
    const mid = (r.h + r.l) / 2;
    const seeded = !Number.isNaN(upper);
    const nextUpper = !seeded || mid + factor * atr < upper || pc > upper ? mid + factor * atr : upper;
    const nextLower = !seeded || mid - factor * atr > lower || pc < lower ? mid - factor * atr : lower;
    if (seeded) down = down ? r.c <= nextUpper : r.c < nextLower;
    (down ? dn : up)[i] = down ? nextUpper : nextLower;
    [upper, lower] = [nextUpper, nextLower];
  });
  return {
    id: "0199a1b2-0000-7000-8000-0000000005a7",
    name: "Supertrend",
    definition: indicator("supertrend").id,
    params: indicator("supertrend").indicator.defaults,
    color: null,
    series: [
      { name: "uptrend", kind: "line", style: "line_breaks", v: up },
      { name: "downtrend", kind: "line", style: "line_breaks", v: dn },
      { name: "body_middle", kind: "line", v: rows.map((r, i) => (i === 0 ? null : (r.o + r.c) / 2)), hidden: true },
    ],
  };
}

/**
 * The opening-range desk with the Zig Zag as a zero-plot script on the price: seven legs between the lowest low and
 * the highest high of alternate 16-bar spans, the last leg ending on the last bar's high.
 */
function zigzagScene(): Tree {
  const lines = (rows: Row[]) => {
    const [legs, span] = [7, 16];
    const first = rows.length - 1 - legs * span;
    const pivots = Array.from({ length: legs }, (_, k) => {
      const spanned = rows.slice(first + k * span, first + (k + 1) * span);
      const low = k % 2 === 0;
      const at = spanned.reduce((best, row, j) => ((low ? row.l < spanned[best]!.l : row.h > spanned[best]!.h) ? j : best), 0);
      return { t: spanned[at]!.t, y: low ? spanned[at]!.l : spanned[at]!.h };
    });
    pivots.push({ t: rows.at(-1)!.t, y: rows.at(-1)!.h });
    return pivots.slice(1).map((to, k) => ({ x1: pivots[k]!.t, y1: pivots[k]!.y, x2: to.t, y2: to.y, color: "#2962ff", width: 2, style: "solid" as const }));
  };
  return withZigzag(boundScene((rows) => [volumeBound(rows)]), { name: "Zig Zag", params: { deviation: 5 }, legend: [{ text: "5", key: "deviation" }], lines });
}

const EVERY_KIND_ID = "0199a1b2-0000-7000-8000-0000000005ad";
/**
 * The opening-range desk with the every-kind script (`taji-script/examples/every_kind.rs`) on the price, its 23 columns as
 * `get/indicators` frames them: each painted plot and the spread fill in slot 0 on a bar closing at or above its open, else 1,
 * the breaking kinds gapped every fifth bar, the tint only on up bars.
 */
function everyKindScene(): Tree {
  const tree = boundScene((rows) => [volumeBound(rows)]);
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as { rows: Row[]; indicators: Indicator[] };
  const rows = bars.rows;
  const UP_DOWN = ["#26a69a", "#ef5350"];
  const slot = rows.map((r) => (r.c >= r.o ? 0 : 1));
  const gap = (v: (r: Row) => number) => rows.map((r, i) => (i % 5 === 4 ? null : v(r)));
  const hl2 = (r: Row) => (r.h + r.l) / 2;
  const ohlc = (name: string, kind: string, colors?: string[]) =>
    (["open", "high", "low", "close"] as const).map((part, k) => ({
      name: `${name}.${part}`,
      kind,
      title: `${name} ${part}`,
      v: rows.map((r) => r[(["o", "h", "l", "c"] as const)[k]!]),
      ...(colors && k === 0 ? { colors } : {}),
    }));
  type Out = { name: string; kind: string; title?: string; v: (number | null)[]; colors?: string[]; glyph?: Glyph };
  const outputs: Out[] = [
    { name: "close", kind: "line", v: rows.map((r) => r.c), colors: UP_DOWN },
    { name: "high_br", kind: "line_breaks", v: gap((r) => r.h) },
    { name: "open_step", kind: "step", v: rows.map((r) => r.o) },
    { name: "low_step", kind: "step_breaks", v: gap((r) => r.l) },
    { name: "mid_step", kind: "step_diamonds", v: rows.map(hl2) },
    { name: "range", kind: "histogram", v: rows.map((r) => r.l) },
    { name: "high_x", kind: "cross", v: rows.map((r) => r.h) },
    { name: "low_area", kind: "area", v: rows.map((r) => r.l) },
    { name: "low_area_br", kind: "area_breaks", v: gap((r) => r.l) },
    { name: "body", kind: "columns", v: rows.map((r, i) => (slot[i] === 0 ? r.l : null)) },
    { name: "mid", kind: "circles", v: rows.map(hl2) },
    { name: "mark", kind: "char", v: rows.map((r) => r.l), colors: UP_DOWN, glyph: { char: "▲", at: "below" } },
    { name: "move", kind: "arrow", v: rows.map((r) => r.c - r.o), colors: UP_DOWN },
    ...ohlc("candle", "candle", UP_DOWN),
    ...ohlc("ohlc", "bar"),
    { name: "bg", kind: "bgcolor", v: rows.map(() => 1), colors: ["#26a69a1a", "#ef53501a"] },
    { name: "tint", kind: "barcolor", v: rows.map((_, i) => (slot[i] === 0 ? 1 : null)), colors: ["#2962ff", "#ff9800"] },
  ];
  const fills: Fill[] = [
    { between: { plots: [0, 2] }, title: "spread", colors: UP_DOWN, alpha: 0.2 },
    { between: { plot_at: [7, 0] }, title: "floor", colors: ["#2962ff"], alpha: 0.1 },
  ];
  const meta: Meta = { name: "Every kind", definition: "every_kind@1", legend: [], levels: [], fills, show: SHOWN };
  const entries: Indicator[] = outputs.map(({ name, kind, title = name, v, colors, glyph }, k) => ({
    id: EVERY_KIND_ID,
    name,
    pane: "overlay",
    color: colors?.[0] ?? null,
    kind: kind === "histogram" || kind === "columns" ? "histogram" : "line",
    style: kind as PlotStyle,
    meta,
    plot: { title, color: colors?.[0] ?? "", ...(colors ? { colors } : {}), offset: 0, width: 1, visible: true, ...(glyph ? { glyph } : {}) },
    ...(colors ? { colors: slot.map((n, i) => (v[i] === null ? null : colors[n]!)) } : {}),
    ...(k === 0 ? { fillColors: { 0: slot.map((n) => UP_DOWN[n]!) } } : {}),
    v,
  }));
  return {
    ...tree,
    [`${chart}/series`]: { ...bars, indicators: [...bars.indicators, ...entries] },
    [`${chart}/indicators/${EVERY_KIND_ID}`]: { id: EVERY_KIND_ID, node: `${chart}/indicators/${EVERY_KIND_ID}`, definition: { id: "every_kind@1", params: {}, source: "Every kind", pane: "overlay" }, series: [] },
    ...withCustoms(tree, customRow("every_kind", "Every kind", {}, outputs.map(({ name, kind, title = name, colors }) => ({ name, title, kind, color: colors?.[0] ?? "" })))),
  };
}

/** The opening-range desk with its default Volume, then SMA 20 and VWAP on the price. */
const CUSTOM_ID = "0199a1b2-0000-7000-8000-0000000005aa";
/** `tree` with the Desk's custom `rsi_ts@1` on the price, as `get/indicators` frames it, drawing nothing yet: its legend row alone. */
function withCustom(tree: Tree): Tree {
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as { rows: Row[]; indicators: Indicator[] };
  const meta: Meta = { name: "RSI TS", definition: "rsi_ts@1", legend: [{ text: "14", key: "length" }], levels: [], fills: [], show: SHOWN };
  return {
    ...tree,
    [`${chart}/series`]: { ...bars, indicators: [...bars.indicators, { id: CUSTOM_ID, name: "rsi", pane: "overlay", color: null, kind: "line", meta, plot: { title: "RSI", color: "", offset: 0, width: 1, visible: true }, v: bars.rows.map(() => null) }] },
    [`${chart}/indicators/${CUSTOM_ID}`]: {
      id: CUSTOM_ID,
      node: `${chart}/indicators/${CUSTOM_ID}`,
      definition: { id: "rsi_ts@1", params: { length: 14 }, source: "RSI TS", pane: "overlay" },
      series: ["rsi"],
    },
    ...withCustoms(tree, RSI_TS),
  };
}
const indicatorsScene = (vwapColor: string | null = null): Tree => withCustom(boundScene((rows) => smaVwap(rows, vwapColor)));

/** A script's source input as `desk/<id>/catalog` serves it: the built-in `source` property, marked. */
const SOURCE_INPUT = {
  format: "source",
  default: "close",
  oneOf: [
    { type: "string", enum: ["open", "high", "low", "close", "volume", "hl2", "hlc3", "ohlc4", "hlcc4"] },
    { type: "object", properties: { binding: { type: "string" }, plot: { type: "string" } }, required: ["binding", "plot"], additionalProperties: false },
  ],
};
/** A Desk's custom `name@1` as `desk/<id>/catalog` lists it: titled by its manifest, its schema and defaults off its inputs. */
function customRow(name: string, title: string, properties: Record<string, Record<string, unknown>>, plots: { name: string; title: string; kind: string; color: string; computed?: boolean }[], pane = "overlay") {
  const defaults = Object.fromEntries(Object.entries(properties).map(([key, field]) => [key, field.default]));
  return {
    id: `${name}@1`,
    kind: "indicator",
    title,
    about: "",
    origin: "yours",
    needs: [],
    readiness: [],
    schema: { type: "object", properties, "x-order": [...Object.keys(properties), "calc"] },
    indicator: { name, short: title, category: "My scripts", pane, defaults, plots },
  };
}
const RSI_TS = customRow("rsi_ts", "RSI TS", { length: { type: "integer", default: 14, minimum: 1, maximum: 200 }, price_source: SOURCE_INPUT }, [{ name: "rsi", title: "RSI", kind: "line", color: "" }]);
/** `tree` whose Desk's catalog lists `rows` after the built-ins and the customs it holds. */
const withCustoms = (tree: Tree, ...rows: object[]): Tree => ({ [`desk/${DESK}/catalog`]: [...((tree[`desk/${DESK}/catalog`] as object[] | undefined) ?? CATALOG), ...rows] });

const DASHBOARD_ID = "0199a1b2-0000-7000-8000-0000000005ac";
const dashCell = (row: number, column: number, text: string) => ({ column, row, text, color: "#dbdbdb", bg: null, halign: "left" as const, size: "normal" as const });
const DASHBOARD_TABLE: ScriptTable = { position: "top_right", columns: 2, rows: 3, bg: null, frame: null, frame_width: 0, border: null, cells: [dashCell(0, 0, "ADR%"), dashCell(0, 1, "2.10%"), dashCell(1, 0, "RVol"), dashCell(1, 1, "1.4"), dashCell(2, 0, "Avg $ Vol"), dashCell(2, 1, "$221.76M")] };
/** `tree` with the Desk's zero-plot script `dashboard@1` on the price: no outputs, `table` (a two-column one at the pane's top right) in `drawings`. */
function withDashboard(tree: Tree, table = DASHBOARD_TABLE): Tree {
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as { rows: Row[]; indicators: Indicator[] };
  const meta: Meta = { name: "Dashboard", definition: "dashboard@1", legend: [], levels: [], fills: [], show: SHOWN, drawings: { lines: [], tables: [table] } };
  const entry: Indicator = { id: DASHBOARD_ID, name: "", valueless: true, pane: "overlay", color: null, kind: "line", style: "line", meta, plot: { title: "Dashboard", color: "", offset: 0, width: 1, visible: true }, v: bars.rows.map(() => null) };
  return {
    ...tree,
    [`${chart}/series`]: { ...bars, indicators: [...bars.indicators, entry] },
    [`${chart}/indicators/${DASHBOARD_ID}`]: { id: DASHBOARD_ID, node: `${chart}/indicators/${DASHBOARD_ID}`, definition: { id: "dashboard@1", params: {}, source: "Dashboard", pane: "overlay" }, series: [] },
    ...withCustoms(tree, customRow("dashboard", "Dashboard", {}, [])),
  };
}

/** MACD in its own pane on the 5m chart with Minutes unticked in its `params.style`: the kernel serves `show.interval` false. */
function macdMinutesOff(): Tree {
  const tree = boundScene((rows) => [volumeBound(rows), macdBound(rows)]);
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as { indicators: Indicator[] };
  const at = `${chart}/indicators/${MACD_ID}`;
  const node = tree[at] as { definition: { params: object } };
  return {
    ...tree,
    [`${chart}/series`]: { ...bars, indicators: bars.indicators.map((one) => (one.id === MACD_ID ? { ...one, meta: { ...one.meta!, show: { ...SHOWN, interval: false } } } : one)) },
    [at]: { ...node, definition: { ...node.definition, params: { ...node.definition.params, style: { visibility: { minutes: false } } } } },
  };
}

/** MACD in its own pane with Days unticked in its `params.style`. */
function macdDaysOff(): Tree {
  const tree = boundScene((rows) => [volumeBound(rows), macdBound(rows)]);
  const at = `desk/${DESK}/chart/1/indicators/${MACD_ID}`;
  const node = tree[at] as { definition: { params: object } };
  return { ...tree, [at]: { ...node, definition: { ...node.definition, params: { ...node.definition.params, style: { visibility: { days: false } } } } } };
}

/** OBV at its defaults in its own pane: the running sum of each bar's volume signed by its close against the last. */
function obvBound(rows: Row[]): Bound {
  let sum = 0;
  const obv = rows.map((r, i) => (sum += i === 0 || r.c === rows[i - 1]!.c ? 0 : r.c > rows[i - 1]!.c ? r.v : -r.v));
  return { id: "0199a1b2-0000-7000-8000-0000000005ab", name: "OBV", definition: indicator("obv").id, params: indicator("obv").indicator.defaults, color: null, pane: "subplot", series: [{ name: "obv", kind: "line", v: obv }] };
}

/** The indicator scene with SMA computing from its 60th bar (`origin`) and VWAP on 1h (`calc`), as the kernel's legend words them. */
function badgesScene(): Tree {
  const tree = indicatorsScene();
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as { rows: Row[]; indicators: Indicator[] };
  const [sma, vwap] = ["0199a1b2-0000-7000-8000-0000000005a1", "0199a1b2-0000-7000-8000-0000000005a2"];
  const origin = bars.rows[60]!.t;
  const node = (id: string, params: object) => {
    const row = tree[`${chart}/indicators/${id}`] as { definition: { params: object } };
    return { ...row, definition: { ...row.definition, params: { ...row.definition.params, ...params } } };
  };
  return {
    ...tree,
    [`${chart}/series`]: {
      ...bars,
      indicators: bars.indicators.map((one) =>
        one.id === sma
          ? { ...one, meta: { ...one.meta!, origin }, v: one.v.map((v, i) => (i < 60 + 19 ? null : v)) }
          : one.id === vwap
            ? { ...one, meta: { ...one.meta!, legend: [...one.meta!.legend, { text: "1h", key: "calc" }] } }
            : one,
      ),
    },
    [`${chart}/indicators/${sma}`]: node(sma, { origin }),
    [`${chart}/indicators/${vwap}`]: node(vwap, { calc: "1h" }),
  };
}

const ES: Spec = { ...EQUITY, class: "future", tick: 0.25, multiplier: 50 };

/**
 * VWAP on its session anchor over `rows`, as the definition says (`hlc3` weighted by volume, restarting each session of
 * `hours`): the fake kernel's arithmetic over the bars held, not the kernel's figure.
 */
function sessionVwap(rows: Row[], hours: Hours): Bound {
  let [day, pv, volume] = ["", 0, 0];
  const vwap = rows.map((row) => {
    const date = clockOf(row.t, hours.shift).date;
    if (date !== day) [day, pv, volume] = [date, 0, 0];
    pv += ((row.h + row.l + row.c) / 3) * row.v;
    volume += row.v;
    return volume > 0 ? pv / volume : null;
  });
  const none = vwap.map(() => null);
  return {
    id: "0199a1b2-0000-7000-8000-0000000005a2",
    name: "VWAP",
    definition: indicator("vwap").id,
    params: { ...indicator("vwap").indicator.defaults, band_1: false },
    color: null,
    series: [
      { name: "vwap", kind: "line", v: vwap },
      { name: "upper_1", kind: "line", v: none },
      { name: "lower_1", kind: "line", v: none },
    ],
  };
}

/**
 * ESZ26 over two whole Globex days, Sun 18:00 to Tue 17:00 ET (2026-09-27 to 29), the 17:00-18:00 halt absent, 5m rows at
 * real ET times with TradeStation's futures bars linked (so RTH and ETH are both served), 30m, 1h and 4h switchable, each
 * in both views: RTH folded from 09:30 (the 16:00 bar short), ETH from the 18:00 open. Volume and a session-anchored VWAP
 * are computed over each view's own rows (`sessionVwap`), so the VWAP restarts at 09:30 in RTH and at 18:00 in ETH.
 */
function esSessionsScene(): Pick<Scene, "tree" | "timeframes"> {
  const globex = (day: number) => Array.from({ length: 276 }, (_, k) => Date.UTC(2026, 8, 27 + day, 22, 0) / 1000 + k * 300);
  const starts = [...globex(0), ...globex(1)];
  const close = (i: number) => 7_830 + 14 * (0.6 * Math.sin(i / 40) + 0.3 * Math.sin(i / 9) + 0.1 * Math.sin(i * 1.3));
  const on = (p: number) => Number((Math.round(p / 0.25) * 0.25).toFixed(2));
  const rows5: Row[] = starts.map((t, i) => {
    const [o, c] = [on(close(i - 1)), on(close(i))];
    const { minute } = clockOf(t);
    const reach = 0.5 + Math.abs(Math.sin(i * 0.9));
    return { t, o, h: on(Math.max(o, c) + reach), l: on(Math.min(o, c) - reach), c, v: (minute >= RTH.open && minute < RTH.close ? 2_400 : 500) + ((i * 7919) % 1_200) };
  });
  const views: [string, string, Hours][] = ["5m", "30m", "1h", "4h"].flatMap((tf) => [
    [tf, "extended", GLOBEX] as [string, string, Hours],
    [tf, "regular", RTH] as [string, string, Hours],
  ]);
  const chart = `desk/${DESK}/chart/1/series`;
  const trees = views.map(([tf, , hours]) => {
    const rows = fold(rows5, tf, hours);
    return boundScene((held) => [volumeBound(held), sessionVwap(held, hours)], chartScene("ESZ26", tf, rows, ES, []));
  });
  const first = trees[0]!;
  return {
    tree: { ...first, "data/coverage/future": COVERAGE.future! },
    timeframes: Object.fromEntries(views.map(([tf, session], k) => [`${tf}:${session}`, trees[k]![chart] as BarsNode])),
  };
}

/** ESZ26 on `timeframe` with Volume, SMA 20 and VWAP bound, the kernel holding no window yet. */
function longTree(timeframe: string, rows: Row[]): Tree {
  return boundScene((rows) => smaVwap(rows), chartScene("ESZ26", timeframe, rows, ES, []));
}

/** A live 1m pane of 32,500 bars, RSI bindable from the catalog, 6,500 5m bars to switch to. */
function longScene(): Pick<Scene, "tree" | "timeframes" | "binds"> {
  const rows = walk(32_500, 60, 7_830, 6, 0.25);
  const bars = `desk/${DESK}/chart/1/series`;
  return {
    tree: longTree("1m", rows),
    timeframes: { "5m": longTree("5m", walk(6_500, 300, 7_830, 6, 0.25))[bars] as BarsNode },
    binds: { [indicator("rsi").id]: looked("rsi@1", { length: 14 }, [{ name: "rsi", pane: "subplot" as const, color: null, kind: "line" as const, v: rsi(rows, 14) }])[0]! },
  };
}

/** The long pane with `--up` and its up candles (whose colours are the chart settings', not the token) Display-P3's
 *  pure green, outside sRGB. */
function p3Scene(): Pick<Scene, "tree" | "timeframes" | "binds" | "css"> {
  const green = "color(display-p3 0 1 0)";
  const long = longScene();
  const view = `desk/${DESK}/chart/1/view`;
  const was = long.tree[view] as { settings?: object };
  const settings = { ...was.settings, body_up: green, wick_up: green, border_up: green };
  return { ...long, tree: { ...long.tree, [view]: { ...was, settings } }, css: { "--up": green } };
}

/** The long pane's bars with a flat MA (`#ffff00`) and a horizontal (`#ff00ff`) inside its last 100 bars' range, in
 *  colours nothing else draws: `mock/app/sharp.ts` counts the device rows each, and a grid line, lights. */
function sharpScene(): Pick<Scene, "tree"> {
  const rows = walk(32_500, 60, 7_830, 6, 0.25);
  const recent = rows.slice(-100);
  const [lo, hi] = [Math.min(...recent.map((r) => r.l)), Math.max(...recent.map((r) => r.h))];
  const at = (k: number) => Number((lo + k * (hi - lo)).toFixed(2));
  const sma = { id: "0199a1b2-0000-7000-8000-0000000005e1", name: "MA", definition: indicator("sma").id, params: { period: 20 }, color: "#ffff00" };
  const tree = boundScene((rows) => [volumeBound(rows), { ...sma, series: [{ name: "SMA", kind: "line", v: rows.map(() => at(0.3)) }] }], chartScene("ESZ26", "1m", rows, ES, []));
  const chart = `desk/${DESK}/chart/1`;
  const line = "0199a1b2-0000-7000-8000-0000000005e2";
  return {
    tree: {
      ...tree,
      [`${chart}/objects`]: [{ id: line, kind: "horizontal", node: `${chart}/objects/${line}` }],
      [`${chart}/objects/${line}`]: {
        label: null,
        primitive: { kind: "horizontal", payload: { anchor: { kind: "price_only", price: at(0.7) } } },
        style: { color: 0xffff00ff, opacity: 1, width: 1, line_style: "solid" },
      },
    },
  };
}

/**
 * The desk with a 184.00 horizontal labelled "Range high", an unlabelled trendline under the session's lows,
 * a ray off two highs, a fib from the morning's high back to its low, a "Breakout?" note, and a long
 * from 182.40 with its stop at 181.50 and target at 183.80 over 20 bars of the first afternoon; alerts
 * crossing up at 186.00 and down at 181.20 under the 185.22 last, and one above 183.00 already fired.
 */
function drawingsScene(): Tree {
  const tree = deskScene("paper", 0);
  const chart = `desk/${DESK}/chart/1`;
  const rows = (tree[`${chart}/series`] as { rows: Row[] }).rows;
  const high = "0199a1b2-0000-7000-8000-0000000005b1";
  const trend = "0199a1b2-0000-7000-8000-0000000005b2";
  const ray = "0199a1b2-0000-7000-8000-0000000005b5";
  const fib = "0199a1b2-0000-7000-8000-0000000005b6";
  const text = "0199a1b2-0000-7000-8000-0000000005b7";
  const long = POSITION_ID;
  const point = (r: Row) => ({ kind: "time_price", time: r.t, price: r.l });
  const top = (r: Row) => ({ kind: "time_price", time: r.t, price: r.h });
  const style = { color: 0xffe8b04b, opacity: 1, width: 1, line_style: "solid" };
  const kinds: [string, string][] = [
    [high, "horizontal"],
    [trend, "trendline"],
    [ray, "trendline"],
    [fib, "fib_retracement"],
    [text, "text"],
    [long, "position"],
  ];
  return {
    ...tree,
    [`${chart}/objects`]: kinds.map(([id, kind]) => ({ id, kind, node: `${chart}/objects/${id}` })),
    [`desk/${DESK}/watches`]: [
      alertRow("wa1", "AAPL", "crosses_up", 186),
      alertRow("wa2", "AAPL", "crosses_down", 181.2),
      alertRow("wa3", "AAPL", "above", 183, { state: "triggered", fires: [{ at_utc: rows[60]!.t, price: 183.04, read: true }] }),
    ],
    [`${chart}/objects/${high}`]: {
      label: "Range high",
      primitive: { kind: "horizontal", payload: { anchor: { kind: "price_only", price: 184 } } },
      style,
    },
    [`${chart}/objects/${trend}`]: {
      label: null,
      primitive: { kind: "trendline", payload: { a: point(rows[20]!), b: point(rows.at(-20)!), extend_left: false, extend_right: true } },
      style: { ...style, color: 0xff6ea8fe },
    },
    [`${chart}/objects/${ray}`]: {
      label: null,
      primitive: { kind: "trendline", payload: { a: top(rows[40]!), b: top(rows[70]!), extend_left: false, extend_right: true } },
      style: { ...style, color: 0xff7fd1ae },
    },
    [`${chart}/objects/${fib}`]: {
      label: null,
      primitive: {
        kind: "fib_retracement",
        payload: { a: top(rows[100]!), b: point(rows[80]!), levels: [0, 0.236, 0.382, 0.5, 0.618, 0.786, 1], extend_right: true },
      },
      style: { ...style, color: 0xff9d8cf0 },
    },
    [`${chart}/objects/${text}`]: {
      label: "Breakout?",
      primitive: { kind: "text", payload: { anchor: { kind: "time_price", time: rows[124]!.t, price: 185.6 } } },
      style: { ...style, color: 0xffdad2c4 },
    },
    [`${chart}/objects/${long}`]: {
      label: null,
      primitive: {
        kind: "position",
        payload: {
          side: "long",
          entry: { kind: "time_price", time: rows[30]!.t, price: 182.4 },
          end: { kind: "time_only", time: rows[50]!.t },
          stop: 181.5,
          target: 183.8,
        },
      },
      style: { ...style, color: 0xffdad2c4 },
    },
  };
}

/** The long position drawing's id. */
const POSITION_ID = "0199a1b2-0000-7000-8000-0000000005b8";

/** The Risk $ the staged scene types on the long's bar. */
const POSITION_RISK = "225";

/** The drawings, and the morning's opening range boxed: 183.10–184.40 over its first half hour. */
function rectScene(): Tree {
  const tree = drawingsScene();
  const chart = `desk/${DESK}/chart/1`;
  const rows = (tree[`${chart}/series`] as { rows: Row[] }).rows;
  const id = "0199a1b2-0000-7000-8000-0000000005b3";
  return {
    ...tree,
    [`${chart}/objects`]: [...(tree[`${chart}/objects`] as unknown[]), { id, kind: "rectangle", node: `${chart}/objects/${id}` }],
    [`${chart}/objects/${id}`]: {
      label: "First half hour",
      primitive: {
        kind: "rectangle",
        payload: { a: { kind: "time_price", time: rows.at(-70)!.t, price: 183.1 }, b: { kind: "time_price", time: rows.at(-40)!.t, price: 184.4 } },
      },
      style: { color: 0xff5fb8d9, opacity: 1, width: 1, line_style: "solid" },
    },
  };
}

/** The drawings, and a vertical line at the session's last half hour. */
function verticalScene(): Tree {
  const tree = drawingsScene();
  const chart = `desk/${DESK}/chart/1`;
  const rows = (tree[`${chart}/series`] as { rows: Row[] }).rows;
  const id = "0199a1b2-0000-7000-8000-0000000005b4";
  return {
    ...tree,
    [`${chart}/objects`]: [...(tree[`${chart}/objects`] as unknown[]), { id, kind: "vertical", node: `${chart}/objects/${id}` }],
    [`${chart}/objects/${id}`]: {
      label: null,
      primitive: { kind: "vertical", payload: { anchor: { kind: "time_only", time: rows.at(-30)!.t } } },
      style: { color: 0xff5fb8d9, opacity: 1, width: 1, line_style: "dashed" },
    },
  };
}

/** The desk with one drawing of the strip's §2 kinds in the default line colour, its points at bar offsets and prices. */
function drawScene(kind: string, payload: (at: (i: number, price: number) => unknown, time: (i: number) => number) => Record<string, unknown>, label: string | null = null): Tree {
  const tree = deskScene("paper", 0);
  const chart = `desk/${DESK}/chart/1`;
  const rows = (tree[`${chart}/series`] as { rows: Row[] }).rows;
  const time = (i: number) => rows.at(i)!.t;
  const at = (i: number, price: number) => ({ kind: "time_price", time: time(i), price });
  const id = "0199a1b2-0000-7000-8000-0000000005c1";
  return {
    ...tree,
    [`${chart}/objects`]: [{ id, kind, node: `${chart}/objects/${id}` }],
    [`${chart}/objects/${id}`]: {
      label,
      primitive: { kind, payload: payload(at, time) },
      style: { color: 0xffdbdbdb, opacity: 1, width: 1, line_style: "solid" },
    },
  };
}

/** Every other drawing tool drawn alone: its points as bar offsets and prices, and a text kind's label. */
const DRAWN: [DrawingTool, string, [number, number][], string?][] = [
  ["pitchfork", "a pitchfork off a low, a high and a pullback", [[-130, 181.2], [-90, 184.4], [-60, 182.4]]],
  ["schiff_pitchfork", "a Schiff pitchfork", [[-130, 181.2], [-90, 184.4], [-60, 182.4]]],
  ["modified_schiff_pitchfork", "a modified Schiff pitchfork", [[-130, 181.2], [-90, 184.4], [-60, 182.4]]],
  ["inside_pitchfork", "an inside pitchfork", [[-130, 181.2], [-90, 184.4], [-60, 182.4]]],
  ["fib_time_zone", "a fib time zone, its Fibonacci bar counts", [[-130, 181.4], [-120, 182.4]]],
  ["fib_speed_resistance_fan", "a fib speed resistance fan", [[-130, 181.2], [-70, 184.4]]],
  ["trend_based_fib_time", "a trend-based fib time", [[-130, 181.2], [-100, 184.4], [-80, 182.4]]],
  ["fib_circles", "fib circles", [[-90, 182.4], [-70, 183.6]]],
  ["fib_spiral", "a fib spiral", [[-90, 182.4], [-75, 183.4]]],
  ["fib_speed_resistance_arcs", "fib speed resistance arcs", [[-120, 181.4], [-80, 184.2]]],
  ["fib_wedge", "a fib wedge", [[-120, 182.6], [-60, 184.4], [-60, 181.4]]],
  ["pitchfan", "a pitchfan", [[-130, 181.2], [-90, 184.4], [-60, 182.4]]],
  ["gann_box", "a Gann box", [[-120, 181.4], [-60, 184.4]]],
  ["gann_square_fixed", "a Gann square fixed", [[-120, 181.4], [-60, 184.4]]],
  ["gann_square", "a Gann square", [[-120, 181.4], [-60, 184.4]]],
  ["gann_fan", "a Gann fan", [[-130, 181.2], [-100, 183.0]]],
  ["xabcd_pattern", "an XABCD pattern", [[-140, 181.4], [-115, 184.6], [-95, 182.6], [-75, 184.0], [-50, 181.8]]],
  ["cypher_pattern", "a cypher pattern", [[-140, 181.4], [-115, 184.0], [-95, 182.6], [-75, 184.8], [-50, 182.0]]],
  ["head_and_shoulders", "a head and shoulders", [[-150, 181.4], [-130, 183.6], [-115, 182.2], [-95, 184.8], [-75, 182.2], [-55, 183.6], [-35, 181.4]]],
  ["abcd_pattern", "an ABCD pattern", [[-130, 181.4], [-105, 184.0], [-85, 182.4], [-55, 185.0]]],
  ["triangle_pattern", "a triangle pattern", [[-130, 181.4], [-110, 184.6], [-90, 182.0], [-70, 184.0]]],
  ["three_drives_pattern", "a three drives pattern", [[-150, 181.2], [-130, 182.8], [-115, 182.0], [-95, 183.8], [-80, 183.0], [-60, 184.8], [-40, 183.4]]],
  ["elliott_impulse_wave", "an Elliott impulse wave", [[-150, 181.2], [-130, 183.0], [-115, 182.0], [-90, 184.6], [-75, 183.6], [-50, 185.2]]],
  ["elliott_correction_wave", "an Elliott correction wave", [[-120, 185.0], [-95, 182.6], [-75, 184.0], [-50, 181.6]]],
  ["elliott_triangle_wave", "an Elliott triangle wave", [[-150, 181.2], [-130, 185.0], [-110, 181.8], [-90, 184.4], [-70, 182.4], [-50, 183.8]]],
  ["elliott_double_combo_wave", "an Elliott double combo wave", [[-120, 185.0], [-95, 182.6], [-75, 184.0], [-50, 181.6]]],
  ["elliott_triple_combo_wave", "an Elliott triple combo wave", [[-150, 185.0], [-130, 182.6], [-110, 184.0], [-90, 181.8], [-70, 183.2], [-50, 181.2]]],
  ["cyclic_lines", "cyclic lines every twenty bars", [[-140, 182.4], [-120, 182.4]]],
  ["time_cycles", "time cycles", [[-140, 182.4], [-110, 182.4]]],
  ["sine_line", "a sine line", [[-140, 181.6], [-120, 184.2]]],
  ["position_forecast", "a position forecast", [[-90, 182.6], [-40, 184.4]]],
  ["bars_pattern", "a bars pattern", [[-140, 182.0], [-100, 183.0]]],
  ["ghost_feed", "a ghost feed", [[-60, 183.0], [-40, 184.2], [-20, 183.4], [-5, 184.6]]],
  ["sector", "a sector", [[-100, 182.4], [-60, 184.6], [-60, 181.4]]],
  ["anchored_vwap", "an anchored VWAP from the morning", [[-150, 182.0]]],
  ["fixed_range_volume_profile", "a fixed range volume profile", [[-140, 182.0], [-60, 183.0]]],
  ["anchored_volume_profile", "an anchored volume profile", [[-120, 182.0]]],
  ["brush", "a brush stroke", [[-120, 182.0], [-115, 182.6], [-108, 183.2], [-100, 183.4], [-92, 183.0], [-85, 182.8], [-78, 183.4], [-70, 184.0]]],
  ["highlighter", "a highlighter stroke", [[-120, 183.6], [-110, 183.7], [-100, 183.6], [-90, 183.8], [-80, 183.7], [-70, 183.8]]],
  ["arrow_marker", "an arrow marker", [[-110, 181.8], [-70, 183.8]]],
  ["arrow", "an arrow", [[-110, 181.8], [-70, 183.8]]],
  ["arrow_mark_up", "an arrow mark up under a low", [[-80, 181.6]]],
  ["arrow_mark_down", "an arrow mark down over a high", [[-80, 184.6]]],
  ["rotated_rectangle", "a rotated rectangle", [[-120, 181.6], [-60, 184.0], [-70, 182.4]]],
  ["path", "a path", [[-130, 181.6], [-110, 183.6], [-90, 182.6], [-60, 184.6]]],
  ["circle", "a circle", [[-90, 183.0], [-70, 183.0]]],
  ["ellipse", "an ellipse", [[-110, 183.0], [-70, 183.0], [-90, 184.2]]],
  ["polyline", "a polyline", [[-130, 181.6], [-110, 183.6], [-90, 182.6], [-60, 184.6]]],
  ["triangle", "a triangle", [[-120, 181.6], [-90, 184.6], [-60, 182.0]]],
  ["arc", "an arc", [[-120, 181.8], [-60, 181.8], [-90, 184.4]]],
  ["curve", "a curve", [[-120, 181.8], [-60, 182.4], [-90, 185.0]]],
  ["double_curve", "a double curve", [[-130, 182.0], [-60, 183.6], [-110, 185.0], [-80, 181.0]]],
  ["note", "a note's anchor on a bar, its label up and to the right", [[-110, 182.6], [-80, 183.6]], "Earnings run"],
  ["price_note", "a price note", [[-110, 182.0], [-80, 183.6]]],
  ["pin", "a pin", [[-80, 184.4]]],
  ["table", "a table", [[-120, 184.6]], "Level\tPrice\nHigh\t184.40\nLow\t181.20"],
  ["callout", "a callout", [[-90, 182.4], [-110, 184.6]], "Breakout"],
  ["comment", "a comment", [[-80, 184.4]], "Watch the open"],
  ["price_label", "a price label", [[-80, 183.4]]],
  ["signpost", "a signpost", [[-80, 184.2]], "Gap"],
  ["flag_mark", "a flag mark", [[-80, 184.6]]],
  ["emoji", "an emoji", [[-80, 184.6]], "🚀"],
  ["sticker", "a sticker", [[-80, 184.6]], "rocket"],
  ["icon", "an icon", [[-80, 184.6]], "thumbs-up"],
];

/** Every §2 kind drawn alone: the strip's Lines, Channels, Fibonacci and Measurers. */
const DRAW_SCENES: [string, string, () => Tree][] = [
  ["trend", "a trendline under two lows", () => drawScene("trendline", (at) => ({ a: at(-120, 181.2), b: at(-30, 183.6), extend_left: false, extend_right: false }))],
  ["ray", "a ray off two lows to the right edge", () => drawScene("trendline", (at) => ({ a: at(-120, 181.2), b: at(-60, 182.4), extend_left: false, extend_right: true }))],
  ["info", "an info line, its change, bars and span beside its end", () => drawScene("drawing", (at) => ({ tool: "info_line", points: [at(-110, 181.4), at(-40, 184.2)] }))],
  ["extended", "an extended line through two lows, both ways", () => drawScene("trendline", (at) => ({ a: at(-100, 181.6), b: at(-60, 182.4), extend_left: true, extend_right: true }))],
  ["angle", "a trend angle, its degrees at its start", () => drawScene("drawing", (at) => ({ tool: "trend_angle", points: [at(-110, 181.4), at(-50, 184.0)] }))],
  ["hline", "a horizontal line at 184.00", () => drawScene("horizontal", () => ({ anchor: { kind: "price_only", price: 184 } }))],
  ["hray", "a horizontal ray from the morning at 183.00", () => drawScene("drawing", (at) => ({ tool: "horizontal_ray", points: [at(-90, 183)] }))],
  ["vline", "a vertical line at the last half hour", () => drawScene("vertical", (_, time) => ({ anchor: { kind: "time_only", time: time(-30) } }))],
  ["cross", "a cross line at 183.00 an hour and a half back", () => drawScene("drawing", (at) => ({ tool: "cross_line", points: [at(-18, 183)] }))],
  ["channel", "a parallel channel over the climb", () => drawScene("drawing", (at) => ({ tool: "parallel_channel", points: [at(-130, 180.8), at(-30, 183.6), at(-80, 184.2)] }))],
  ["regression", "a regression trend over the last hundred bars", () => drawScene("drawing", (at) => ({ tool: "regression_trend", points: [at(-110, 182), at(-10, 184)] }))],
  ["flat", "a flat top over a rising bottom", () => drawScene("drawing", (at) => ({ tool: "flat_top_bottom", points: [at(-120, 181.2), at(-40, 183.4), at(-80, 185)] }))],
  ["disjoint", "a disjoint channel", () => drawScene("drawing", (at) => ({ tool: "disjoint_channel", points: [at(-120, 181.4), at(-60, 183.4), at(-60, 185)] }))],
  [
    "fib",
    "a fib retracement from the low to the high, in the level colours",
    () => drawScene("fib_retracement", (at) => ({ a: at(-120, 181.0), b: at(-30, 185.0), levels: [0, 0.236, 0.382, 0.5, 0.618, 0.786, 1], extend_right: false })),
  ],
  [
    "fibext",
    "a trend-based fib extension",
    () => drawScene("drawing", (at) => ({ tool: "trend_based_fib_extension", points: [at(-130, 181), at(-90, 183), at(-60, 182)], levels: [0, 0.236, 0.382, 0.5, 0.618, 0.786, 1, 1.618] })),
  ],
  [
    "fibchannel",
    "a fib channel",
    () => drawScene("drawing", (at) => ({ tool: "fib_channel", points: [at(-130, 180.8), at(-30, 183.2), at(-80, 181.6)], levels: [0, 0.236, 0.382, 0.5, 0.618, 0.786, 1] })),
  ],
  ["pricerange", "a price range, its change, percent and ticks", () => drawScene("drawing", (at) => ({ tool: "price_range", points: [at(-100, 181.6), at(-60, 184.2)] }))],
  ["daterange", "a date range, its bars, span and volume", () => drawScene("drawing", (at) => ({ tool: "date_range", points: [at(-100, 182), at(-40, 183.4)] }))],
  ["dprange", "a date and price range down, its three lines", () => drawScene("drawing", (at) => ({ tool: "date_and_price_range", points: [at(-100, 184.6), at(-50, 182.2)] }))],
  ...DRAWN.map(([tool, what, points, label]): [string, string, () => Tree] => [
    tool,
    what,
    () => drawScene("drawing", (at) => ({ tool, points: points.map(([i, price]) => at(i, price)), ...(defaultLevels(tool) ? { levels: defaultLevels(tool) } : {}) }), label ?? null),
  ]),
];

/** A `get/search` row under All: the kernel names its class and provider. */
const row = (symbol: string, name: string | null, cls: string, provider: string) => ({ symbol, name, class: cls, provider });
/** `get/search` under All over `rows`, in the kernel's ranked order. */
const found = (rows: unknown[]) => ({ product: "search", count: rows.length, rows });
/** "AA" under All: four equities and a coin, for the Watchlist's add. */
const SEARCH_AA = found([
  row("AA", "Alcoa Corporation", "equity", "alpaca"),
  row("AAL", "American Airlines Group Inc.", "equity", "alpaca"),
  row("AAON", "AAON, Inc.", "equity", "alpaca"),
  row("AAPL", "Apple Inc.", "equity", "alpaca"),
  row("AAVE/USD", "Aave", "crypto", "alpaca"),
]);

/** "SPX" under All, ranked: the index's exact match, then seven equities (the seventh past `PER_CLASS`), then a coin. */
/** `get/search` for AAPL under All: Apple first, then the ETFs on it and a call. */
const SEARCH_AAPL = found([
  { ...row("AAPL", "Apple Inc.", "equity", "alpaca"), exchange: "NASDAQ", mic: "XNAS" },
  { ...row("AAPU", "Direxion Daily AAPL Bull 2X Shares", "equity", "alpaca"), exchange: "NASDAQ", mic: "XNAS" },
  { ...row("AAPD", "Direxion Daily AAPL Bear 1X Shares", "equity", "alpaca"), exchange: "NASDAQ", mic: "XNAS" },
  { ...row("AAPB", "GraniteShares 2x Long AAPL Daily ETF", "equity", "alpaca"), exchange: "NASDAQ", mic: "XNAS" },
  row("AAPL251017C00190000", "AAPL Oct 17 2025 190 Call", "option", "alpaca"),
]);
const SEARCH_SPX = found([
  row("$SPX", "S&P 500", "index", "robinhood-agentic"),
  row("SPXC", "SPX Technologies, Inc.", "equity", "alpaca"),
  row("SPXL", "Direxion Daily S&P 500 Bull 3X Shares", "equity", "alpaca"),
  row("SPXU", "ProShares UltraPro Short S&P500", "equity", "alpaca"),
  row("SPXS", "Direxion Daily S&P 500 Bear 3X Shares", "equity", "alpaca"),
  row("SPXT", "ProShares S&P 500 Ex-Technology ETF", "equity", "alpaca"),
  row("SPXE", "ProShares S&P 500 Ex-Energy ETF", "equity", "alpaca"),
  row("SPXV", "ProShares S&P 500 Ex-Health Care ETF", "equity", "alpaca"),
  row("SPX-USD", null, "crypto", "alpaca"),
]);

/** The paper desk's pane in a brick style (Renko) on the ATR box. */
function renkoScene(style = "renko", box: number | null = null): Tree {
  const tree = deskScene("paper", 0);
  const view = `desk/${DESK}/chart/1/view`;
  return { ...tree, [view]: { ...(tree[view] as Record<string, unknown>), style, box } };
}

/** The paper desk with `answers` for the symbol search. */
function searchScene(answers: Tree): Tree {
  return { ...deskScene("paper", 0), ...answers };
}

/** A one-symbol `get/bars` answer off Alpaca: one 5m part of `t` and `c`, each bar flat at its close, `v` each. */
function barsAnswer(symbol: string, cls: string, t: number[], c: number[], v: number) {
  const rows = { timeframe: "5m", adjustment: "split-spinoff", dataset_id: null, t, o: c, h: c, l: c, c, v: c.map(() => v), knowable_utc: t.map((at) => at + 300) };
  const part = { symbol, class: cls, provider: "alpaca", source: "vendor", fetched_at_utc: NOW, through_utc: null, count: t.length, clamped: false, rows, error: null, cost_usd: null };
  return { product: "bars", parts: [part], missing: [] };
}

/**
 * AAPL 5m with MSFT and QQQ to compare: `get/bars` for each over the pane's
 * bars, MSFT missing four bars mid-session (a gap in its line), and
 * `get/search` for each, which the add picks from.
 */
/** A compared symbol's `get/bars` answer over `rows`, closes only, the rows `skip` names missing. */
function compareSeries(rows: Row[], symbol: string, mid: number, drift: number, skip: (i: number) => boolean = () => false) {
  const kept = rows.flatMap((row, i) => (skip(i) ? [] : [{ t: row.t, c: Number((mid + drift * (i / rows.length) + 0.012 * mid * Math.sin(i / 7)).toFixed(2)) }]));
  return barsAnswer(
    symbol,
    symbol.length > 15 ? "option" : "equity",
    kept.map((row) => row.t),
    kept.map((row) => row.c),
    10_000,
  );
}

function compareScene(): Tree {
  const tree = deskScene("paper", 0);
  const rows = (tree[`desk/${DESK}/chart/1/series`] as { rows: Row[] }).rows;
  const [from, to] = [rows[0]!.t, rows.at(-1)!.t];
  const series = (symbol: string, mid: number, drift: number, skip: (i: number) => boolean) => compareSeries(rows, symbol, mid, drift, skip);
  const found = (symbol: string, name: string) => ({ product: "search", count: 1, rows: [{ symbol, name, class: "equity", provider: "alpaca" }] });
  return {
    ...tree,
    [barsPath("equity:MSFT", "5m", from, to)]: series("MSFT", 430, -9, (i) => i >= 100 && i < 104),
    [barsPath("equity:QQQ", "5m", from, to)]: series("QQQ", 480, 14, () => false),
    "get/search?search=MSFT": found("MSFT", "Microsoft Corporation"),
    "get/search?search=QQQ": found("QQQ", "Invesco QQQ Trust"),
  };
}

/** Outside NYSE's regular session, weekends included. */
const offRth = (t: number) => {
  const at = new Date(t * 1000);
  const minute = at.getUTCHours() * 60 + at.getUTCMinutes();
  return [0, 6].includes(at.getUTCDay()) || minute < 13 * 60 + 30 || minute >= 20 * 60;
};

/** `tree` with the High and Low labels and lines on, Labels › High and low price labels (off by default). */
function withHilo(tree: Tree): Tree {
  const view = `desk/${DESK}/chart/1/view`;
  const was = tree[view] as { settings?: object };
  return { ...tree, [view]: { ...was, settings: { ...was.settings, high_low_value: true, high_low_line: true } } };
}

/** AAPL 5m over two sessions, its last close inside the window's range: the High and Low tags clear of the last. */
const hiloScene = (): Tree => withHilo(chartScene("AAPL", "5m", walk(156, 300, 184, 1.6, 0.01, offRth), EQUITY, []));
/** AAPL 5m over two sessions with its quote, the price axis's other Labels and Lines on: the symbol's name, the previous day's close, the bid and ask. */
function levelsScene(): Tree {
  const rows = walk(156, 300, 184, 1.6, 0.01, offRth);
  const last = rows.at(-1)!.c;
  // The quote a cent either side of the last close.
  const quote = { bid: (last - 0.01).toFixed(2), ask: (last + 0.01).toFixed(2), bid_size: "300", ask_size: "200" };
  const tree: Tree = {
    ...chartScene("AAPL", "5m", rows, EQUITY, []),
    "get/quotes?symbols=equity:AAPL": quoteBody("AAPL", "equity", { price: last.toFixed(2), size: "100" }, quote),
  };
  const view = `desk/${DESK}/chart/1/view`;
  const was = tree[view] as { settings?: object };
  const on = { symbol_label: true, prev_close_value: true, prev_close_line: true, bid_ask_value: true, bid_ask_line: true };
  return { ...tree, [view]: { ...was, settings: { ...was.settings, ...on } } };
}
/** The hilo chart with its candles' borders in magenta, which no other mark on it wears: a border is a magenta pixel. */
function bordersScene(): Tree {
  const tree = hiloScene();
  const view = `desk/${DESK}/chart/1/view`;
  return { ...tree, [view]: { ...(tree[view] as object), settings: { border_up: "#ff00ff", border_down: "#ff00ff" } } };
}

/** The same window, its last bar closing at the window's high: the High tag yields to the last tag. */
function hiloClashScene(): Tree {
  const rows = walk(156, 300, 184, 1.6, 0.01, offRth);
  const top = Math.max(...rows.map((row) => row.h));
  // The close is the window's high, a tie: High above the last tag.
  rows[rows.length - 1] = { ...rows.at(-1)!, o: Number((top - 0.3).toFixed(2)), c: top, h: top };
  return withHilo(chartScene("AAPL", "5m", rows, EQUITY, []));
}

/** AAPL 1m over two sessions, the view on the last one's day: the range bar's 1D pressed. */
function dateRangeScene(): Tree {
  const rows = walk(780, 60, 184, 1.2, 0.01, offRth);
  const tree = chartScene("AAPL", "1m", rows, EQUITY, []);
  const view = `desk/${DESK}/chart/1/view`;
  const last = rows.at(-1)!.t;
  const start = rows.findLast((row) => row.t <= last - (last % 86_400))!.t;
  return { ...tree, [view]: { ...(tree[view] as object), visible_range: { start_utc: start, end_utc: last } } };
}

/** The view the agent set over the wire: log scale, SPY compared, the profile on; the window draws it unprompted. */
function agentViewScene(): Tree {
  const tree = deskScene("paper", 0);
  const chart = `desk/${DESK}/chart/1`;
  const rows = (tree[`${chart}/series`] as { rows: Row[] }).rows;
  return {
    ...tree,
    [`${chart}/view`]: { ...(tree[`${chart}/view`] as Record<string, unknown>), scale: "log", compare: ["SPY"], profile: true },
    [barsPath("equity:SPY", "5m", rows[0]!.t, rows.at(-1)!.t)]: compareSeries(rows, "SPY", 560, 6),
  };
}

/** The agent's `set_visible_range` over the open window: bars `AGENT_RANGE` of pane 1, pushed as a `view` frame. */
const AGENT_RANGE: [number, number] = [40, 100];
function agentRangeScene(): { tree: Tree; frames: NonNullable<Scene["frames"]> } {
  const tree = deskScene("paper", 0);
  const view = `desk/${DESK}/chart/1/view`;
  const rows = (tree[`desk/${DESK}/chart/1/series`] as { rows: Row[] }).rows;
  const visible_range = { start_utc: rows[AGENT_RANGE[0]]!.t, end_utc: rows[AGENT_RANGE[1]]!.t };
  return { tree, frames: [{ event: "changed", path: view, set: { [view]: { ...(tree[view] as object), visible_range } } }] };
}

/** The agent's point on pane 1 on a bar's high: `back` bars from the last, or a day before the first loaded bar when null. */
function agentPointScene(back: number | null): Tree {
  const tree = deskScene("paper", 0);
  const rows = (tree[`desk/${DESK}/chart/1/series`] as { rows: Row[] }).rows;
  const bar = rows.at(-(back ?? rows.length))!;
  const time = back === null ? bar.t - 86_400 : bar.t;
  return { ...tree, "ui/point": { desk: DESK, pane: 1, time, price: bar.h, label: "stop here", at_utc: NOW } };
}

/** The agent's takeaway over chart pane 1 left and a watchlist pane 2 right: a level fact at a bar's high in view, a pane
 *  fact on the watchlist and a plain fact, pane 1 spotlit. */
function agentTakeawayScene(): Tree {
  const tree = deskScene("paper", 0);
  const layout = tree[`desk/${DESK}/layout`] as LayoutNode;
  const bar = (tree[`desk/${DESK}/chart/1/series`] as { rows: Row[] }).rows.at(-20)!;
  return {
    ...tree,
    [`desk/${DESK}/layout`]: {
      ...layout,
      layout: { kind: "tree", value: { root: { split: { id: 3, dir: "row", at: 16, a: { stack: { panes: [1], active: 1 } }, b: { stack: { panes: [2], active: 2 } } } }, focused: 1 } },
      panes: [...layout.panes, { paneId: 2, kind: "watchlist" }],
    },
    [`desk/${DESK}/takeaway`]: {
      desk: DESK,
      headline: "AAPL holds **its breakout high**",
      tally: "9 inputs · 3 matter",
      facts: [
        { tone: "up", label: "Breakout", value: `**${bar.h.toFixed(2)}** held on **two** retests`, to: [{ pane: 1, price: bar.h }], note: false, bars: [], sketch: null },
        { tone: "accent", label: "Watchlist", value: "AAPL **leads** the list on the day", to: [{ pane: 2, price: null }], note: false, bars: [], sketch: null },
        { tone: "ink", label: "Volume", value: "in line with its 20-day average", to: [], note: false, bars: [], sketch: null },
      ],
      aside: { items: ["CPI", "breadth"], why: "neither moved the open" },
      next: null,
      asks: ["Where does the stop sit?", "Size it for 1% risk"],
      chat: null,
      spotlight: [1],
      at_utc: NOW,
    },
  };
}

/** `agentTakeawayScene` posted by Antigravity, with the agent's AAPL bracket staged on the paper book. */
function agentProposalTakeawayScene(): Tree {
  const take = agentTakeawayScene();
  const ticket = TICKET[`trading/${PAPER}/ticket`] as Record<string, unknown>;
  return {
    ...take,
    [`desk/${DESK}/takeaway`]: { ...(take[`desk/${DESK}/takeaway`] as object), chat: { session: "0199a1b2-0000-7000-8000-00000000a11d", agent: "antigravity", name: "Antigravity" } },
    [`trading/${PAPER}/ticket`]: {
      ...ticket,
      actor: { chip: "PROPOSAL · agent", rationale: "", verbatim: "The agent stages through the same catalog your click uses; sending waits for you or an approval.", origin: [] },
    },
  };
}

/** `agentTakeawayScene` held while its ask is pressed: the chat's turn runs (its question the takeaway's ask), names no pane yet. */
function agentRecountScene(): Pick<Scene, "tree" | "hands" | "chats" | "settings"> {
  const thread = threadScene();
  const take = agentTakeawayScene();
  const chat = (thread.tree[`agent/chats/${DESK}`] as ReturnType<typeof barChat>[])[0]!;
  const ask = "Where does the stop sit?";
  const held = take[`desk/${DESK}/takeaway`] as { facts: { to: { pane: number }[] }[] };
  return {
    ...thread,
    tree: {
      ...thread.tree,
      [`desk/${DESK}/layout`]: take[`desk/${DESK}/layout`],
      // Only the chart is pointed at, so the watchlist is what dims.
      [`desk/${DESK}/takeaway`]: { ...held, facts: held.facts.map((fact) => (fact.to.some((at) => at.pane === 2) ? { ...fact, to: [] } : fact)), asks: [ask], chat: { session: chat.session, agent: "claude", name: "Claude Code" } },
    },
    chats: { [DESK]: { session: chat.session, frames: [["prompt", { text: ask, mentions: [], images: [] }]] } },
    settings: { ...thread.settings, "taji.agent": "" },
  };
}

/** The fixture's symbol rows, its section row left out: AAPL, ES.c.0, BTC/USD, an AAPL call, $SPX.X. */
type Listed = Record<string, unknown> & { symbol: string };
const LISTED = watchlist.rows.filter((row) => !("section" in row)) as Listed[];

/** `base` as `symbol` at `last`, `change` on the previous close, in session (no extended-hours figures, no added column's cell). */
function quoted(base: Listed, symbol: string, last: number, change: number, more: Partial<Listed> = {}): Listed {
  const prev = Math.round((last - change) * 100) / 100;
  const added = (base.added as unknown[]).map(() => null);
  return { ...base, symbol, last: String(last), prev_close: String(prev), change: String(change), change_pct: String((change / prev) * 100), session_close: null, ext_change: null, ext_change_pct: null, added, ...more };
}

/** A `###` section row, as the kernel reads it. */
const section = (name: string) => ({ symbol: `###${name}`, section: name });

/**
 * The default Watchlist: its sections and order
 * (Indices, Stocks, Futures, Crypto) at made-up figures, SPY listed under Stocks after the
 * close: it closed 670.00, 0.50 down, and trades 670.25 post-market.
 */
function defaultList() {
  const [equity, future, crypto, , index] = LISTED;
  const spy = quoted(equity!, "SPY", 670.25, -0.25, { volume: "20000000", session_close: "670.00", ext_change: "0.25", ext_change_pct: String((0.25 / 670) * 100) });
  const live = { refused: null, source: "alpaca" };
  return {
    ...watchlist,
    rows: [
      section("Indices"),
      quoted(index!, "$SPX", 7_800, -8.5),
      quoted(index!, "$NDX", 24_600, -218.5),
      quoted(index!, "$DJI", 46_300, 205),
      quoted(index!, "$VIX", 16.3, 0.4),
      quoted(index!, "$DXY", 97.8, 0.3),
      section("Stocks"),
      quoted(equity!, "AAPL", 250, 4),
      quoted(equity!, "TSLA", 400, -8),
      quoted(equity!, "NFLX", 1_200, -15),
      spy,
      section("Futures"),
      quoted(future!, "ES.c.0", 6_700, 12.5),
      quoted(future!, "NQ.c.0", 24_800, -60),
      quoted(future!, "CL.c.0", 62.5, -0.3),
      section("Crypto"),
      quoted(crypto!, "BTC/USD", 114_000, 1_400, live),
      quoted(crypto!, "ETH/USD", 4_100, 96, live),
    ],
  };
}

/** The default list as one of three, AAPL and NFLX flagged green, TSLA red and ES.c.0 blue. */
function flaggedTree(): Tree {
  return {
    ...axisScene(TICKER),
    [`desk/${DESK}/watchlist`]: {
      ...defaultList(),
      lists: [
        { name: "Watchlist", symbols: 14 },
        { name: "Ready", symbols: 20 },
        { name: "rates", symbols: 1 },
      ],
      flags: { AAPL: "green", NFLX: "green", TSLA: "red", "ES.c.0": "blue" },
    },
  };
}

/** The SPY layout: SPY 1D charted with Volume beside the default Watchlist. */
function spyScene(): Tree {
  // SPY's daily volume is tens of millions of shares; the last bar's is 20 M.
  // The last bar forms, as it does in session.
  const bars = walk(220, 86_400, 668, 14, 0.01).map((bar, i, all) => (i === all.length - 1 ? { ...bar, v: 20_000_000, closed: false } : { ...bar, v: bar.v * 10_000 }));
  const tree = boundScene((rows) => [volumeBound(rows)], chartScene("SPY", "D", bars, EQUITY, []));
  return {
    ...tree,
    // Alpaca's asset row: NYSE Arca, which the legend titles AMEX.
    "get/search?class=equity&search=SPY": { rows: [{ symbol: "SPY", name: "SPDR S&P 500 ETF TRUST", exchange: "ARCA", class: "us_equity" }] },
    [`desk/${DESK}/watchlist`]: defaultList(),
  };
}

const RSI_ID = "0199a1b2-0000-7000-8000-0000000005a1";

/** The SPY layout titles the symbol by its ticker (Settings, Status line, Title). */
const TICKER = { settings: { title_source: "ticker" } };

/** The SPY layout with the price axis's picks `patch` on its view. */
function axisScene(patch: Record<string, unknown>): Tree {
  const tree = spyScene();
  const view = `desk/${DESK}/chart/1/view`;
  return { ...tree, [view]: { ...(tree[view] as object), ...patch } };
}

/**
 * SPY on `source`'s bars (5m, else `timeframe`) as the bottom bar's surface reads it: the view picks RTH and no ADJ,
 * and `data/coverage` lists Alpaca's dividend adjustment. The clock is `NOW`, inside the regular session, so SPY's
 * Watchlist row carries no extended-hours figures and Details names no post-market.
 */
function bottomScene(source = "alpaca", timeframe = "5m"): Tree {
  const tree = chartScene("SPY", timeframe, walk(200, 300, 668, 2, 0.01), EQUITY, []);
  const chart = `desk/${DESK}/chart/1`;
  const list = defaultList();
  return {
    ...tree,
    [`desk/${DESK}/watchlist`]: { ...list, rows: list.rows.map((row) => (row.symbol === "SPY" ? { ...row, session_close: null, ext_change: null, ext_change_pct: null } : row)) },
    [`${chart}/view`]: { ...(tree[`${chart}/view`] as object), ...TICKER, session: "regular", adjust_dividends: false },
    [`${chart}/series`]: { ...(tree[`${chart}/series`] as object), source },
  };
}

/** `bottomScene`'s BE twice side by side: 5m on Robinhood's bars at 24h left, 1D on TradeStation's at RTH right and focused. */
function perPaneScene(): Tree {
  const tree = chartScene("BE", "5m", walk(200, 300, 28, 0.6, 0.01), EQUITY, []);
  const weekend = (t: number) => [0, 6].includes(new Date(t * 1000).getUTCDay());
  const daily = walk(120, 86_400, 27, 2, 0.01, weekend).map((row) => ({ ...row, t: row.t + 4 * 3600 }));
  const [one, two] = [`desk/${DESK}/chart/1`, `desk/${DESK}/chart/2`];
  const layout: LayoutNode = {
    layout: {
      kind: "tree",
      value: {
        root: { split: { id: 3, dir: "row", at: 12, a: { stack: { panes: [1], active: 1 } }, b: { stack: { panes: [2], active: 2 } } } },
        focused: 2,
      },
    },
    popup: null,
    chart_pane_id: 2,
    sync: { symbol: false, interval: false, crosshair: true },
    panes: [
      { paneId: 1, kind: "chart", symbol: "BE", timeframe: "5m" },
      { paneId: 2, kind: "chart", symbol: "BE", timeframe: "D" },
    ],
  };
  const view = tree[`${one}/view`] as Record<string, unknown>;
  const bars = tree[`${one}/series`] as Record<string, unknown>;
  return {
    ...tree,
    [`desk/${DESK}/layout`]: layout,
    [`${one}/view`]: { ...view, session: "24h", adjust_dividends: false },
    [`${one}/series`]: { ...bars, source: "robinhood-agentic" },
    [`${two}/view`]: {
      ...view,
      timeframe: "D",
      session: "regular",
      adjust_dividends: false,
      bar_count: daily.length,
      price_range: { low: String(Math.min(...daily.map((r) => r.l))), high: String(Math.max(...daily.map((r) => r.h))) },
    },
    [`${two}/series`]: { ...bars, source: "tradestation", count: daily.length, extent: { first_utc: daily[0]!.t, last_utc: daily.at(-1)!.t }, rows: daily },
    [`${two}/objects`]: [],
  };
}

/** The SPY layout with RSI 14 bound and the stack `panes` (`view.panes`): by default price over Volume over RSI, 2:1:1. */
function paneScene(panes = [STACK_MAIN, stackPane([VOLUME_ID]), stackPane([RSI_ID])]): Tree {
  const tree = spyScene();
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as { rows: Row[]; indicators: unknown[] };
  return {
    ...tree,
    [`${chart}/view`]: { ...(tree[`${chart}/view`] as object), panes },
    [`${chart}/series`]: { ...bars, indicators: [...bars.indicators, ...looked("rsi@1", { length: 14 }, [{ id: RSI_ID, name: "rsi", pane: "subplot", color: null, kind: "line", v: rsi(bars.rows, 14) }])] },
    [`${chart}/indicators/${RSI_ID}`]: {
      id: RSI_ID,
      node: `${chart}/indicators/${RSI_ID}`,
      definition: { id: indicator("rsi").id, params: { length: 14 }, source: "RSI", pane: "subplot" },
      series: [],
    },
  };
}
const VOLUME_ID = "0199a1b2-0000-7000-8000-0000000005a0";

/** `paneScene` with RSI 14 in a strip on the side `strip` of the price, and a fib retracement over the last hundred bars, from their high to their low (RSI below) or low to high (RSI above), its 1.618 to 4.236 levels past the price pane into RSI's. */
function fibPaneScene(strip: "below" | "above"): Tree {
  const tree = paneScene(strip === "below" ? [STACK_MAIN, stackPane([RSI_ID])] : [stackPane([RSI_ID]), STACK_MAIN]);
  const chart = `desk/${DESK}/chart/1`;
  const rows = (tree[`${chart}/series`] as { rows: Row[] }).rows;
  const last = rows.slice(-100);
  const [hi, lo] = [Math.max(...last.map((row) => row.h)), Math.min(...last.map((row) => row.l))];
  const at = (i: number, price: number) => ({ kind: "time_price", time: rows.at(i)!.t, price });
  const [a, b] = strip === "below" ? [hi, lo] : [lo, hi];
  const id = "0199a1b2-0000-7000-8000-0000000005c2";
  return {
    ...tree,
    [`${chart}/objects`]: [{ id, kind: "fib_retracement", node: `${chart}/objects/${id}` }],
    [`${chart}/objects/${id}`]: {
      label: null,
      primitive: { kind: "fib_retracement", payload: { a: at(-90, a), b: at(-30, b), levels: [0, 0.236, 0.382, 0.5, 0.618, 0.786, 1, 1.618, 2.618, 3.618, 4.236], extend_right: false } },
      style: { color: 0xffdbdbdb, opacity: 1, width: 1, line_style: "solid" },
    },
  };
}

const FAULT_ID = "0199a1b2-0000-7000-8000-0000000005a4";

/** RSI 14 and the Desk's custom `rsi_ts@2` in one strip; the custom threw, so the kernel cleared its rows and sent its `fault`. */
function faultScene(): Tree {
  const tree = paneScene([STACK_MAIN, stackPane([RSI_ID, FAULT_ID])]);
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as { rows: Row[]; indicators: unknown[] };
  const meta: Meta = { name: "RSI TS", definition: "rsi_ts@2", legend: [], levels: [], fills: [], show: SHOWN, yours: true, fault: { kind: "threw", message: "Error: boom", at: Date.parse("2026-10-21T14:30:00Z") / 1000, line: 9, column: 11 } };
  return {
    ...tree,
    [`${chart}/series`]: { ...bars, indicators: [...bars.indicators, { id: FAULT_ID, name: "rsi", pane: "subplot", color: null, kind: "line", meta, plot: { title: "rsi", color: "", offset: 0, width: 1, visible: true }, v: [] }] },
    [`${chart}/indicators/${FAULT_ID}`]: {
      id: FAULT_ID,
      node: `${chart}/indicators/${FAULT_ID}`,
      definition: { id: "rsi_ts@2", params: {}, source: "RSI TS", pane: "subplot" },
      series: [],
    },
  };
}

/** A rustc diagnostic as the kernel's `compile` fault carries it: several lines, the carets under the word. */
const RUSTC_FAULT = `error[E0425]: cannot find value \`lenght\` in this scope
  --> src/lib.rs:9:11
   |
 9 |     rsi(&close, lenght)
   |                 ^^^^^^ help: a local variable with a similar name exists: \`length\`

error: aborting due to 1 previous error`;
/** A Desk custom's versions as `desk/<id>/indicators/<name>/versions` serves them: `runs[i]` whether @i+1 compiled, `seated` the one on the chart. */
const customVersions = (seated: number, runs: boolean[]) => ({
  follow: true,
  head: runs.length,
  seated,
  versions: runs.map((compiled, i) => ({ version: i + 1, at_utc: NOW - (runs.length - i) * 3_600, from: null, note: ["first cut", "smoothed", "faster length"][i] ?? "", runs: compiled })),
});
/** faultScene's RSI TS unpinned (`rsi_ts`, following its seated version), its fault rustc's multi-line `compile` diagnostic, its versions
 *  served: @1 runs, @2 did not compile, @3 seated. */
function compileFaultScene(): Tree {
  const tree = faultScene();
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as { indicators: { id: string; meta: Meta }[] };
  const node = tree[`${chart}/indicators/${FAULT_ID}`] as { definition: object };
  const unpinned = (one: { id: string; meta: Meta }) =>
    one.id === FAULT_ID ? { ...one, meta: { ...one.meta, definition: "rsi_ts", fault: { ...one.meta.fault, kind: "compile", message: RUSTC_FAULT, line: 9, column: 11 } } } : one;
  return {
    ...tree,
    [`${chart}/series`]: { ...bars, indicators: bars.indicators.map(unpinned) },
    [`${chart}/indicators/${FAULT_ID}`]: { ...node, definition: { ...node.definition, id: "rsi_ts" } },
    [`desk/${DESK}/indicators/rsi_ts/versions`]: customVersions(3, [true, false, true]),
  };
}

const PDL_ID = "0199a1b2-0000-7000-8000-0000000005a5";

/** SPY 5m frozen on an older window (`view.window`) with Prior Day Levels bound: the kernel holds no daily series for a frozen pane, so it
 *  sent the binding's refusal as its `fault`. */
function frozenPdlScene(): Tree {
  const rows = walk(78, 300, 668, 2, 0.01);
  const tree = chartScene("SPY", "5m", rows, EQUITY, []);
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as { indicators?: unknown[] };
  const meta: Meta = { name: "Prior Day Levels", definition: "prior_day_levels", legend: [], levels: [], fills: [], show: SHOWN, fault: { message: "daily bars need a live chart" } };
  const [from, to] = [rows[0]!.t, rows.at(-1)!.t + 300];
  const column = (k: "o" | "h" | "l" | "c" | "v") => rows.map((row) => row[k]);
  const span = { timeframe: "5m", adjustment: "split-spinoff", dataset_id: null, t: rows.map((row) => row.t), o: column("o"), h: column("h"), l: column("l"), c: column("c"), v: column("v"), knowable_utc: rows.map((row) => row.t + 300) };
  const part = { symbol: "equity:SPY", class: "equity", provider: "alpaca", source: "store", fetched_at_utc: NOW, through_utc: null, count: rows.length, clamped: false, rows: span, error: null, cost_usd: null };
  return {
    ...tree,
    // A frozen pane's rows are one store `get` of its window, asked by the view's item.
    [`${chart}/view`]: { ...(tree[`${chart}/view`] as object), symbol: "equity:SPY", window: { from, to } },
    [`${barsPath("equity:SPY", "5m", from, to)}&store_only=1&limit=10000`]: { product: "bars", parts: [part], missing: [] },
    [`${chart}/series`]: { ...bars, indicators: [...(bars.indicators ?? []), { id: PDL_ID, name: "pdh", pane: "overlay", color: null, kind: "line", meta, plot: { title: "PDH", color: "", offset: 0, width: 1, visible: true }, v: [] }] },
    [`${chart}/indicators/${PDL_ID}`]: {
      id: PDL_ID,
      node: `${chart}/indicators/${PDL_ID}`,
      definition: { id: "prior_day_levels", params: {}, source: "Prior Day Levels", pane: "overlay" },
      series: [],
    },
  };
}

/** RSI 14 in its own pane with its RSI-based MA (14) in its colours, and Labels › Indicators and financials name labels ticked. */
function rsiMaScene(): Tree {
  const tree = paneScene([STACK_MAIN, stackPane([RSI_ID])]);
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as { rows: Row[]; indicators: { id: string; v: (number | null)[] }[] };
  const line = bars.indicators.find((one) => one.id === RSI_ID)!;
  const ma = line.v.map((_, i) => {
    const seen = line.v.slice(Math.max(i - 13, 0), i + 1).filter((v): v is number => v !== null);
    return seen.length === 14 ? seen.reduce((sum, v) => sum + v, 0) / 14 : null;
  });
  const view = tree[`${chart}/view`] as { settings?: object };
  return {
    ...tree,
    [`${chart}/view`]: { ...view, settings: { ...view.settings, indicator_labels: true } },
    [`${chart}/series`]: {
      ...bars,
      indicators: [...bars.indicators.map((one) => (one.id === RSI_ID ? { ...one, color: "#7e57c2" } : one)), { id: RSI_ID, name: "RSI-based MA", pane: "subplot", color: "#fdd835", kind: "line", v: ma }],
    },
  };
}

/** The legend surface with Status line › Volume ticked. */
function legendVol(): Tree {
  const tree = { ...paneScene([STACK_MAIN, stackPane([RSI_ID])]), ...SPY_QUOTE };
  const view = `desk/${DESK}/chart/1/view`;
  const at = tree[view] as { settings?: object };
  return { ...tree, [view]: { ...at, settings: { ...at.settings, volume: true } } };
}
const MACD_ID = "0199a1b2-0000-7000-8000-0000000005a3";

/** The pane layout with MACD 12 26 9 under RSI: its line, signal and histogram, the stack price over Volume, RSI and MACD. */
function macdScene(): Tree {
  const tree = paneScene([STACK_MAIN, stackPane([VOLUME_ID]), stackPane([RSI_ID]), stackPane([MACD_ID])]);
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as { rows: Row[]; indicators: unknown[] };
  const [fast, slow] = [ema(bars.rows, 12), ema(bars.rows, 26)];
  const macd = fast.map((v, i) => v - slow[i]!);
  const k = 2 / 10;
  let at = macd[0]!;
  const signal = macd.map((v) => (at = at + k * (v - at)));
  const series = (name: string, kind: string, v: number[]) => ({ id: MACD_ID, name, pane: "subplot", color: null, kind, v: v.map((x, i) => (i < 33 ? null : x)) });
  const hist = series("hist", "histogram", macd.map((v, i) => v - signal[i]!));
  return {
    ...tree,
    [`${chart}/series`]: {
      ...bars,
      indicators: [...bars.indicators, ...looked("macd@1", { fast: 12, slow: 26, signal: 9 }, [{ ...hist, colors: momentum(hist.v) }, series("macd", "line", macd), series("signal", "line", signal)])],
    },
    [`${chart}/indicators/${MACD_ID}`]: {
      id: MACD_ID,
      node: `${chart}/indicators/${MACD_ID}`,
      definition: { id: indicator("macd").id, params: { fast: 12, slow: 26, signal: 9 }, source: "MACD", pane: "subplot" },
      series: [],
    },
  };
}

const stackPane = (indicators: string[], share = 1): StackPane => ({ main: false, indicators, share, collapsed: false, maximized: false });
const STACK_MAIN = { ...stackPane([], 2), main: true };

/** Two SPY charts side by side, 5m and D, with Time and Date range on: one scrolled, the other at the same dates. */
function layoutSyncScene(): Tree {
  const tree = syncScene();
  const layout = clone(tree[`desk/${DESK}/layout`] as LayoutNode);
  layout.sync = { symbol: true, interval: false, crosshair: true, time: true, date_range: true };
  return { ...tree, [`desk/${DESK}/layout`]: layout };
}

/** ES.c.0 charted beside the kernel's five-class watchlist, and `get/search` for "AA" for the add. */
function watchlistScene(): Tree {
  return { ...chartScene("ES.c.0", "5m", walk(220, 300, 6_650, 12, 0.25), ROLL, []), "get/search?search=AA": SEARCH_AA };
}

/** AAPL's `get/chains` answer: one Alpaca part, its rows the chain, no spot. */
const chainAnswer = (expiries: unknown[], rows: unknown[], spot: number | null = null) => ({
  product: "chains",
  parts: [{ symbol: "AAPL", class: "option", provider: "alpaca", source: "vendor", fetched_at_utc: 1760452200, through_utc: null, count: rows.length, clamped: false, rows: { expiries, rows, spot }, error: null, cost_usd: null }],
  missing: [],
});

/** AAPL near 190 on 5m and its Alpaca chain (spot 189.81, the chart's last close, which its `atm_strike` is taken at): twelve strikes on 17 Oct 25, the 190 call 3.20 / 3.30; 24 Oct 25 lists one. */
function chainScene(): Tree {
  const occ = (expiry: string, right: "C" | "P", strike: number) =>
    `AAPL${expiry.slice(2, 4)}${expiry.slice(5, 7)}${expiry.slice(8, 10)}${right}${String(strike * 1000).padStart(8, "0")}`;
  const cents = (n: number) => n.toFixed(2);
  const rows = (expiry: string, strikes: number[]) =>
    strikes.flatMap((strike) =>
      (["C", "P"] as const).map((right) => {
        const call = right === "C";
        const time = 3.1 * Math.exp(-(((strike - 190) / 8) ** 2)) + 0.15;
        const mid = Math.max(0, call ? 190 - strike : strike - 190) + time;
        const delta = (call ? 1 : -1) / (1 + Math.exp((call ? strike - 190 : 190 - strike) / 3));
        return {
          contract: occ(expiry, right, strike),
          underlying: "AAPL",
          root: "AAPL",
          expiry,
          strike: String(strike),
          right: call ? "Call" : "Put",
          multiplier: "100",
          ts: "2025-10-14T14:29:55Z",
          ...(mid < 0.3 ? {} : { bid: cents(mid - 0.05) }),
          ask: cents(mid + 0.05),
          last: cents(mid),
          volume: 40 + ((strike * 13) % 400),
          open_interest: 200 + ((strike * 37) % 1900),
          iv: cents(0.28 + Math.abs(strike - 190) / 200),
          delta: cents(delta),
        };
      }),
    );
  const strikes = Array.from({ length: 12 }, (_, i) => 175 + 2.5 * i);
  return {
    ...chartScene("AAPL", "5m", walk(220, 300, 190, 1, 0.01), EQUITY, []),
    "get/chains?symbols=equity:AAPL": chainAnswer(
      [
        { expiry: "2025-10-17", root: "AAPL", dte: 3 },
        { expiry: "2025-10-24", root: "AAPL", dte: 10 },
      ],
      [...rows("2025-10-17", strikes), ...rows("2025-10-24", [190])],
      189.81,
    ),
  };
}

/** The paper desk with two notes and a watch. */
function panelScene(): Tree {
  const at = (h: number, m: number) => Date.UTC(2026, 8, 30, h, m) / 1000;
  return {
    ...deskScene("paper", 0),
    [`desk/${DESK}/notes`]: [
      { at_utc: at(13, 31), author: "claude-code", text: "Opening range set: 183.10–184.40. Watching for a break." },
      { at_utc: at(17, 42), author: "seat:breakout", text: "filled BUY 100 AAPL 182.10" },
    ],
    [`desk/${DESK}/watches`]: [
      alertRow("w1", "AAPL", "above", 186),
    ],
  };
}

/** `data/coverage` with Databento's data rows linked beside Alpaca, so the list and the lanes agree. */
const coverageLinked = (also: string[] = []): CoverageNode => {
  const node = clone(coverage) as unknown as CoverageNode;
  for (const row of node.data) if (row.provider === "databento" || also.includes(row.provider)) row.linked = true;
  for (const row of node.execution) if (also.includes(row.venue)) row.linked = true;
  if (also.includes("fred")) node.economic!.linked = true;
  return node;
};
/** Alpaca's key in the vault, its paper row bound: what a user who linked it in the window has. */
const ALPACA = { ...root.link.venues.alpaca, source: "vault" };
const PAPER_ROW = { ...clone(ROWS[1]!), state: "bound" as const, bound: true, classes: ALPACA_CLASSES };
/** The link's `data` with `provider`'s switched off, as the kernel answers `data.<provider>` set false. */
const dataOff = (provider: string) => ({ ...clone(root.link.data), [provider]: { enabled: false } }) as LinkNode["data"];
const linked = (patch: Partial<LinkNode> = {}) =>
  linkWith({ venues: { alpaca: ALPACA }, accounts: [clone(ROWS[0]!), PAPER_ROW], ...patch });
/** A bound row's book, empty as the sim row's: what the toolbar and the notices read. */
const emptyBook = (id: string): Tree => ({
  [`trading/${id}/account`]: { ...(BASE["trading/taji_sim/account"] as object), account: id, arm: id.includes("_live_") ? "live" : "paper" },
  [`trading/${id}/orders`]: [],
  [`trading/${id}/fills`]: [],
  [`trading/${id}/ticket`]: { staged: false },
  [`trading/${id}/draft`]: null,
  [`trading/${id}/plans`]: [],
  [`trading/${id}/capability`]: capability,
});
/** A messaging arm as `GET /read/channels` serves it, unlinked unless `patch` says otherwise. */
const channel = (id: string, name: string, fields: string[], inbound: boolean, patch: Partial<ChannelRow> = {}): ChannelRow => ({
  id,
  name,
  fields,
  inbound,
  state: "unlinked",
  error: null,
  qr: null,
  code: null,
  pair: null,
  owner: null,
  last_sent_utc: null,
  ...patch,
});
/** The build's arms in the kernel's order, `state` each one's. */
const channels = (state: Partial<Record<string, Partial<ChannelRow>>> = {}): ChannelRow[] => [
  channel("discord", "Discord", ["token"], true, state.discord),
  channel("slack", "Slack", ["app_token", "bot_token"], true, state.slack),
  channel("webhook", "Webhook", ["url"], false, state.webhook),
  channel("imessage", "iMessage", [], true, state.imessage),
];
type FlowOver = Partial<Pick<Flow, "done" | "at" | "carried" | "prompt" | "after" | "after_open" | "can" | "hand" | "plugin">>;
/** A form's guided flow as `GET /read/flows` serves it; `over` sets what a scene needs of `done`, `at`, `carried`, `prompt`, `after`, `after_open` and `can`. */
const flows = (form: string, title: string, steps: FlowStep[], over: FlowOver = {}): FlowsNode => ({
  [form]: { title, plugin: form, form, prompt: null, steps, carried: [], done: false, at: null, after: null, after_open: null, can: null, hand: null, ...over },
});
/** Where a flow stands: `step`, and what a kept failure adds. */
const stands = (step: string, over: Partial<Omit<FlowAt, "step">> = {}): FlowAt => ({ step, word: null, say: null, detail: null, until_utc: null, ...over });
/** The prompt "Ask Agent" hands an agent for a flow (`entitlements/flows.rs`). */
const handPrompt = (title: string, form: string) =>
  `I want to link ${title} in Taji. Do the steps you can and tell me which are mine. With the taji MCP tools: describe read/flows, then read it with flow=${form}. A secret you make goes to flow/secret, never into chat.`;
const doStep = (id: string, title: string, say: string, open: FlowStep["open"], fails: string[] = [], yours = false): FlowStep => ({
  id,
  kind: "do",
  title,
  say,
  open,
  fails,
  done: false,
  yours,
});
const OPEN_SETTINGS = { label: "Open System Settings" };
/** iMessage's three steps (`plugins/imessage/taji-plugin.toml`), the first `done` of them passed. */
const imessageSteps = (done: number): FlowStep[] =>
  [
    doStep(
      "access",
      "Let Taji read Messages",
      "Taji hears the texts you send yourself by reading the Messages database on this device. In System Settings, turn on Taji under Full Disk Access, then quit and reopen Taji. If Taji was started from a terminal or by your agent's app, turn on that app instead.",
      { to: "settings:full-disk-access", ...OPEN_SETTINGS },
      ["access"],
    ),
    doStep(
      "chat",
      "Text yourself once",
      "Taji talks to you in your chat with yourself. In Messages, signed in to iMessage, send any text to your own number or Apple ID email.",
      { to: "app:messages", label: "Open Messages" },
      ["no_chat"],
    ),
    doStep(
      "send",
      "Let Taji send from Messages",
      "Taji sends you one text, \"Taji: Linked to Taji.\" The first time, macOS asks whether Taji may control Messages: choose Allow. If you chose Don't Allow, turn on Messages for Taji under Strategy in System Settings.",
      { to: "settings:automation", ...OPEN_SETTINGS },
      ["strategy", "no_answer"],
    ),
  ].map((step, n) => ({ ...step, done: n < done }));
const IMESSAGE_SAYS = {
  access: "macOS is not letting Taji read your Messages.",
  no_chat: "This device has no iMessage chat with yourself yet.",
  automation: "macOS is not letting Taji control Messages.",
};
const imessageAt = (step: string, word: keyof typeof IMESSAGE_SAYS) => stands(step, { word, say: IMESSAGE_SAYS[word] });
const imessageFlow = (done: number, over: FlowOver = {}) => flows("imessage", "iMessage", imessageSteps(done), over);
const kernelStep = (kind: "vault" | "type" | "pair" | "sign_in", title: string, say: string): FlowStep => ({ id: kind, kind, title, say, open: null, fails: [], done: false, yours: kind !== "type" });
/** Each form's `next` and `lede`, which the kernel's `type` step carries, as the manifests commit them. */
const TYPED: Record<string, [next: string, lede: string]> = {
  "alpaca-paper": ["Paste the paper key pair", "Paste the paper API key and secret; Taji seals them in the vault."],
  "massive": ["Paste the API key", "Paste the API key; Taji reads 1m bars on each asset class your plan serves."],
  "robinhood-agentic": ["Approve Taji in your browser", "Robinhood's account for agent trading: a separate account you fund; stocks, options and crypto, no margin."],
  "schwab": ["Paste your app's client ID, client secret and callback", "Your app's client ID, client secret and callback URL. Taji seals them in the vault, then you sign in in your browser. Your browser may warn about Taji's own certificate for 127.0.0.1: on a Mac or Windows PC, approve the system dialog on this device once if asked; then go on past any browser warning."],
  "ibkr-paper": ["Connect to the Gateway", "Taji finds the IB Gateway on this device, logged into your paper account, and seals where it listens in the vault."],
  "tradovate-demo": ["Type your login and API key", "Type your Username, Password, API key id and API secret for demo; Taji seals them."],
  "slack": ["Paste the app-level and bot tokens", "Paste the app-level token starting with xapp- and the bot token starting with xoxb-. Both are sealed in your vault."],
  "webhook": ["Paste the webhook URL", "Paste the https URL that takes a POST; Taji posts each alert to it as JSON."],
  "discord": ["Paste the bot token", "On your application's Bot page in the Discord Developer Portal, press Reset Token and paste the token here. It is sealed in your vault."],
  "fred": ["Paste the API key", "Paste the API key; Taji seals it in your vault."],
};
/** Each form's refusal words, as the manifests commit them. */
const REFUSALS: Record<string, Record<string, string>> = {
  "robinhood-agentic": {"many_agentic": "This login lists more than one Agentic account, which Taji cannot choose between.", "no_agentic": "No Agentic account on this login. Open one in the Robinhood app, then try again."},
  "ibkr-paper": {"client_id": "Other API clients hold every client id Taji tries. Disconnect one, then try again.", "env": "IB Gateway is logged into the wrong account type. Log in to your paper account, then try again.", "no_accounts": "IB Gateway listed no account. Make sure your account is open and funded, then try again.", "not_running": "Taji could not reach IB Gateway. Start IB Gateway and log in, then try again.", "unreachable": "IB Gateway blocked the connection. Accept its incoming connection prompt, then try again."},
  "tradovate-demo": {"captcha": "Tradovate asked for a captcha and paused API logins. Try again later.", "no_accounts": "Tradovate listed no active account. Open and fund a LIVE account, then try again.", "penalized": "Tradovate is limiting logins for a moment. Try again later.", "unreachable": "Tradovate did not answer. Check your connection and try again."},
  "slack": {"invalid_key": "Slack did not accept that bot token. Paste the xoxb- token from OAuth & Permissions.", "invalid_app_token": "Slack did not accept that app-level token. Paste an xapp- token with connections:write."},
  "webhook": {"send": "Your URL did not take Taji's hello. It must answer a POST with a 2xx status within ten seconds."},
  "discord": {"invalid_key": "Discord did not accept that bot token. Reset and copy the token on the Bot page, then try again.", "no_dm": "Discord could not deliver the bot's DM. Make sure you share a server with the bot, then try again."},
  "tailscale": {
    "signed_out": "Tailscale signed Taji out. Sign in again to reach Taji from your phone.",
    "unapproved": "Your Tailscale admin must approve the device taji. Ask them, then check again.",
    "stopped": "Tailscale stopped on this device. Check again restarts it.",
    "not_allowed": "Your Tailscale admin must allow Funnel for taji. Ask them, then check again.",
    "unanswered": "Your phone's address isn't answering yet. Check again in a minute.",
  },
};
/** What each form's flow says once linked (`after` in its manifest). */
const AFTER = {
  "slack": "Message your app in Slack to reach your agent.",
  "webhook": "Taji sent a hello to your URL. Every alert is posted there.",
  "discord": "Message your bot in Discord to reach your agent.",
  imessage: "Text yourself in Messages to reach your agent. Taji's own messages start with \"Taji:\".",
  tailscale: "Your phone shows how to add Taji to its Home Screen.\nOne thing left here: Tailscale signs Taji out in 180 days unless you turn off key expiry for taji.",
};
const TS_RESOLVING = "Tailscale is publishing your phone's padlock address. The first time takes a minute or two.";
/** The manifests' steps (`plugins/<id>/taji-plugin.toml`), word for word: `[id, title, say, open, fails, yours]`. */
const MANIFEST: Record<string, [id: string, title: string, say: string, open: string | null, fails: string[], yours: boolean][]> = {
  "alpaca-paper": [
    ["account", "Open your Alpaca account", "Sign up for a Paper Only Account with your email; no funding is needed.", "https://app.alpaca.markets/signup", [], true],
    ["keys", "Generate your key pair", "On the dashboard, switch the top navigation to Paper Trading.\nIn the API Keys module on the right, press Generate New Key.\nCopy both the API Key and Secret Key immediately; the secret appears once.", "https://app.alpaca.markets/dashboard/overview", [], false],
  ],
  "alpaca-live": [
    ["account", "Open your Alpaca account", "Start live onboarding with Alpaca Securities LLC from your paper-only account.\nSubmit your identity details to open the live brokerage account.\nFund the account from the dashboard and complete the MFA code prompt.", null, [], true],
    ["keys", "Generate your key pair", "Switch your dashboard to the live account; live keys are separate from paper keys.\nIn the dashboard's API Keys module, generate a new live key pair.\nCopy both the API Key and Secret Key immediately; the secret appears once.", null, [], false],
  ],
  "massive": [
    ["plan", "Choose a plan", "On Pricing, pick an asset class, Payment frequency, and tier.\nCreate your Massive account to continue.", "https://massive.com/pricing", [], true],
    ["keys", "Copy your API key", "On the dashboard, open the Keys page.\nCreate and name an API key, then copy it.", "https://massive.com/dashboard/keys", [], false],
  ],
  "robinhood-agentic": [
    ["account", "Open an Agentic account", "Hold an individual investing account in good standing.\nOn Robinhood's page, choose Get started to continue in the Robinhood mobile app.\nIn the Robinhood mobile app, open Agents, choose Get started, and fund the account.", "https://robinhood.com/us/en/agentic-trading/", ["no_agentic", "many_agentic"], true],
  ],
  "schwab": [
    ["developer", "Register as a developer", "Hold a Schwab brokerage account before registering.\nOn the Schwab Developer Portal, create a developer account and sign in.\nChoose the Individual Developer role.", "https://developer.schwab.com", [], true],
    ["app", "Create your app", "In API Products, Request Access on Trader API - Individual, then open Dashboard, Apps.\nPress Create App and pick Accounts and Trading Production and Market Data Production.\nSet Order Limit to 120 and Callback URL to https://127.0.0.1:8182 exactly, then submit.", "https://developer.schwab.com", [], false],
    ["review", "Wait for Schwab's review", "Schwab marks your app Ready For Use on the Apps dashboard when review finishes.\nNothing to do until then.", null, [], false],
  ],
  "tradestation-live": [
    ["account", "Fund your TradeStation account", "Open a TradeStation account; TradeStation issues API keys only to funded accounts.\nFund the account with at least the $10,000 minimum balance shown on the API page.", "https://www.tradestation.com/platforms-and-tools/trading-api/", [], true],
    ["ask", "Ask for an API key", "Press Request an API Key, or ask TradeStation's Client Experience team for one by email.\nTradeStation sends your key once the account is funded.", "https://developer.tradestation.com", [], false],
    ["issued", "Wait for the key", "TradeStation sends your API key and secret after your request is reviewed.\nNothing to do until then.", "https://api.tradestation.com/docs/fundamentals/authentication/api-keys", [], false],
  ],
  "ibkr-paper": [
    ["account", "Open your IBKR account", "Press Open Account, then Start Application to open an IBKR Pro account.\nFund your live account; paper trading requires a funded IBKR Pro account.\nTurn on two-factor authentication on the account.", "https://ndcdyn.interactivebrokers.com/Universal/Application", [], true],
    ["paper", "Turn on paper trading", "In Client Portal, open the User menu at the top right.\nOpen Settings, Account Settings, Account Configuration, then Paper Trading Account.\nCreate a User ID and password, then press Continue.", "https://ndcdyn.interactivebrokers.com/sso/Login", ["no_accounts"], true],
    ["issued", "Wait for the paper login", "IBKR emails you when your paper trading login is ready.\nNothing to do until then.", null, [], false],
    ["install", "Install IB Gateway", "On the IB Gateway page, choose the Stable tab and press Download for this device.\nRun the installer and press Next through the defaults.", "https://www.interactivebrokers.com/en/trading/ibgateway-stable.php", [], false],
    ["login", "Log in to IB Gateway", "Open IB Gateway, select paper trading, and choose API Type IB API.\nLog in with your paper username, paper password, and two-factor code.\nUnder Configure, Lock and Exit, turn on Auto Restart to skip daily logins.", null, ["not_running", "env"], true],
    ["api", "Let Taji connect", "In IB Gateway, open Configure, Settings, API, then Settings.\nCheck Enable ActiveX and Socket Clients, uncheck Read-Only API, then press Apply and OK.\nAccept the incoming connection prompt when IB Gateway asks.", null, ["unreachable", "client_id"], false],
  ],
  "tradovate-demo": [
    ["account", "Open your Tradovate account", "Register with your email, press Sign Up and follow the inbox link.\nPress Create User, then Open Account, pick an account type and Submit.\nFund a LIVE account with more than $1000 in equity; demo shares this login.", "https://trader.tradovate.com/register", ["no_accounts"], true],
    ["addon", "Buy API Access", "In Tradovate Trader, open Application Settings > Settings > Add-Ons.\nOn API Access at $25.00 / Monthly, press Buy and pick PAYMENT METHOD.\nAgree to Terms & Conditions, press BUY, then OK, and log out and back in.", "https://trader.tradovate.com", [], true],
    ["key", "Generate your API key", "In Application Settings > API Access, press Generate API Key, I agree, Sign and Done.\nSet permissions, leave Protect with a dedicated password unchecked and press Generate.\nCopy API Key CID and the secret with Copy to Clipboard, then Done; it shows once.", "https://trader.tradovate.com", [], false],
  ],
  "slack": [
    ["app", "Make your Slack app", "Open Slack's app creation page, which pre-fills Taji's settings.\nPick your workspace, press Next, review the summary, and press Create.", "https://api.slack.com/apps?new_app=1&manifest_json=%7B%22display_information%22%3A%7B%22name%22%3A%22Taji%22%7D%2C%22features%22%3A%7B%22bot_user%22%3A%7B%22display_name%22%3A%22Taji%22%7D%2C%22app_home%22%3A%7B%22messages_tab_enabled%22%3Atrue%2C%22messages_tab_read_only_enabled%22%3Afalse%7D%7D%2C%22oauth_config%22%3A%7B%22scopes%22%3A%7B%22bot%22%3A%5B%22chat%3Awrite%22%2C%22im%3Awrite%22%2C%22im%3Ahistory%22%2C%22files%3Awrite%22%5D%7D%7D%2C%22settings%22%3A%7B%22event_subscriptions%22%3A%7B%22bot_events%22%3A%5B%22message.im%22%5D%7D%2C%22interactivity%22%3A%7B%22is_enabled%22%3Atrue%7D%2C%22socket_mode_enabled%22%3Atrue%7D%7D", [], false],
    ["token", "Generate the app-level token", "On Basic Information under App-Level Tokens, press Generate Token and Scopes.\nAdd the connections:write scope, generate the token, and copy the xapp- value.", "https://api.slack.com/apps", [], false],
    ["install", "Install the app to your workspace", "On OAuth & Permissions, press Install to Workspace, then press Allow.\nCopy the xoxb- bot token shown under OAuth Tokens on that page.", "https://api.slack.com/apps", [], false],
  ],
  "webhook": [
    ["receiver", "Have a URL that takes a POST", "Use an https URL, or an http one on this device.\nIt must answer a POST with a 2xx status within ten seconds.\nTaji posts JSON: text, and a PNG image when your agent sends a chart.", null, [], false],
  ],
  "discord": [
    ["app", "Make your bot", "In the Discord Developer Portal, name your application and press Create.\nOn its Installation page under Guild Install, add the bot scope.", "https://discord.com/developers/applications?new_application=true", [], false],
    ["install", "Add the bot to your server", "Open the Install Link on the application's Installation page.\nChoose a server you manage and press Authorize so the bot can DM you.\nNo server of your own? Press Add a Server, then Create My Own.", "https://discord.com/developers/applications", ["no_dm"], false],
  ],
  "tailscale": [
    ["account", "Sign in to Tailscale", "Press Sign in and choose Google, Apple, Microsoft or GitHub; new to Tailscale, that makes your free account.\nWhen Tailscale asks to connect a device called taji, press Connect, then come back here: this step ticks itself.", null, ["signed_out", "unapproved", "stopped"], true],
    ["public", "Allow your phone in", "Press Open, then Enable Funnel: that one press turns on everything Taji needs.\nYour phone can then reach Taji at a padlock address. The address is listed publicly; only a phone you pair gets in.", null, ["not_allowed"], true],
    ["address", "Get your address ready", TS_RESOLVING, null, ["unanswered"], false],
  ],
  "fred": [
    ["account", "Make a FRED account", "Open the Create New Account tab, complete the form, and press Create Account.\nIn the New Account Created modal, answer the context question and press Okay.", "https://fredaccount.stlouisfed.org/login/secure/", [], true],
    ["keys", "Copy your API key", "In your FRED account menu, open API Keys.\nRequest an API key and copy it.", "https://fredaccount.stlouisfed.org/apikeys", [], false],
  ],
};
/** A manifest step as `flows` serves it; its Open button says its host (`opener::label`). */
const manifestStep = (form: string, id: string): FlowStep => {
  const [, title, say, open, fails, yours] = MANIFEST[form]!.find((one) => one[0] === id)!;
  // The form's fields a step asks aside, as `flows` serves them on a `do` step.
  const asked = (linkForms.forms.find((each) => each.form === form)?.fields ?? []).filter((field) => field.on === id).map(({ name, label, help }) => ({ name, label, help }));
  return { ...doStep(id, title, say, open === null ? null : { to: open, label: `Open ${new URL(open).host}` }, fails, yours), fields: asked };
};
/** A form's kernel `type` step, off the manifest's `next` and `lede` where it commits them. */
const typeStep = (form: string): FlowStep => {
  const served = linkForms.forms.find((each) => each.form === form)!;
  const [next, lede] = TYPED[form] ?? [served.next, served.lede];
  return kernelStep("type", next, lede);
};
/** FRED's two manifest steps (no `fails`) before the key the kernel's `type` step asks for. */
const PLAIN_FLOW = flows("fred", "FRED", [manifestStep("fred", "account"), manifestStep("fred", "keys"), typeStep("fred")]);
const OPENED = { "flow/open": { status: 200, body: { opened: true } } };
/** A fixture form with no steps of its manifest's, as `entitlements/flows.rs` serves it: the vault's step while `shut`,
 *  then its key's, then its sign-in's; `at` the vault's while it is a step, each step before it done. */
function keyedFlow(form: string, shut = false, at: Flow["at"] = null, over: FlowOver = {}): FlowsNode {
  const one = linkForms.forms.find((each) => each.form === form)!;
  const steps = [
    ...(shut ? [kernelStep("vault", "Open your vault", "Taji seals your keys in the vault on this device. Seal a new vault, or unlock yours, first.")] : []),
    ...(one.fields.some((field) => !field.on) ? [typeStep(form)] : []),
    ...(one.kind === "oauth" || one.opens.length > 0 ? [kernelStep("sign_in", "Sign in", `Sign in to ${one.title} in your browser.`)] : []),
  ];
  const where = shut ? stands("vault") : at;
  const before = steps.findIndex((step) => step.id === where?.step);
  return flows(form, one.title, steps.map((step, n) => ({ ...step, done: n < before })), { at: where, ...over });
}
/** Discord's four steps (`plugins/discord/taji-plugin.toml`, then the kernel's `type` and `pair`), the first `done` of them passed. */
const discordFlow = (done: number, over: FlowOver = {}) => {
  const steps = [manifestStep("discord", "app"), manifestStep("discord", "install"), typeStep("discord"), kernelStep("pair", "Send the code", "From your own Discord account, send the code Taji shows in a direct message to the bot you made. It lasts ten minutes.")];
  return flows("discord", "Discord", steps.map((step, n) => ({ ...step, done: n < done })), over);
};
/** A paper desk, Claude Code the last-used agent: the agent chip's scenes, each with its own `hands`. */
const agentChip = (): Tree => ({ ...deskScene("paper", 0), "agent/adapters": AGENT_ON });
const DISCORD_AGENT_FLOW = discordFlow(0, { prompt: handPrompt("Discord", "discord") });
/** Claude Code's hand on Discord's flow. */
const discordHand = (over: Partial<NonNullable<Flow["hand"]>>): NonNullable<Flow["hand"]> => ({
  session: "s1",
  agent: "claude",
  name: "Claude Code",
  state: "working",
  why: null,
  last: { text: "Browsing", at_utc: NOW },
  flow: "discord",
  ...over,
});
const AGENT_ON = [{ id: "claude", name: "Claude Code", installed: true, why: null, last: true }];
const AGENT_MANY = [
  { id: "claude", name: "Claude Code", installed: true, why: null, last: false },
  { id: "codex", name: "Codex", installed: true, why: null, last: true },
  { id: "antigravity", name: "Antigravity", installed: false, why: "Antigravity is not installed on this device.", last: false },
  { id: "grok", name: "Grok Build", installed: false, why: "Grok Build is not installed on this device.", last: false },
  { id: "cursor", name: "Cursor", installed: true, why: null, last: false },
  { id: "muse", name: "Muse", installed: true, why: null, last: false },
];
const AGENT_CODEX = [
  { id: "claude", name: "Claude Code", installed: false, why: "Claude Code is not installed on this device.", last: false },
  { id: "codex", name: "Codex", installed: true, why: null, last: true },
];
const DISCORD_CARRIED = discordFlow(2, { at: stands("type"), carried: ["token"] });
/** A form's committed sentence for a refusal word. */
const says = (form: string, word: string) => REFUSALS[form]![word]!;
const DISCORD_INVALID = says("discord", "invalid_key");
const DISCORD_NODM = says("discord", "no_dm");
const DISCORD_PAIRING: Tree = { channels: channels({ discord: { state: "pairing" } }), flows: discordFlow(3, { at: stands("pair") }) };
/** A served form's flow: the manifest's `do` steps in `manifest` order, then the kernel's `type` where the form has fields, then `tail`; the first `done` of them passed. */
const formFlow = (id: string, over: FlowOver = {}, done = 0, tail: FlowStep[] = []) => {
  const form = linkForms.forms.find((each) => each.form === id)!;
  const kernel = form.fields.some((field) => !field.on) ? [typeStep(id)] : [];
  const steps = [...MANIFEST[id]!.map(([step]) => manifestStep(id, step)), ...kernel, ...tail];
  return flows(id, form.title, steps.map((step, n) => ({ ...step, done: n < done })), over);
};
const alpacaFlow = (done: number, over: FlowOver = {}) => formFlow("alpaca-paper", { prompt: handPrompt("Alpaca", "alpaca-paper"), ...over }, done);
const massiveFlow = (done: number, over: FlowOver = {}) => formFlow("massive", over, done);
const robinhoodAgenticFlow = (over: FlowOver = {}) => formFlow("robinhood-agentic", over, 0, [kernelStep("sign_in", "Sign in", "Sign in to Robinhood in your browser and allow Taji.")]);
const schwabFlow = (done: number, over: FlowOver = {}) => formFlow("schwab", over, done, [kernelStep("sign_in", "Sign in", "Sign in to Schwab in your browser.")]);
const ibkrFlow = (done: number, over: FlowOver = {}) => formFlow("ibkr-paper", over, done);
const tradovateFlow = (done: number, over: FlowOver = {}) => formFlow("tradovate-demo", over, done);
const slackFlow = (done: number, over: FlowOver = {}) =>
  formFlow("slack", over, done, [kernelStep("pair", "Send the code", "From your own Slack account, send the code Taji shows in a direct message to the app you made. It lasts ten minutes.")]);
const webhookFlow = (done: number, over: FlowOver = {}) => formFlow("webhook", over, done);
/** Remote Control's `[[link]]` in `plugins/tailscale/` as `link/forms` would serve it, beside the fixture's forms. */
const REMOTE_FORM = {
  act: "Begin",
  after: AFTER.tailscale,
  after_open: { to: "https://login.tailscale.com/admin/machines", label: "Turn off key expiry" },
  again: null,
  brief: {
    need: "A free Tailscale account (sign in with Google, Apple, Microsoft or GitHub), a phone with Face ID, Touch ID or a passcode, and this device awake with Taji open. About two minutes.",
    never: "Nobody gets in without the passkey you make here, behind your Face ID.",
    reads: "Your phone talks to the Taji running here, encrypted end to end. Tailscale carries it and cannot read it; nothing goes through Taji's servers.",
    why: "Taji on your phone, wherever you are.",
  },
  env: null,
  fields: [],
  form: "tailscale",
  group: "Phone",
  handoff: false,
  holds: {},
  hosts: [],
  kind: "start",
  lede: "Use Taji from your phone, anywhere. Nothing to install: Taji connects through Tailscale, free and private.",
  next: "",
  opens: [],
  pairs: true,
  paste: false,
  plugin: "tailscale",
  post: { body: {}, route: "remote/link" },
  record: null,
  redo: null,
  refusals: REFUSALS.tailscale!,
  relink: null,
  risk: "Your paired phone can do all Taji's window can, approving orders too, behind its Face ID. Forget a lost phone here.",
  sources: [
    ["tsnet", "https://tailscale.com/kb/1244/tsnet"],
    ["Funnel", "https://tailscale.com/kb/1223/funnel"],
    ["HTTPS", "https://tailscale.com/kb/1153/enabling-https"],
    ["Key expiry", "https://tailscale.com/kb/1028/key-expiry"],
    ["Pricing", "https://tailscale.com/pricing"],
  ],
  steps: MANIFEST.tailscale!.map(([id, title, say, open, fails, yours]) => ({ fails, id, open, say, title, wait_s: null, yours })),
  title: "Remote Control",
  waiting: "Waiting for you",
};
/** A written source's `[[link]]`, the agent's words, with the `[sign_in] hosts` its key is sent to. */
const WRITTEN_FORM = {
  act: "Link",
  after: null,
  after_open: null,
  again: null,
  brief: {
    need: "An Acme Rates API key from your Acme account.",
    never: "Acme Rates is data, not a brokerage: this key places no orders and reads no account.",
    reads: "Taji reads Acme's daily rate curves only.",
    why: "Daily rate curves for the ranking your agent wrote.",
  },
  env: null,
  fields: [{ default: null, held: false, help: null, kind: "secret", label: "API key", name: "key", on: null }],
  form: "acme-rates",
  group: "Data providers",
  handoff: false,
  holds: {},
  hosts: ["api.example.com", "stream.example.com"],
  kind: "fields",
  lede: "Paste the API key; Taji seals it in your vault.",
  next: "Paste the API key",
  opens: [],
  pairs: false,
  paste: false,
  plugin: "acme-rates",
  post: { body: { provider: "acme-rates" }, route: "link/data/link" },
  record: null,
  redo: null,
  refusals: {},
  relink: null,
  risk: "Acme's terms are yours to keep.",
  sources: [],
  steps: [],
  title: "Acme Rates",
  waiting: null,
};
const TS_HOST = "taji.tail-test.ts.net";
/** The address the arm's sign-in opens (`{"auth":url}`), which `flows` serves on the account step while it waits. */
const TS_AUTH = "https://login.tailscale.com/a/3f9c2b17e40d5a";
const TS_CODE = "hkmqrstw";
/** `remote/link`'s 200: the code, and the address the QR carries it to. */
const TS_LINKED = { "remote/link": { status: 200, body: { pair: TS_CODE, hint: `https://${TS_HOST}/app/#pair=${TS_CODE}` } } };
/** The arm's one consent (`QueryFeature("funnel")`'s URL), which `flows` serves on the public step. */
const TS_FUNNEL = "https://login.tailscale.com/f/funnel?node=nT7kq2CNTRL";
/** Tailscale's three steps, then the kernel's `pair`, the first `done` passed; `signIn` serves the account step the arm's sign-in. */
const remoteFlow = (done: number, over: FlowOver = {}, signIn = false) => {
  const pair = kernelStep("pair", "Pair your phone", `Point your phone's camera at the code, press Pair, then use Face ID.\nNo camera? Open ${TS_HOST} on your phone and type the code.`);
  const steps = [...MANIFEST.tailscale!.map(([id]) => manifestStep("tailscale", id)), pair].map((step, n) => ({
    ...step,
    ...(signIn && step.id === "account" ? { open: { to: TS_AUTH, label: "Sign in" } } : {}),
    ...(step.id === "public" ? { open: { to: TS_FUNNEL, label: "Open login.tailscale.com" } } : {}),
    done: n < done,
  }));
  return flows("tailscale", "Remote Control", steps, { plugin: "tailscale", prompt: over.done ? null : "Help me set up Remote Control in Taji.", after: AFTER.tailscale, after_open: { to: "https://login.tailscale.com/admin/machines", label: "Turn off key expiry" }, ...over });
};
const SAFARI_UA = "Mozilla/5.0 (iPhone; CPU iPhone OS 26_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.1 Mobile/15E148 Safari/604.1";
const CHROME_UA = "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Mobile Safari/537.36";
const IPHONE: RemoteDevice = {
  id: "dev_1",
  name: "iPhone",
  paired_utc: Date.UTC(2026, 8, 21, 16, 30) / 1000,
  seen_utc: Date.UTC(2026, 8, 30, 18, 2) / 1000,
  synced: true,
  sessions: [
    { id: "a1b2c3d4e5f60718", signed_in_utc: Date.UTC(2026, 8, 30, 13, 10) / 1000, seen_utc: Date.UTC(2026, 8, 30, 18, 2) / 1000, ip: "203.0.113.24", via: "internet", app: true, agent: SAFARI_UA, current: false },
    { id: "0f9e8d7c6b5a4938", signed_in_utc: Date.UTC(2026, 8, 25, 9, 40) / 1000, seen_utc: Date.UTC(2026, 8, 29, 7, 15) / 1000, ip: "100.101.102.103", via: "tailnet", app: false, agent: SAFARI_UA, current: false },
  ],
};
const PIXEL: RemoteDevice = {
  id: "dev_2",
  name: "Pixel 9",
  paired_utc: Date.UTC(2026, 8, 24, 13, 5) / 1000,
  seen_utc: Date.UTC(2026, 8, 28, 22, 40) / 1000,
  synced: false,
  sessions: [{ id: "1122334455667788", signed_in_utc: Date.UTC(2026, 8, 24, 13, 5) / 1000, seen_utc: Date.UTC(2026, 8, 28, 22, 40) / 1000, ip: "198.51.100.7", via: "internet", app: false, agent: CHROME_UA, current: false }],
};
/** `GET /read/remote`, unset unless `patch` says otherwise, with the forms that seat it and the plugin row that serves them. */
const remoteTree = (patch: Partial<RemoteNode> = {}): Tree => ({
  "link/forms": { forms: [...linkForms.forms, REMOTE_FORM] },
  plugins: [...pluginRows, { ...pluginRow("tailscale"), source: "build" }],
  remote: { state: "unset", via: "Tailscale", error: null, host: null, owner: null, expires_utc: null, open: null, devices: [], ...patch } satisfies RemoteNode,
});
/** `GET /read/recorder`: three chains read at each close, one off Databento, and a product no linked provider streams; the store at 48.3 MB. */
/** `GET /read/voice`: OpenAI linked, Gemini not. */
const VOICE_ROWS = [
  { id: "openai", name: "OpenAI", fields: ["key"], state: "linked", error: null, voices: [{ id: "marin", name: "Marin", tone: "Recommended by OpenAI" }] },
  { id: "gemini", name: "Gemini", fields: ["key"], state: "unlinked", error: null, voices: [{ id: "Kore", name: "Kore", tone: "Firm" }] },
];

const RECORDER: RecordingsNode = {
  off: false,
  bytes: 48_300_000,
  tape_bytes: 0,
  flow_bytes: 0,
  tape_days: 30,
  tape_gb: 20,
  rows: [
    { product: "chains", label: "Option chains", symbol: "equity:SPY", provider: "alpaca", refused: null, rows: 61_240, since: "2026-09-02", words: {} },
    { product: "chains", label: "Option chains", symbol: "equity:AAPL", provider: "alpaca", refused: null, rows: 18_906, since: "2026-09-02", words: {} },
    { product: "chains", label: "Option chains", symbol: "equity:NVDA", provider: "databento", refused: null, rows: 22_514, since: "2026-09-15", words: {} },
    { product: "short_volume", label: "Short volume", symbol: "equity:AAPL", provider: null, refused: "No linked provider serves short volume.", rows: 0, since: null, words: {} },
  ],
};
/** `RECORDER` with a study's product under its words, and a refusal too long for one line of its cell. */
const RECORDER_REFUSED: RecordingsNode = {
  ...RECORDER,
  rows: [
    ...RECORDER.rows.slice(0, 2),
    { product: "taji-gex.levels", label: "Levels", symbol: "equity:SPY", provider: "alpaca", refused: null, rows: 1_204, since: "2026-09-15", words: { expiries: "week", lens: "vanna" } },
    { ...RECORDER.rows[3]!, refused: "No linked provider serves short volume for equities: link one that reports each venue's daily short sales, then turn its data on in Connections." },
  ],
};
/** `RECORDER` taping SPY off Alpaca, its book refused, and QQQ, whose every stream the only provider bills for, and an entry that is no item. */
const RECORDER_TAPE: RecordingsNode = {
  ...RECORDER,
  tape_bytes: 21_400_000,
  tape_days: 14,
  rows: [
    ...RECORDER.rows,
    { product: "quotes", label: "Quotes", symbol: "equity:SPY", provider: "alpaca", refused: null, rows: 23_400, since: "2026-12-10", words: {} },
    { product: "depth", label: "Order book", symbol: "equity:SPY", provider: null, refused: "no provider streams it", rows: 0, since: null, words: {} },
    { product: "trades", label: "Trades", symbol: "equity:SPY", provider: "alpaca", refused: null, rows: 22_918, since: "2026-12-10", words: {} },
    ...(["quotes", "depth", "trades"] as const).map((product) => ({
      product,
      label: { quotes: "Quotes", depth: "Order book", trades: "Trades" }[product],
      symbol: "equity:QQQ",
      provider: null,
      refused: "databento bills for its stream; the recorder buys none",
      rows: 0,
      since: null,
      words: {},
    })),
    { product: "quotes", label: "Quotes", symbol: "SPY?", provider: null, refused: "not an item", rows: 0, since: null, words: {} },
  ],
};
/** On, signed in for its 180 days. */
const TS_ON: Partial<RemoteNode> = { state: "on", host: TS_HOST, owner: "alex@example.com", expires_utc: Date.UTC(2027, 2, 20) / 1000, devices: [IPHONE] };
/** The row's line once Tailscale signed Taji out. */
const SIGNED_OUT = "signed_out";
/** Five arms unlinked; the sheet's forms come from the fixture (`linkForms`). */
const CHANNELS: Tree = {
  channels: channels(),
};
export const CONNECTIONS: Tree = {
  ...BASE,
  ...emptyBook(PAPER),
  ...emptyBook(LIVE),
  ...emptyBook("robinhood_live_00002"),
  ...CHANNELS,
  "data/coverage": coverageLinked(),
  link: linked(),
};
/** `GET /read/agent`'s registration as the fixture serves it: Claude Code connected, Cursor set up for another copy, Codex not. */
const AGENT_APPS = root.agent as components["schemas"]["AgentRegistration"];
/** A device Taji has never registered on: Claude Code, Cursor and Codex found, none connected. */
const AGENT_APPS_FRESH = { ...AGENT_APPS, platforms: AGENT_APPS.platforms!.map((one) => ({ ...one, command: null, registered: false, current: false })) };
/** A device with twelve agent apps found, none set up: the list a machine with many installed gets. */
const AGENT_APPS_MANY = {
  ...AGENT_APPS,
  platforms: ([
    ["claude-code", "Claude Code", "~/.claude.json"],
    ["codex", "Codex", "~/.codex/config.toml"],
    ["cursor", "Cursor", "~/.cursor/mcp.json"],
    ["claude-desktop", "Claude Desktop", "~/Library/Application Support/Claude/claude_desktop_config.json"],
    ["antigravity", "Antigravity", "~/.gemini/antigravity/mcp_config.json"],
    ["gemini-cli", "Gemini CLI", "~/.gemini/settings.json"],
    ["grok-build", "Grok Build", "~/.grok/mcp.json"],
    ["junie", "Junie", "~/.junie/mcp/mcp.json"],
    ["opencode", "OpenCode", "~/.config/opencode/opencode.json"],
    ["muse", "Muse Code", "~/.muse/mcp.json"],
    ["windsurf", "Windsurf", "~/.codeium/windsurf/mcp_config.json"],
    ["zed", "Zed", "~/.config/zed/settings.json"],
  ] as const).map(([id, name, config]) => ({ command: null, config, current: false, id, name, registered: false })),
};
/** Discord sent at 14:02 ET today, Slack not paired, the webhook's last send refused, iMessage never sent. */
const CHANNELS_LINKED: Tree = {
  ...CONNECTIONS,
  channels: channels({
    discord: { state: "linked", last_sent_utc: Date.UTC(2026, 8, 30, 18, 2) / 1000 },
    slack: { state: "pairing" },
    webhook: { state: "linked", error: "the URL answered 404 Not Found", last_sent_utc: Date.UTC(2026, 8, 29, 14, 30) / 1000 },
    imessage: { state: "linked" },
  }),
};

/** A live Alpaca row the router may not choose, with one seat's capital allocated to it. */
const LIVE_ROW = {
  ...PAPER_ROW,
  id: LIVE,
  alias: "Alpaca live ····00009",
  arm: "live" as const,
  live: true,
  tail: "00009",
  record: "alpaca-live",
  approved: false,
  approvals: true,
  allocated_usd: "10000",
};

type Strategy = components["schemas"]["Strategy"];
/** A strategy armed on Alpaca's paper row, as `link.accounts[].strategies` lists it. */
const AUTO_ARMED: Strategy = {
  key: `seat:${DESK}/trend/orb`,
  desk: DESK,
  plugin: "trend",
  name: "orb",
  account: PAPER_ROW.id,
  side: "paper",
  runner: "process",
  state: "armed",
  holds: { person: null, agent: null, source: null, kernel: null },
  conditions: [],
  by_hand: false,
  caps: { notional_cap: "1000", max_contracts: "10", max_future_contracts: "0", max_intents_per_minute: 2, max_ref_price_age_ms: 5000, position_limits: { AAPL: "10" } },
  orders: { classes: ["equity"], kinds: ["market", "limit"], reprice: false },
  capital_usd: "2500",
  expires: null,
  program_digest: null,
  armed_at: "2026-12-15T14:30:00Z",
  plugin_live: null,
};
/** One Taji holds: its plugin crashed, so Resume lifts it. */
const AUTO_HELD: Strategy = {
  ...AUTO_ARMED,
  key: `seat:${DESK}/trend/gap`,
  name: "gap",
  state: "held",
  holds: { person: null, agent: null, source: null, kernel: "its plugin crashed" },
  conditions: ["crashed"],
  capital_usd: "1500",
};

/** A row while a boot brings it up, and one whose key the locked vault keeps, as `link.accounts` reads them. */
const connecting = <T extends AccountRow>(row: T): T => ({ ...row, state: "connecting", bound: false, reason: `connecting to ${row.brokerage}`, classes: [] });
const locked = <T extends AccountRow>(row: T): T => ({ ...row, state: "locked", bound: false, reason: "vault locked: unlock in Taji's window", classes: [] });

/** IBKR's Gateway linked for paper and Read-Only: its row failed on the boot's list, retrying in 30 s. */
const IBKR_FAILED: Tree = {
  ...CONNECTIONS,
  "data/coverage": coverageLinked(["ibkr"]),
  link: linked({
    venues: { alpaca: ALPACA, ibkr: { provider: "ibkr", method: "gateway", source: null, sealed: { paper: true, live: false }, tier: null, plans: false } },
    accounts: [
      clone(ROWS[0]!),
      PAPER_ROW,
      {
        ...PAPER_ROW,
        id: "ibkr_paper_00005",
        brokerage: "ibkr",
        alias: "IBKR paper ····00005",
        tail: "00005",
        kind: "individual",
        record: "ibkr",
        state: "failed",
        bound: false,
        classes: [],
        reason: `reconcile: IB refused the list: The API interface is currently in Read-Only mode.; retries after ${new Date((NOW + 30) * 1000).toISOString().replace(".000", "")}`,
      },
    ],
  }),
};

/** The opening-range desk on `stage`, every row as `as` leaves it and the vault as given, a chart pane on AAPL. */
function waitingDesk(stage: "paper" | "live", as: (row: AccountRow) => AccountRow, vault?: LinkNode["vault"]): Tree {
  const tree = deskScene(stage, 0);
  const link = tree.link as LinkNode;
  return { ...tree, link: { ...link, accounts: link.accounts.map(as), vault: vault ?? link.vault } };
}

/** The kernel's Schwab venue node (`entitlements/link.rs`), its sign-in due in 20 hours. */
const SCHWAB_VENUE = {
  provider: "schwab",
  method: "oauth",
  source: "vault",
  sealed: { paper: false, live: true },
  tier: null,
  plans: false,
  refresh_by_utc: NOW + 20 * 3600,
  relink: true,
  rotated: false,
};

/** A Schwab row linked a week ago less a day: the board shows it on, the sheet asks for the sign-in again. */
const SCHWAB_DUE: Tree = {
  ...BASE,
  ...CHANNELS,
  "data/coverage": {
    ...coverage,
    execution: coverage.execution.map((row) => (row.venue === "schwab" ? { ...row, linked: true } : row)),
    data: coverage.data.map((row) => (row.provider === "schwab" ? { ...row, linked: true } : row)),
  },
  link: linkWith({
    venues: {
      ...clone(root.link.venues),
      schwab: SCHWAB_VENUE,
    },
  }),
};

/** Robinhood linked by sign-in beside Alpaca, its one live margin account patched by `over`. */
const robinhood = (over: Partial<AccountRow> = {}): Tree => ({
  ...CONNECTIONS,
  "data/coverage": coverageLinked(["robinhood-agentic"]),
  link: linked({
    venues: {
      alpaca: ALPACA,
      "robinhood-agentic": { provider: "robinhood-agentic", method: "oauth", source: "vault", sealed: { paper: false, live: true }, tier: null, plans: false },
    },
    accounts: [
      clone(ROWS[0]!),
      PAPER_ROW,
      { ...PAPER_ROW, id: "robinhood_live_00002", brokerage: "robinhood-agentic", alias: "Robinhood ····00002", arm: "live", live: true, tail: "00002", record: "robinhood-agentic", kind: "margin", ...over },
    ],
  }),
});

/** A bracket staged on Alpaca paper: a 185.00 buy limit, a 188.00 target and a 183.50 stop. */

const TICKET: Tree = {
  ...deskScene("paper", 0),
  [`trading/${PAPER}/ticket`]: {
    staged: true,
    rev: SHOWN_REV,
    header: "AAPL · Buy limit",
    class: "Equity",
    prices: { entry: "185.00", ...priced(185, [{ take: "188.00", stop: "183.50", qty: "100" }], 100, shares(PAPER_EQUITY)), funds_pct: "11.31" },
    order_type: "limit",
    trail: null,
    route: { account: PAPER, alias: "Alpaca paper ····LE01", live: false, rule: "auto", why: "lowest fee: $0 on this order, files.alpaca.markets/disclosures/library/BrokFeeSched.pdf 2026-09-17", fee: "0" },
    stats: [
      { label: "Quantity", value: "100 shares", basis: "the clip, 100 shares — set a risk budget and a stop to size by risk" },
      { label: "Risk to stop", value: "$150.00", basis: "100 shares × 1.50 per share to stop 183.50" },
      { label: "Reward to take", value: "$300.00", basis: "100 shares × 3.00 per share to take 188.00" },
      { label: "R multiple", value: "2.00R", basis: "reward ÷ risk — re-derives while unsent" },
      { label: "Tick", value: "$0.01", basis: "$0.01 = 0.01 pt × $1" },
      { label: "Notional", value: "$18,522.00", basis: "100 shares × the 185.22 you saw" },
    ],
    disposition: { chip: "ADVISORY · CLEAR", tone: "ok", note: "100 shares, nothing refuses it" },
    drops: null,
    notice: null,
    send: "Send bracket — Buy 100 AAPL limit 185.00 · TP 188.00 · SL 183.50",
    can_send: true,
    spread: "0.02",
    price_against: "Ask − 23",
    limit_against: null,
  } satisfies TicketNode,
  [`trading/${PAPER}/draft`]: {
    rev: SHOWN_REV,
    symbol: "AAPL",
    price: "185.00",
    spot: "185.22",
    qty: "100",
    side: "Buy",
    order_type: "limit",
    trail: null,
    pairs: [{ take: "188.00", stop: "183.50", qty: "100" }],
    risk_budget: null,
    notional: null,
    tif: "DAY",
    session: "regular",
  } satisfies DraftNode,
};

/** AAPL's quote as SPY's is answered: the ticket's bid and ask halves read it. */
const AAPL_QUOTE: Tree = {
  "get/quotes?symbols=equity:AAPL": quoteBody("AAPL", "equity", { price: "185.22", size: "100" }, { bid: "185.21", ask: "185.23", bid_size: "300", ask_size: "200" }),
};
/** TICKET's buy limit tracking the quote's Mid (185.22), `held` why it holds where it does not follow. */
function trackScene(held: string | null): Tree {
  const ticket = TICKET[`trading/${PAPER}/ticket`] as TicketNode;
  const draft = TICKET[`trading/${PAPER}/draft`] as DraftNode;
  const chips = [
    { label: "Bid", value: "bid", on: false, disabled: false },
    { label: "Mid", value: "mid", on: true, disabled: false },
    { label: "Ask", value: "ask", on: false, disabled: false },
  ];
  return {
    ...TICKET,
    ...(held === null ? AAPL_QUOTE : {}),
    [`trading/${PAPER}/ticket`]: {
      ...ticket,
      prices: { entry: "185.22", ...priced(185.22, [], 100, shares(PAPER_EQUITY)), funds_pct: "11.31" },
      send: "Send — Buy 100 AAPL limit 185.22",
      // With no quote the kernel serves no distance from one.
      quote: held === null ? { bid: "185.21", ask: "185.23", mid: "185.22", ts: "2026-12-07T15:30:00Z" } : null,
      price_against: held === null ? "Ask − 1" : null,
      spread: held === null ? ticket.spread : null,
      ticks: [{ from: "0", increment: "0.0001" }, { from: "1", increment: "0.01" }],
      stats: ticket.stats.filter((one) => ["Quantity", "Tick", "Notional"].includes(one.label)),
      controls: { track: chips },
      track: { anchor: "mid", held },
    } satisfies TicketNode,
    [`trading/${PAPER}/draft`]: { ...draft, price: "185.22", pairs: [], track: "mid" } satisfies DraftNode,
  };
}

/** One working order on `symbol`'s chart, as the kernel's `orders` row carries it. */
const working = (n: number, kind: Record<string, unknown>, price: string, qty: string) => ({
  intent_id: `0199a1b2-0000-7000-8000-0000000005c${n}`,
  at_utc: NOW - 600,
  intent: { kind },
  state: "Acked",
  line_state: "WORKING",
  filled_qty: "0",
  limit_now: price,
  stop_now: null,
  price_now: price,
  resting_qty: qty,
  held: null,
  answer: null,
  why: null,
  account: PAPER,
  live: false,
  route_why: null,
});

/** `symbol`'s chart with a draft staged on Alpaca paper and one working order of its class. */
function ticketScene(
  symbol: string,
  timeframe: string,
  rows: Row[],
  spec: Spec,
  order: ReturnType<typeof working>,
  ticket: Omit<TicketNode, "route" | "disposition" | "drops" | "notice" | "can_send" | "trail">,
  draft: Omit<DraftNode, "rev" | "symbol" | "trail" | "risk_budget" | "session" | "spot"> & { spot: string },
): Tree {
  return {
    ...chartScene(symbol, timeframe, rows, spec, []),
    [`trading/${PAPER}/orders`]: [order],
    [`trading/${PAPER}/ticket`]: {
      ...ticket,
      trail: null,
      route: { account: PAPER, alias: "Alpaca paper ····LE01", live: false, rule: "auto", why: "lowest fee: $0 on this order, files.alpaca.markets/disclosures/library/BrokFeeSched.pdf 2026-09-17", fee: "0" },
      disposition: { chip: "ADVISORY · CLEAR", tone: "ok", note: "nothing refuses it" },
      drops: null,
      notice: null,
      can_send: true,
    } satisfies TicketNode,
    [`trading/${PAPER}/draft`]: { ...draft, rev: ticket.rev, symbol, trail: null, risk_budget: null, session: "regular" } satisfies DraftNode,
  };
}

/** MNQZ26: Buy 2 limit 24,850, its stop 24,800 and target 24,950; a sell limit working at 24,920. */
const TICKET_FUTURE = ticketScene(
  "MNQZ26",
  "5m",
  walk(220, 300, 24_870, 80, 0.25),
  { ...EQUITY, class: "future", tick: 0.25, multiplier: 2 },
  working(1, { Order: { instrument: { Future: { root: "MNQ", year: 2026, month: 12 } }, side: "Sell", qty: "1", entry: { Limit: "24920.00" }, tif: "Day" } }, "24920.00", "1"),
  {
    staged: true,
    rev: SHOWN_REV,
    header: "MNQZ26 · BUY · LIMIT 24850.00",
    class: "Future",
    prices: { entry: "24850.00", ...priced(24850, [{ take: "24950.00", stop: "24800.00", qty: "2" }], 2, { tick: 0.25, perPoint: 2, equity: null }), funds_pct: "60.77" },
    order_type: "limit",
    send: "Send bracket — Buy 2 MNQZ26 limit 24850.00 · TP 24950.00 · SL 24800.00",
    stats: [
      { label: "Quantity", value: "2", basis: "the clip, 1 contracts — set a risk budget and a stop to size by risk" },
      { label: "Risk to stop", value: "$200.00", basis: "50 pt × $2 × 2 contracts to stop 24,800.00" },
      { label: "Reward to take", value: "$400.00", basis: "100 pt × $2 × 2 contracts to take 24,950.00" },
      { label: "R multiple", value: "2.00R", basis: "reward ÷ risk — re-derives while unsent" },
      { label: "Notional", value: "$99,400.00", basis: "2 contracts × 24,850.00 × $2 per point" },
      { label: "Tick", value: "$0.50", basis: "$0.50 = 0.25 pt × $2" },
    ],
  },
  { price: "24850.00", spot: "24871.25", qty: "2", side: "Buy", order_type: "limit", pairs: [{ take: "24950.00", stop: "24800.00", qty: "2" }], notional: null, tif: "Day" },
);

/** DOGE/USD: Buy $500 at a 0.12345 limit, good till canceled; a sell limit working at 0.12600. */
const TICKET_CRYPTO = ticketScene(
  "DOGE/USD",
  "1h",
  walk(200, 3600, 0.12345, 0.004, 0.00001),
  CRYPTO,
  working(2, { Order: { instrument: { Crypto: { pair: "DOGE/USD" } }, side: "Sell", qty: "2000", entry: { Limit: "0.12600" }, tif: "Gtc" } }, "0.12600", "2000"),
  {
    staged: true,
    rev: SHOWN_REV,
    header: "DOGE/USD · BUY · LIMIT 0.12345",
    class: "Crypto",
    prices: { entry: "0.12345", pairs: [], next_pair_qty: "4050.22276225", defaults: null, funds_pct: null },
    order_type: "limit",
    send: "Send — 4,050.22 DOGE LIMIT",
    stats: [
      { label: "Quantity", value: "4,050.22", basis: "= $500.00 ÷ 0.12345, to the pair's step" },
      { label: "Cost", value: "$500.00", basis: "$500.00 → 4,050.22 DOGE at 0.12345" },
    ],
  },
  { price: "0.12345", spot: "0.12391", qty: "4050.22276225", side: "Buy", order_type: "limit", pairs: [], notional: "500", tif: "Gtc" },
);

/** AAPL 17 Oct 25 190 C: Buy 5 at a 3.20 limit; a sell-to-close limit working at 3.50. */
const TICKET_OPTION = ticketScene(
  "AAPL251017C00190000",
  "5m",
  walk(220, 300, 3.3, 0.25, 0.01),
  { ...EQUITY, class: "option", tick: 0.01, multiplier: 100 },
  working(
    3,
    {
      Order: {
        instrument: { Option: { root: "AAPL", expiry: "2025-10-17", strike: "190", right: "Call" } },
        side: "Sell",
        effect: "Close",
        qty: "2",
        entry: { Limit: "3.50" },
        tif: "Day",
      },
    },
    "3.50",
    "2",
  ),
  {
    staged: true,
    rev: SHOWN_REV,
    header: "AAPL251017C00190000 · BUY · LIMIT 3.20",
    class: "Option",
    prices: { entry: "3.20", ...priced(3.2, [], 5, { tick: 0.01, perPoint: 100, equity: PAPER_EQUITY }), funds_pct: "0.20" },
    order_type: "limit",
    send: "Send — 5 contracts AAPL LIMIT",
    stats: [
      { label: "Quantity", value: "5", basis: "the clip, 100 contracts — set a risk budget and a stop to size by risk" },
      { label: "Cost", value: "$1,600.00", basis: "5 contracts × 3.20 × 100 shares" },
      { label: "Breakeven", value: "193.20", basis: "190 strike + 3.20" },
    ],
  },
  { price: "3.20", spot: "3.31", qty: "5", side: "Buy", order_type: "limit", pairs: [], notional: null, tif: "Day" },
);

/** DOGE/USD sized in units: 2,000 DOGE at 0.12345, its dollars one click away. */
const TICKET_CRYPTO_UNITS: Tree = {
  ...TICKET_CRYPTO,
  [`trading/${PAPER}/ticket`]: {
    ...(TICKET_CRYPTO[`trading/${PAPER}/ticket`] as TicketNode),
    stats: [
      { label: "Quantity", value: "2,000", basis: "the clip, 100 DOGE — set a risk budget and a stop to size by risk" },
      { label: "Cost", value: "$246.90", basis: "2,000 DOGE × 0.12345" },
    ],
  },
  [`trading/${PAPER}/draft`]: { ...(TICKET_CRYPTO[`trading/${PAPER}/draft`] as DraftNode), qty: "2000", notional: null },
};

/** A first run's plugin rows: the fixture's and the four built-ins its Plugins step shows, each with its manifest's card. */
const FIRST_PLUGINS = [...pluginRows, ...["taji-orderflow", "taji-gex", "taji-darkpool", "taji-sectors"].map((id) => pluginRow(id))];
/** The welcome on a fresh device: no desk, no venue, an unsealed vault. */
export const firstRun = (device: { kind: "touchid" | null; enrolled: false; bound: boolean } = NO_SLOT): Tree => ({
  ...BASE,
  plugins: FIRST_PLUGINS,
  desks: [],
  link: { ...clone(unlocked), vault: { state: "unsealed", locks_at: null, ttl_hours: 12, device } },
});
/** The welcome on a used kernel whose vault locked: Alpaca linked, a Touch ID slot. */
const lockedWelcome = (): Tree => ({
  ...CONNECTIONS,
  plugins: FIRST_PLUGINS,
  link: linked({ vault: { state: "locked", locks_at: null, ttl_hours: 12, device: SLOT } }),
});
const WHEEL = "01994f5c-8f00-7000-8000-00000000d1b2";
/** The welcome's board once Alpaca paper is linked, over the one desk Taji opens on. */
const linkedWelcome = (): Tree => ({
  ...CONNECTIONS,
  plugins: FIRST_PLUGINS,
  link: linked({ vault: { state: "unlocked", locks_at: NOW + 8 * 60, ttl_hours: 12, device: SLOT } }),
  desks: [{ id: DESK, name: null, created_at: NOW, last_active: NOW, active: true, notes: 0 }],
});
/** The board of a keyless first run: only SEC EDGAR and Yahoo on, no account but the sim, no venue. */
const keylessWelcome = (): Tree => ({
  ...linkedWelcome(),
  link: linked({ venues: {}, accounts: [clone(ROWS[0]!)] }),
  "data/coverage": {
    ...coverage,
    data: coverage.data.map((row) => ({ ...row, linked: row.provider === "edgar" || row.provider === "yahoo" })),
    execution: coverage.execution.map((row) => ({ ...row, linked: false })),
  },
});

/** The first run's board on an unsealed vault: the keyless board, nothing sealed yet. */
const keylessFirst = (device: { kind: "touchid" | null; enrolled: false; bound: boolean } = NO_SLOT): Tree => {
  const tree = keylessWelcome();
  return { ...tree, link: { ...(tree.link as LinkNode), vault: { state: "unsealed", locks_at: null, ttl_hours: 12, device } } };
};

/** A watchlist of three stocks, BTC/USD at Alpaca's four decimals, and ESZ26 whose quotes stream
 *  states its last but no change while the node states 40. */
function quotedList(): Tree {
  const [equity, future, crypto] = LISTED;
  const live = { refused: null, source: "alpaca" };
  const tree = chartScene("AAPL", "5m", walk(200, 300, 345, 1.2, 0.01), EQUITY, []);
  return {
    ...tree,
    [`desk/${DESK}/watchlist`]: {
      ...watchlist,
      rows: [
        quoted(equity!, "AAPL", 300, 2, live),
        quoted(equity!, "SPY", 700, 4, live),
        quoted(equity!, "NVDA", 200, 2, live),
        quoted(crypto!, "BTC/USD", 80_000.1234, 500.1234, live),
        quoted(future!, "ESZ26", 7_750, 40, { refused: null, source: "tradestation" }),
      ],
    },
    "quotes/ESZ26": { symbol: "ESZ26", last: "7750.00", as_of: null, prev_close: null, change: null, change_pct: null, session: "regular", session_change: null, session_change_pct: null, next: null },
  };
}

/** AAPL 1m on Alpaca Basic, 15 minutes late: the forming bar is the one that opened 15 minutes ago. */
function delayedMinuteScene(): Tree {
  const rows: Row[] = walk(200, 60, 231, 0.6, 0.01).map((row) => ({ ...row, t: row.t - 900 }));
  rows[rows.length - 1] = { ...rows.at(-1)!, closed: false };
  const tree = chartScene("AAPL", "1m", rows, EQUITY, []);
  const bars = `desk/${DESK}/chart/1/series`;
  return { ...tree, [bars]: { ...(tree[bars] as object), source: "alpaca", liveness: "delayed", delay_s: 900 } };
}

/** The three stock rows of `quotedList` with no figure: the node's refusal in each. */
function unquotedList(refused: string, figures: boolean): Listed[] {
  const [equity] = LISTED;
  const rows = [quoted(equity!, "AAPL", 300, 1.5), quoted(equity!, "SPY", 700, 4), quoted(equity!, "NVDA", 200, 2)];
  const none = { last: null, prev_close: null, change: null, change_pct: null, volume: null };
  return rows.map((row) => ({ ...row, ...(figures ? {} : none), source: null, refused: figures ? null : refused }));
}

/** A desk whose linked sources serve AAPL no bars (`code` the refusal's tag), its watchlist's streams each answered `off`. */
function noLiveScene(rows: Listed[], error: string, code: string | null): Tree {
  const tree = chartScene("AAPL", "1m", walk(10, 60, 345, 0.6, 0.01), EQUITY, []);
  const bars = `desk/${DESK}/chart/1/series`;
  return {
    ...tree,
    [bars]: { ...(tree[bars] as object), rows: [], count: 0, extent: null, source: null, liveness: "disconnected", delay_s: null, last_tick_utc: null, error, code },
    [`desk/${DESK}/watchlist`]: { ...watchlist, rows },
  };
}

/** AAPL 1m live off Alpaca after Robinhood's window closed: its status names robinhood-agentic down, and that it reopens. */
function downScene(): Tree {
  const tree = chartScene("AAPL", "1m", walk(200, 60, 231, 0.6, 0.01), EQUITY, []);
  const bars = `desk/${DESK}/chart/1/series`;
  return { ...tree, [bars]: { ...(tree[bars] as object), source: "alpaca", liveness: "live", down: [{ provider: "robinhood-agentic", reason: "Robinhood's window closed", reopen: true }] } };
}

/** Tradovate alone linked: nothing streams AAPL, SPY or NVDA, each stream refused `not_served`. */
const TRADOVATE_OFF = Object.fromEntries(
  ["AAPL", "SPY", "NVDA"].map((symbol) => [symbol, { type: "error", status: 501, error: { error: "not_served", product: "quotes", skipped: [{ provider: "tradovate", reason: "serves no equity quotes" }], reason: "tradovate: serves no equity quotes" } }]),
);

/** Massive's history plan: each stream refused, the seed's one read the figures shown. */
const MASSIVE_OFF = Object.fromEntries(
  ["AAPL", "SPY", "NVDA"].map((symbol) => [symbol, { type: "status", symbol, provider: "failed", liveness: null, delay_s: null, last_tick_utc: null, error: "massive: your plan does not stream quotes", code: "not_entitled" }]),
);

const DELAYED_AAPL: DayJson = { symbol: "AAPL", last: "231.50", as_of: null, prev_close: "230.75", change: "0.75", change_pct: "0.3250", session: "regular", session_change: null, session_change_pct: null, next: null, delayed: true };

/** Nothing linked but Taji's simulator and the keyless Yahoo and EDGAR: the first link's board. */
/** `first`'s prompt as the kernel serves it (`entitlements/flows.rs` `first`). */
const FIRST_PROMPT =
  "I want to link my first provider in Taji (flow first). With the taji MCP tools: read flows and link/forms, then ask me one question: which provider and, where it has both, paper or live (paper first; a live form only on my yes). Then call flow/pass {flow: first, to: <form>}, ui_open {form}, and walk that form's flow.";
const NOTHING_LINKED: Tree = {
  ...BASE,
  ...CHANNELS,
  link: linkWith({ venues: {}, accounts: [clone(ROWS[0]!)], data: { ...clone(root.link.data), databento: null } }),
  "data/coverage": {
    ...coverage,
    data: coverage.data.map((row) => ({ ...row, linked: row.provider === "yahoo" || row.provider === "edgar" })),
    execution: coverage.execution.map((row) => ({ ...row, linked: false })),
  },
};

/** The dock with Hiding off: shown, the canvas ending beside it. */
const DOCK_SHOWN = { "taji.dock.hide": false };

export const SCENES: Scene[] = [
  { id: "connections", title: "Connections: the headline, Brokerages with Alpaca linked on paper and delayed 15m, Market data with Databento linked and 7 free sources on", url: "?view=connections", tree: CONNECTIONS, height: 1900 },
  { id: "connections-narrow", title: "Connections at 800: the cards in one column below 840px", url: "?view=connections", tree: CONNECTIONS, width: 800, height: 1900 },
  { id: "connections-1440-full", title: "Connections, the whole page: the headline, the Your agent hero, then Brokerages, Market data, Channels and Your phone, each with its picture", url: "?view=connections", get tree() { return { ...CONNECTIONS, ...remoteTree() }; }, height: 2200 },
  { id: "connections-free-shown", title: "Connections with Market data's free sources shown: each keyless row, On or Off its sub", url: "?view=connections", tree: CONNECTIONS, height: 1900, click: { at: '[data-eid="cx.data.free.show"]' } },
  {
    id: "connections-channels",
    title: "Connections › Channels: Discord sent at 14:02 with Unlink, Slack not paired with Pair, the webhook's send refused, iMessage never sent; an alert arriving, a sample",
    url: "?view=connections",
    tree: CHANNELS_LINKED,
    height: 1900,
  },
  {
    id: "connections-channels-locked",
    title: "Connections › Channels after a restart, the vault locked: Discord, Slack and the webhook Vault locked, iMessage linked with Unlink",
    url: "?view=connections",
    get tree() { return {
      ...CONNECTIONS,
      link: linked({ vault: { state: "locked", locks_at: null, ttl_hours: 12, device: SLOT } }),
      channels: channels({ discord: { state: "locked" }, slack: { state: "locked" }, webhook: { state: "locked" }, imessage: { state: "linked" } }),
    }; },
    height: 1900,
    // A locked vault opens the unlock sheet once at boot; closed, the page shows.
    press: ["Close"],
  },
  {
    id: "connections-channel-unlink",
    title: "Connections › Channels: Discord's Unlink pressed, the unlink confirm open, Keep focused",
    url: "?view=connections",
    tree: CHANNELS_LINKED,
    height: 1900,
    click: { at: '[data-eid="channel.discord.unlink"]' },
  },
  { id: "connections-channels-narrow", title: "Connections › Channels at 940: the cards in one column", url: "?view=connections", tree: CHANNELS_LINKED, width: 940, height: 1900 },
  {
    id: "settings-voice",
    title: "Settings › Voice mode, its own card: Voice Marin (the provider's default) with Change, Provider OpenAI (Gemini not linked), Speed Normal, Microphone, Volume, each over its line",
    url: "?view=settings",
    get tree() { return {
      ...CONNECTIONS,
      voice: VOICE_ROWS,
    }; },
    height: 1900,
  },
  { id: "connections-remote", title: "Connections › Your phone, never set up: Remote Control Not set up with Set up, the phone glyph over Scan here once Remote Control is on", url: "?view=connections", get tree() { return { ...CONNECTIONS, ...remoteTree() }; }, height: 1900 },
  {
    id: "connections-remote-on",
    title: "Connections › Your phone, Remote Control on with two phones paired: On · its host and •••, the QR of its host's /app/",
    url: "?view=connections",
    get tree() { return { ...CONNECTIONS, ...remoteTree({ ...TS_ON, devices: [IPHONE, PIXEL] }) }; },
    height: 1900,
  },
  {
    id: "connections-remote-off",
    title: "Connections › Your phone, Remote Control off with the sign-in and phones kept: Off and •••, the phone glyph",
    url: "?view=connections",
    get tree() { return { ...CONNECTIONS, ...remoteTree({ ...TS_ON, state: "off", devices: [IPHONE, PIXEL] }) }; },
    height: 1900,
  },
  {
    id: "connections-remote-menu",
    title: "Connections › Your phone, Remote Control's ••• open below the row, end-aligned: iPhone (seen 14:02, Synced) and Pixel 9 each with Forget and its sessions each with Sign out, then Turn off, Pair a phone and Sign out of Tailscale",
    url: "?view=connections",
    get tree() { return { ...CONNECTIONS, ...remoteTree({ ...TS_ON, devices: [IPHONE, PIXEL] }) }; },
    height: 1900,
    click: { at: '[data-eid="remote.more"]' },
  },
  {
    id: "connections-remote-sessions",
    title: "Connections › Your phone, Remote Control's ••• open: under iPhone a Home Screen app (internet, 203.0.113.24) and a Safari tab (tailnet), under Pixel 9 a Chrome tab, each with since, seen and Sign out",
    url: "?view=connections",
    get tree() { return { ...CONNECTIONS, ...remoteTree({ ...TS_ON, devices: [IPHONE, PIXEL] }) }; },
    height: 1900,
    click: { at: '[data-eid="remote.more"]' },
  },
  {
    id: "connections-remote-sign-out",
    title: "Connections › Your phone, Remote Control's ••• then the iPhone Safari tab's Sign out pressed: its confirm open, Sign out Safari on iPhone?, Keep focused",
    url: "?view=connections",
    get tree() { return { ...CONNECTIONS, ...remoteTree({ ...TS_ON, devices: [IPHONE, PIXEL] }) }; },
    height: 1900,
    click: { at: '[data-eid="remote.more"]' },
    after: ["Sign out Safari on iPhone"],
  },
  {
    id: "connections-remote-expiring",
    title: "Connections › Your phone, nine days before Tailscale's key expiry: Signs out Oct 9, uncoloured; ••• adds Turn off key expiry",
    url: "?view=connections",
    get tree() { return { ...CONNECTIONS, ...remoteTree({ ...TS_ON, expires_utc: Date.UTC(2026, 9, 9, 16, 30) / 1000 }) }; },
    height: 1900,
  },
  {
    id: "connections-remote-reconnecting",
    title: "Connections › Your phone while Remote Control's sidecar starts again: Reconnecting, uncoloured; ••• opens on why, then the phones",
    url: "?view=connections",
    get tree() { return { ...CONNECTIONS, ...remoteTree({ ...TS_ON, state: "reconnecting", error: `Tailscale: ${TS_HOST} stopped answering from the internet` }) }; },
    height: 1900,
    click: { at: '[data-eid="remote.more"]' },
  },
  {
    id: "connections-remote-error",
    title: "Connections › Your phone, Remote Control signed out: Signed out behind the alert mark, and •••",
    url: "?view=connections",
    get tree() { return { ...CONNECTIONS, ...remoteTree({ ...TS_ON, state: "off", error: SIGNED_OUT }) }; },
    height: 1900,
  },
  { id: "connections-agent-apps", title: "Connections › Your agent: Claude Code connected, Cursor set up for another copy of Taji, Codex with only its Connect; the sample desk named for Claude Code", url: "?view=connections", tree: CONNECTIONS, height: 1900 },
  { id: "connections-agent-apps-many", title: "Connections › Your agent on a device with twelve agent apps found, none set up", url: "?view=connections", get tree() { return { ...CONNECTIONS, agent: AGENT_APPS_MANY }; }, width: 1440, height: 900 },
  { id: "connections-agent-apps-more", title: "Connections › Your agent on a device with twelve agent apps found: More apps open, a Connect for each app past the first three", url: "?view=connections", get tree() { return { ...CONNECTIONS, agent: AGENT_APPS_MANY }; }, width: 1440, height: 900, click: { at: '[data-eid="agentapps.more"]' } },
  {
    id: "connections-agent-apps-connected",
    title: "Connections › Your agent, Codex's Connect pressed: Connected: start a new session in Codex, its Connect gone",
    url: "?view=connections",
    tree: CONNECTIONS,
    answers: { "agent/connect": { status: 200, body: { ...AGENT_APPS, platforms: AGENT_APPS.platforms!.map((one) => (one.id === "codex" ? { ...one, command: AGENT_APPS.bridge, registered: true, current: true } : one)) } } },
    height: 1900,
    click: { at: '[data-eid="agentapp.codex.connect"]' },
  },
  {
    id: "connections-agent-apps-refused",
    title: "Connections › Your agent, Codex's Connect pressed from a copy Taji cannot stay in: the kernel's sentence behind the alert mark, Connect kept",
    url: "?view=connections",
    tree: CONNECTIONS,
    answers: { "agent/connect": { status: 409, body: { error: "move_first", reason: "drag Taji to Applications, then open it from there" } } },
    height: 1900,
    click: { at: '[data-eid="agentapp.codex.connect"]' },
  },
  {
    id: "settings-recorder",
    title: "Settings › Recorder's page: 3 recording · 1 not served · 48.3 MB store, the switch on, the store's size and each item held",
    url: "?view=settings&recorder=1",
    get tree() { return { ...CONNECTIONS, recorder: RECORDER }; },
    height: 900,
  },
  {
    id: "settings-recorder-narrow",
    title: "Settings › Recorder's page at 900 wide: Back, the switch and the items, nothing cut",
    url: "?view=settings&recorder=1",
    get tree() { return { ...CONNECTIONS, recorder: RECORDER }; },
    width: 900,
    height: 700,
  },
  {
    id: "settings-recorder-off",
    title: "Settings › Recorder off: its page lists what is held under Off. What is held is kept.",
    url: "?view=settings&recorder=1",
    get tree() { return { ...CONNECTIONS, recorder: RECORDER }; },
    settings: { recorder_off: true },
    height: 900,
  },
  {
    id: "settings-recorder-tape",
    title: "Settings › Recorder's Tape: SPY held off Alpaca, QQQ refused as billed, SPY? not an item, AAPL waiting, 14 days kept; the tape rows in the table under it",
    url: "?view=settings&recorder=1",
    get tree() { return { ...CONNECTIONS, recorder: RECORDER_TAPE }; },
    settings: { recorder_tape: ["equity:SPY", "equity:QQQ", "SPY?", "equity:AAPL"], recorder_tape_days: 14 },
    height: 1100,
  },
  {
    id: "settings-recorder-refused",
    title: "Settings › Recorder's page with a long refusal reason wrapping in its cell, and a product's words after its title",
    url: "?view=settings&recorder=1",
    get tree() { return { ...CONNECTIONS, recorder: RECORDER_REFUSED }; },
    height: 900,
  },
  { id: "connections-head-tip", title: "Connections › Compare coverage: the Data matrix's Alpaca head hovered, its tip under it", url: "?view=connections&compare=1", tree: CONNECTIONS, height: 1500, hover: '[data-eid="head.alpaca"]' },
  {
    id: "connections-nothing-linked",
    title: "Connections with nothing linked: every brokerage row says Link, Market data's rows Link, the free line under them",
    url: "?view=connections",
    tree: NOTHING_LINKED,
    height: 1400,
  },
  {
    id: "connections-agent-linking",
    title: "Connections with nothing linked and Claude Code linking Alpaca past its account step: Alpaca's row reads Claude Code · Working, a spin",
    url: "?view=connections",
    get tree() { return { ...NOTHING_LINKED, flows: alpacaFlow(1, { plugin: "alpaca", at: { step: "keys", word: null, say: null, detail: null, until_utc: null }, hand: { session: "s1", agent: "claude", name: "Claude Code", state: "working", why: null, last: { text: "Browsing", at_utc: 0 }, flow: "alpaca-paper" } }) }; },
    height: 1400,
  },
  {
    id: "connections-agent-your-turn",
    title: "Connections with nothing linked and Claude Code waiting on you at Alpaca's keys: Alpaca's row reads Claude Code · Waiting on you, its dot gold",
    url: "?view=connections",
    get tree() { return { ...NOTHING_LINKED, flows: alpacaFlow(1, { plugin: "alpaca", at: { step: "keys", word: null, say: null, detail: null, until_utc: null }, hand: { session: "s1", agent: "claude", name: "Claude Code", state: "needs_you", why: "Paste your paper keys", last: null, flow: "alpaca-paper" } }) }; },
    height: 1400,
  },
  {
    id: "connections-first-ask",
    title: "Connections with nothing linked and Claude Code installed: the Brokerages card's title row ends in Claude Code and Ask",
    url: "?view=connections",
    get tree() { return { ...NOTHING_LINKED, "agent/adapters": AGENT_ON, flows: flows("first", "Link your first provider", [], { prompt: FIRST_PROMPT }) }; },
    height: 1400,
  },
  {
    id: "connections-first-asked",
    title: "Claude Code handed the first link and asking which provider: the Brokerages card's act reads Claude Code · Waiting on you, its dot gold, where Ask stood; every row still offers Link",
    url: "?view=connections",
    get tree() { return { ...NOTHING_LINKED, "agent/adapters": AGENT_ON, flows: flows("first", "Link your first provider", [], { prompt: FIRST_PROMPT, hand: { session: "s1", agent: "claude", name: "Claude Code", state: "needs_you", why: "Which provider first?", last: null, flow: "first" } }) }; },
    height: 1400,
  },
  { id: "connections-alpaca", title: "Connections › Alpaca's page: a paper account, its stages, plan, routing, what it gives and its Coverage on equities' Orders", url: "?view=connections&provider=alpaca", tree: CONNECTIONS, height: 1900 },
  {
    id: "connections-alpaca-undetected",
    title: "Alpaca's page, its plan not detected: the Plan row says Not detected with Check again",
    url: "?view=connections&provider=alpaca",
    height: 1900,
    get tree() { return { ...CONNECTIONS, link: linked({ venues: { alpaca: { ...ALPACA, tier: null, plans: true } } }) }; },
  },
  { id: "connections-alpaca-coverage", title: "Connections › Alpaca's page opened on options: its Coverage tab on Options, Alpaca's column alone", url: "?view=connections&provider=alpaca&class=option", tree: CONNECTIONS, height: 1900 },
  { id: "connections-schwab", title: "Connections › Schwab's page, unlinked: Not linked, its Link, what linking adds and its Coverage", url: "?view=connections&provider=schwab", tree: CONNECTIONS, height: 1400 },
  {
    id: "connections-alpaca-live",
    title: "Alpaca's page with a live row: Auto-route Off, a ceiling over one seat, routing on three faces",
    url: "?view=connections&provider=alpaca",
    height: 1900,
    get tree() { return {
      ...CONNECTIONS,
      link: linked({
        venues: { alpaca: { ...ALPACA, sealed: { paper: true, live: true } } },
        accounts: [clone(ROWS[0]!), PAPER_ROW, LIVE_ROW],
      }),
    }; },
  },
  {
    id: "connections-strategies",
    title: "Alpaca's page with strategies on its paper row: one armed with Halt and Disarm, one held by Taji with Resume",
    url: "?view=connections&provider=alpaca",
    height: 1900,
    get tree() { return { ...CONNECTIONS, link: linked({ accounts: [clone(ROWS[0]!), { ...PAPER_ROW, allocated_usd: "2500", strategies: [AUTO_ARMED, AUTO_HELD] }] }) }; },
  },
  {
    id: "connections-strategies-live",
    title: "Alpaca's page with a live strategy armed on the live row: LIVE in red beside its name, beside a paper one with none",
    url: "?view=connections&provider=alpaca",
    height: 1900,
    get tree() { return {
      ...CONNECTIONS,
      link: linked({
        accounts: [
          clone(ROWS[0]!),
          { ...PAPER_ROW, allocated_usd: "2500", strategies: [AUTO_ARMED] },
          { ...LIVE_ROW, strategies: [{ ...AUTO_ARMED, key: `seat:${DESK}/trend/live`, name: "live", account: LIVE_ROW.id, side: "live", plugin_live: true }] },
        ],
      }),
    }; },
  },
  {
    id: "connections-alpaca-unlink",
    title: "Alpaca's Unlink pressed: the confirm below it, Keep focused",
    url: "?view=connections&provider=alpaca",
    height: 1900,
    tree: CONNECTIONS,
    press: ["Unlink Alpaca"],
  },
  {
    id: "connections-alpaca-unbound",
    title: "Alpaca's page with its paper row not bound, and why",
    url: "?view=connections&provider=alpaca",
    height: 1900,
    get tree() { return { ...CONNECTIONS, link: linked({ accounts: [clone(ROWS[0]!), { ...PAPER_ROW, state: "unbound", bound: false, reason: "bind: 401 unauthorized" }] }) }; },
  },
  {
    id: "connections-alpaca-connecting",
    title: "Connections right after an unlock: Alpaca's row Connecting, the dot still under reduced motion",
    url: "?view=connections",
    height: 1900,
    get tree() { return { ...CONNECTIONS, link: linked({ accounts: [connecting(clone(ROWS[0]!)), connecting(PAPER_ROW)] }) }; },
  },
  {
    id: "connections-ibkr-failed",
    title: "Connections with IBKR's paper row failed on a Read-Only Gateway: IBKR's row Failed",
    url: "?view=connections",
    height: 1900,
    tree: IBKR_FAILED,
  },
  {
    id: "connections-locked",
    title: "Connections after a restart, the vault locked: Alpaca's row Vault locked",
    url: "?view=connections",
    height: 1900,
    get tree() { return {
      ...CONNECTIONS,
      link: linked({
        vault: { state: "locked", locks_at: null, ttl_hours: 12, device: SLOT },
        venues: { alpaca: { ...ALPACA, sealed: { paper: true, live: true } } },
        accounts: [clone(ROWS[0]!), locked(PAPER_ROW), locked(LIVE_ROW)],
      }),
    }; },
    // A locked vault opens the unlock sheet once at boot; closed, the page shows.
    press: ["Close"],
  },
  { id: "connections-schwab-due", title: "Schwab's page, its sign-in due", url: "?view=connections&provider=schwab", tree: SCHWAB_DUE },
  {
    id: "connections-robinhood",
    title: "Robinhood's page: one live account, the sign-in, no stages, no plan",
    url: "?view=connections&provider=robinhood-agentic",
    get tree() { return robinhood(); },
  },
  {
    id: "connections-robinhood-by-class",
    title: "Robinhood's page, Order routing opened by class: a pick per class it trades, then the caption",
    url: "?view=connections&provider=robinhood-agentic",
    get tree() { return robinhood(); },
    click: { at: '[data-eid="prov.page.routing.show"]' },
  },
  {
    id: "connections-robinhood-failed",
    title: "Robinhood's page, its one account failed to bind: the summary says Failed, the account's cell why and when it retries",
    url: "?view=connections&provider=robinhood-agentic",
    get tree() { return robinhood({ state: "failed", bound: false, kind: "", approvals: true, reason: "bind: the venue listed no accounts; retries after 2026-09-30T17:05:25Z" }); },
  },
  ...(["yahoo", "edgar", "fred"] as const).map((key) => {
    const also = { yahoo: ["massive", "yahoo"], edgar: ["edgar"], fred: ["fred"] }[key];
    return {
      id: `connections-${key}`,
      title: {
        yahoo: "Yahoo's page, linked: what it is, a row per panel it feeds, the hub's order tail where it is not first",
        edgar: "EDGAR's page, linked: what it is, the Financials row it feeds, first in the hub's order",
        fred: "FRED's page, linked: what it is, the Calendar row its releases feed",
      }[key],
      url: `?view=connections&provider=${key}`,
      get tree() { return { ...CONNECTIONS, "data/coverage": coverageLinked(also), ...(key === "yahoo" ? { "data/panels": panelsMassive } : {}) }; },
      // Tall enough that the page under the stacked list shows whole.
      height: 1900,
    };
  }),
  {
    id: "connections-yahoo-off",
    title: "Yahoo's page, its data switched off: the switch off and its caption",
    url: "?view=connections&provider=yahoo",
    get tree() { return { ...CONNECTIONS, "data/coverage": coverageLinked(["massive", "yahoo"]), "data/panels": panelsMassive, link: linked({ data: dataOff("yahoo") }) }; },
    height: 1900,
  },
  {
    id: "connections-alpaca-data-off",
    title: "Connections with Alpaca's data switched off: its row Data off, the account still linked",
    url: "?view=connections",
    get tree() { return { ...CONNECTIONS, link: linked({ data: dataOff("alpaca") }) }; },
    height: 1900,
  },
  {
    id: "connections-provider-off",
    title: "Connections with Yahoo linked and its data off, the free sources shown: Yahoo's row Off",
    url: "?view=connections",
    get tree() { return { ...CONNECTIONS, "data/coverage": coverageLinked(["yahoo"]), link: linked({ data: dataOff("yahoo") }) }; },
    height: 900,
    click: { at: '[data-eid="cx.data.free.show"]' },
  },
  {
    id: "connections-yahoo-unseated",
    title: "Connections with Yahoo not running, the free sources shown: Yahoo's row Not running, the reason its sub",
    url: "?view=connections",
    get tree() { return {
      ...CONNECTIONS,
      "data/coverage": {
        ...coverageLinked(),
        data: coverageLinked().data.map((row) =>
          row.provider === "yahoo"
            ? { ...row, linked: false, unseated: "yahoo is not running: no Python: .python holds no interpreter (make setup lays one; TAJI_PYTHON names it)" }
            : row,
        ),
      },
    }; },
    height: 900,
    click: { at: '[data-eid="cx.data.free.show"]' },
  },
  {
    id: "connections-env-switch",
    title: "Alpaca's key set in the environment: its row's sub ends Set in the environment",
    url: "?view=connections",
    get tree() { return { ...CONNECTIONS, link: linked({ venues: { alpaca: { ...ALPACA, source: "env" } } }) }; },
  },
  { id: "connections-databento", title: "Connections › Databento's page: plan, data routing, and its Coverage per class on Data", url: "?view=connections&provider=databento", tree: CONNECTIONS },
  {
    id: "connections-databento-plans",
    title: "Databento's page, its plan measured per class: the Plan table inside What Databento gives you, opened; a class not on the plan in caption ink, one not measured left out",
    url: "?view=connections&provider=databento",
    get tree() { return { ...CONNECTIONS, link: linked({ data: { ...clone(root.link.data), databento: { ...clone(root.link.data).databento, tier: { equity: "realtime", option: "delayed", future: "refused", index: null } } } as LinkNode["data"] }) }; },
    height: 1900,
    click: { at: '[data-eid="prov.page.more.show"]' },
  },
  {
    id: "connections-databento-pinned",
    title: "Databento's page, equities pinned to Databento",
    url: "?view=connections&provider=databento",
    get tree() { return { ...CONNECTIONS, link: linked({ prefer: { ...clone(PREFER), data: { ...PREFER.data, equity: ["databento"] } } }) }; },
  },
  {
    id: "connections-linking",
    title: "Alpaca's page while IBKR links: every act disabled",
    url: "?view=connections&provider=alpaca",
    get tree() { return { ...CONNECTIONS, link: linked({ linking: { verb: "link/venue/link", record: "ibkr", url: null, since_utc: Date.UTC(2026, 8, 30, 19, 44) / 1000 } }) }; },
  },
  { id: "settings", title: "Settings: Vault, Recorder and Startup (Open Taji at login, in Taji's window) in one card, each under its h2; then Voice mode's own card (OpenAI linked, Gemini not)", url: "?view=settings", get tree() { return { ...CONNECTIONS, recorder: RECORDER, voice: VOICE_ROWS }; }, height: 1200 },
  { id: "settings-narrow", title: "Settings at 800: the card and Voice mode's in one column, nothing cut", url: "?view=settings", get tree() { return { ...CONNECTIONS, recorder: RECORDER, voice: VOICE_ROWS }; }, width: 800, height: 1200 },
  { id: "settings-vault", title: "Settings › Vault's page, unlocked: the 12-hour lock on", url: "?view=settings&vault=1", tree: CONNECTIONS },
  {
    id: "settings-vault-device",
    title: "Settings › Vault's page, unlocked with no Touch ID slot yet: its row, Turn on",
    url: "?view=settings&vault=1",
    get tree() { return { ...CONNECTIONS, link: linked({ vault: { state: "unlocked", locks_at: NOW + 8 * 60 * 60, ttl_hours: 12, device: NO_SLOT } }) }; },
  },
  {
    id: "settings-vault-locked",
    title: "Settings › Vault's page, locked: Unlock",
    url: "?view=settings&vault=1",
    get tree() { return { ...CONNECTIONS, link: linked({ vault: { state: "locked", locks_at: null, ttl_hours: 12, device: SLOT } }) }; },
    // A locked vault opens the unlock sheet once at boot; closed, the page shows.
    press: ["Close"],
  },
  { id: "settings-vault-forget", title: "Settings › Vault's Forget everything pressed: the link sheet's Forget everything pane opens at the page's edge, Cancel focused", url: "?view=settings&vault=1", tree: CONNECTIONS, press: ["Forget everything"] },
  { id: "settings-vault-narrow", title: "Settings › Vault's page at 940: Back and the page, nothing cut", url: "?view=settings&vault=1", tree: CONNECTIONS, width: 940 },
  { id: "connections-compare", title: "Connections › Compare coverage: Back, the class bar, Equities' data sheet, each column head a mark over its name", url: "?view=connections&compare=1", tree: CONNECTIONS, height: 1500 },
  { id: "connections-compare-options", title: "Connections › Compare coverage on Options: Alpaca and Databento linked, each column named", url: "?view=connections&compare=1&class=option", tree: CONNECTIONS, height: 1500 },
  { id: "connections-compare-narrow", title: "Connections › Compare coverage at 800: the matrix scrolls sideways under its row names, N more → for the hidden columns", url: "?view=connections&compare=1", tree: CONNECTIONS, width: 800, height: 1500 },
  { id: "connections-options", title: "Connections, Options: Alpaca and Databento linked", url: "?view=connections&class=option", tree: CONNECTIONS },
  { id: "connections-futures", title: "Connections, Futures: nothing linked trades futures", url: "?view=connections&class=future", tree: CONNECTIONS },
  { id: "connections-ibkr", title: "Connections asked for IBKR on Futures, IBKR not linked: no page for it yet, the cards", url: "?view=connections&class=future&provider=ibkr", tree: CONNECTIONS },
  { id: "connections-agent", title: "Connections with the agent lens open", url: "?view=connections&agent=1", tree: CONNECTIONS },
  { id: "first", title: "A first run: the hero and Get started, a plain primary button", url: "", get tree() { return keylessFirst(); } },
  { id: "first-960", title: "The first run's hero at 960×640, whole and unscrolled", url: "", get tree() { return keylessFirst(); }, width: 960, height: 640 },
  { id: "first-600", title: "The first run's hero 600px wide: one column, the exchange beneath", url: "", get tree() { return keylessFirst(); }, width: 600 },
  { id: "first-390", title: "The first run's hero at phone width (390×844): one column, the exchange beneath", url: "", get tree() { return keylessFirst(); }, width: 390, height: 844 },
  {
    id: "first-board",
    title: "Get started pressed: the Agents step, Claude Code, Codex and Cursor found and ticked, none connected, Connect 3 apps over Not now, the sample desk beside",
    url: "",
    get tree() { return { ...keylessFirst(), agent: AGENT_APPS_FRESH }; },
    press: ["Get started"],
  },
  {
    id: "first-agent-connected",
    title: "Connect 3 apps pressed on the Agents step: each app Connected, the note that an open app picks Taji up in a new chat, Continue",
    url: "",
    get tree() { return { ...keylessFirst(), agent: AGENT_APPS_FRESH }; },
    answers: { "agent/connect": { status: 200, body: { ...AGENT_APPS_FRESH, platforms: AGENT_APPS_FRESH.platforms!.map((one) => ({ ...one, command: AGENT_APPS.bridge, registered: true, current: true })) } } },
    press: ["Get started", "Connect 3 apps"],
  },
  { id: "first-retry", title: "A locked first run whose welcome did not open: one line and Retry where it stands", url: "?view=first", get tree() { return lockedWelcome(); }, noView: true },
  {
    id: "link-unsealed",
    title: "The link sheet's first step on an unsealed vault past the first run: Seal your vault, no key field",
    url: "?form=alpaca-paper",
    get tree() { return keylessFirst(); },
    press: ["Continue"],
  },
  { id: "shell-undecided", title: "A first run's open while `desks` and `link` have yet to answer: the view undecided", url: "", get tree() { return firstRun(); }, stall: { "/^desks$/": Infinity, "/^link$/": Infinity } },
  {
    id: "shell-desks-refused",
    title: "The kernel refuses `desks` at the open: the frame says so where the desk would be",
    url: "",
    get tree() { return firstRun(); },
    unread: { desks: { status: 500, body: { error: "io", reason: "the desks file could not be read" } } },
  },
  {
    id: "shell-link-refused",
    title: "The kernel refuses `link` at the open: the view decides on the desk and the toolbar's account says it could not read them",
    url: "",
    get tree() { return firstRun(); },
    unread: { link: { status: 500, body: { error: "io", reason: "the vault could not be read" } } },
  },
  {
    id: "vault-seal",
    title: "The link sheet's seal: Seal with Touch ID and what the vault keeps, nothing sealed yet",
    url: "?view=connections&form=alpaca-paper",
    get tree() { return keylessFirst(); },
    press: ["Continue"],
  },
  {
    id: "vault-seal-saved",
    title: "The link sheet's seal, its backup password shown once: I saved it seals",
    url: "?view=connections&form=alpaca-paper",
    get tree() { return keylessFirst(); },
    press: ["Continue", "Seal with Touch ID"],
  },
  {
    id: "vault-seal-asking",
    title: "The link sheet's seal while Touch ID asks: the password still shown over Sealing…, the OS dialog's Cancel the way back",
    url: "?view=connections&form=alpaca-paper",
    get tree() { return keylessFirst(); },
    held: ["link/vault/mint"],
    press: ["Continue", "Seal with Touch ID", "I saved it"],
  },
  {
    id: "vault-seal-unavailable",
    title: "The link sheet's seal when Touch ID cannot answer now: why, over the password still shown, and I saved it again",
    url: "?view=connections&form=alpaca-paper",
    get tree() { return keylessFirst(); },
    answers: { "link/vault/mint": { status: 409, body: { error: "device_unavailable", reason: "device unavailable" } } },
    press: ["Continue", "Seal with Touch ID", "I saved it"],
  },
  {
    id: "vault-seal-nodevice",
    title: "The link sheet's seal where no device can seal: Seal vault, by the backup password alone",
    url: "?view=connections&form=alpaca-paper",
    get tree() { return keylessFirst({ kind: null, enrolled: false, bound: false }); },
    press: ["Continue"],
  },
  {
    id: "vault-seal-bound",
    title: "The link sheet's seal on a bound build: no unbound note",
    url: "?view=connections&form=alpaca-paper",
    get tree() { return keylessFirst({ kind: "touchid", enrolled: false, bound: true }); },
    press: ["Continue"],
  },
  { id: "first-linked", title: "The welcome's last line: Alpaca linked", url: "?view=first", get tree() { return linkedWelcome(); } },
  { id: "first-keyless", title: "The welcome's board with only SEC EDGAR and Yahoo on: the foot names them and Continue is there", url: "?view=first", get tree() { return keylessWelcome(); } },
  {
    id: "first-plugins-390",
    title: "The first run's Plugins step at phone width (390×844): the cards two by two, Quit Taji whole on one line",
    url: "?view=first",
    get tree() { return keylessWelcome(); },
    press: ["Not now", "Skip for now"],
    inside: [[".first-top .quit", ".first-top"], [".first-plug-art, .first-plug b, .first-plug-chip", ".first-plug-grid"], ['[data-eid="first.plugin.taji-gex"] .first-plug-art', '[data-eid="first.plugin.taji-gex"]']],
    width: 390,
    height: 844,
  },
  { id: "vault-locked", title: "The welcome on a locked vault: Unlock with Touch ID, the backup password, and the way out", url: "?view=first", get tree() { return lockedWelcome(); } },
  {
    id: "vault-locked-invalid",
    title: "The welcome's Touch ID that no longer opens the vault: the backup password, and why",
    url: "?view=first",
    get tree() { return lockedWelcome(); },
    answers: { "link/vault/unlock_device": { status: 409, body: { error: "device_invalid", reason: "device invalid" } } },
    press: ["Unlock with Touch ID"],
  },
  {
    id: "vault-wipe-confirm",
    title: "The welcome's Forget everything pressed: the Alert says what goes, Cancel focused",
    url: "?view=first",
    get tree() { return lockedWelcome(); },
    press: ["Forgot the password? Forget everything"],
  },
  {
    id: "vault",
    title: "The vault form on a locked vault with no Touch ID slot: the backup password",
    url: "?form=vault",
    get tree() { return { ...BASE, link: linkWith({ vault: { state: "locked", locks_at: null, ttl_hours: 12, device: NO_SLOT } }) }; },
  },
  {
    id: "vault-device",
    title: "The vault form on a locked vault: Unlock with Touch ID, the backup password below",
    url: "?form=vault",
    get tree() { return { ...BASE, link: linkWith({ vault: { state: "locked", locks_at: null, ttl_hours: 12, device: SLOT } }) }; },
  },
  {
    id: "vault-device-invalid",
    title: "Touch ID that no longer opens the vault: the backup password, and why",
    url: "?form=vault",
    get tree() { return { ...BASE, link: linkWith({ vault: { state: "locked", locks_at: null, ttl_hours: 12, device: SLOT } }) }; },
    answers: { "link/vault/unlock_device": { status: 409, body: { error: "device_invalid", reason: "device invalid" } } },
    press: ["Unlock with Touch ID"],
  },
  {
    id: "vault-settings",
    title: "The open vault: the 12-hour lock off, Touch ID turned on again, a new backup password",
    url: "?form=vault",
    get tree() { return { ...BASE, link: linkWith({ vault: { state: "unlocked", locks_at: null, ttl_hours: null, device: SLOT } }) }; },
  },
  {
    id: "vault-settings-current",
    title: "The open vault's Turn on again pressed: the current backup password asked under its row",
    url: "?form=vault",
    get tree() { return { ...BASE, link: linkWith({ vault: { state: "unlocked", locks_at: null, ttl_hours: null, device: SLOT } }) }; },
    press: ["Turn on again"],
  },
  {
    id: "vault-settings-wrong",
    title: "The open vault's Turn on again under a wrong backup password: the field refused as the unlock's is",
    url: "?form=vault",
    get tree() { return { ...BASE, link: linkWith({ vault: { state: "unlocked", locks_at: null, ttl_hours: null, device: SLOT } }) }; },
    answers: { "link/vault/enroll_device": { status: 409, body: { error: "wrong_password", reason: "wrong password" } } },
    press: ["Turn on again"],
    enter: { selector: '[data-eid="link.sheet.current"]', text: "not-the-password", key: "Enter" },
  },
  {
    id: "vault-rekey-current",
    title: "The open vault's New backup password pressed: the current one asked first",
    url: "?form=vault",
    get tree() { return { ...BASE, link: linkWith({ vault: { state: "unlocked", locks_at: null, ttl_hours: null, device: SLOT } }) }; },
    press: ["New backup password"],
  },
  {
    id: "vault-rekey-shown",
    title: "The open vault's new backup password shown once the current one is proven: nothing re-sealed until I saved it",
    url: "?form=vault",
    get tree() { return { ...BASE, link: linkWith({ vault: { state: "unlocked", locks_at: null, ttl_hours: null, device: SLOT } }) }; },
    press: ["New backup password"],
    enter: { selector: '[data-eid="link.sheet.current"]', text: "the-backup-password", key: "Enter" },
  },
  {
    id: "vault-rekey-wrong",
    title: "New backup password under a wrong current one: the field refused, no new password shown",
    url: "?form=vault",
    get tree() { return { ...BASE, link: linkWith({ vault: { state: "unlocked", locks_at: null, ttl_hours: null, device: SLOT } }) }; },
    answers: { "link/vault/prove": { status: 409, body: { error: "wrong_password", reason: "wrong password" } } },
    press: ["New backup password"],
    enter: { selector: '[data-eid="link.sheet.current"]', text: "not-the-password", key: "Enter" },
  },
  {
    id: "vault-rekey-reask",
    title: "The current password proven, then changed elsewhere before I saved it: the new password stays shown, the current one asked again",
    url: "?form=vault",
    get tree() { return { ...BASE, link: linkWith({ vault: { state: "unlocked", locks_at: null, ttl_hours: null, device: SLOT } }) }; },
    answers: { "link/vault/rekey": { status: 409, body: { error: "wrong_password", reason: "wrong password" } } },
    press: ["New backup password"],
    enter: { selector: '[data-eid="link.sheet.current"]', text: "the-backup-password", key: "Enter" },
    after: ["I saved it"],
  },
  {
    id: "vault-clock",
    title: "Eight minutes before the vault locks: the toolbar's line",
    url: "?view=desk",
    get tree() { return lockingSoon(); },
    book: PAPER,
    width: 1440,
  },
  {
    id: "vault-locked-desk",
    title: "The vault locked on the desk, its sheet closed: the toolbar's lock opens the unlock",
    url: "?view=desk",
    get tree() { return waitingDesk("paper", (row) => (row.brokerage === "sim" ? row : locked(row)), { state: "locked", locks_at: null, ttl_hours: 12, device: SLOT }); },
    book: PAPER,
    width: 1440,
    press: ["Close"],
  },
  {
    id: "vault-locked-phone",
    title: "The vault locked, its sheet closed, on the phone's More: its unlock row",
    url: "?view=desk",
    get tree() { return waitingDesk("paper", (row) => (row.brokerage === "sim" ? row : locked(row)), { state: "locked", locks_at: null, ttl_hours: 12, device: SLOT }); },
    book: PAPER,
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
    press: ["Close", "Not now", "More"],
  },
  {
    id: "vault-clock-1280",
    title: "Eight minutes before the vault locks, at 1280: the toolbar's line beside everything else",
    url: "?view=desk",
    get tree() { return lockingSoon(); },
    book: PAPER,
  },
  { id: "alpaca-paper", title: "The Alpaca paper form", url: "?form=alpaca-paper", tree: BASE },
  { id: "databento", title: "The Databento form", url: "?form=databento", tree: BASE },
  {
    id: "link-written-hosts",
    title: "A written source's key form: Taji's line naming the two hosts its key is sent to, above the agent's brief",
    url: "?form=acme-rates",
    get tree() { return { ...BASE, "link/forms": { forms: [...linkForms.forms, WRITTEN_FORM] } }; },
  },
  {
    id: "link-fred",
    title: "The FRED form over an open vault: the key, where to get one, the attribution",
    url: "?form=fred",
    get tree() { return { ...BASE, flows: keyedFlow("fred") }; },
    press: ["Continue"],
  },
  {
    id: "link-fred-vault",
    title: "The FRED form over a locked vault: the rail stands on Open your vault, the key's step after it",
    url: "?form=fred",
    get tree() { return { ...BASE, link: linkWith({ vault: { state: "locked", locks_at: null, ttl_hours: 12, device: NO_SLOT } }), flows: keyedFlow("fred", true) }; },
  },
  {
    id: "link-fred-rejected",
    title: "FRED refused the key on Step 3 of 3: the well leads with the alert mark and Taji's sentence, then FRED said: its own words; the key field marked invalid and focused",
    url: "?form=fred",
    get tree() { return {
      ...BASE,
      flows: formFlow(
        "fred",
        {
          at: stands("type", {
            word: "rejected",
            say: "FRED refused the key. Check it and paste it again.",
            detail: "Bad Request. The value for variable api_key is not a 32 character alpha-numeric lower-case string.",
          }),
        },
        2,
      ),
    }; },
  },
  {
    id: "link-alpaca",
    title: "The Alpaca paper brief with Ask Agent: Paper or live first, Paper picked, its risk under it, why, what it reads, never, and the three steps by title, Yours after Open your Alpaca account",
    url: "?form=alpaca-paper",
    get tree() { return { ...BASE, flows: alpacaFlow(0), "agent/adapters": AGENT_ON }; },
  },
  {
    id: "link-alpaca-live",
    title: "The Alpaca live brief: Paper or live on Live, Paper · linked, and the real-money risk under it",
    url: "?form=alpaca-live",
    get tree() { return {
      ...BASE,
      link: linkWith({ venues: { alpaca: { ...root.link.venues.alpaca, sealed: { paper: true, live: false } } } }),
      flows: formFlow("alpaca-live", {}, 0),
    }; },
  },
  {
    id: "link-alpaca-live-confirm",
    title: "Alpaca live on its key step: the orange pane, its three facts, the keys and the tick inside it, Stay on paper and Turn on live trading pinned at the sheet's foot",
    url: "?form=alpaca-live",
    get tree() { return {
      ...BASE,
      link: linkWith({ venues: { alpaca: { ...root.link.venues.alpaca, sealed: { paper: true, live: false } } } }),
      flows: formFlow("alpaca-live", { at: stands(typeStep("alpaca-live").id) }, 2),
    }; },
  },
  {
    id: "link-tradestation-live",
    title: "The TradeStation live brief: Paper or live on Live, and the real-money risk under it",
    url: "?form=tradestation-live",
    get tree() { return { ...BASE, flows: formFlow("tradestation-live", {}, 0) }; },
  },
  {
    id: "link-schwab-brief",
    title: "The Schwab brief: Paper or live row with Schwab's real-money risk and no control",
    url: "?form=schwab",
    get tree() { return { ...BASE, flows: schwabFlow(0) }; },
  },
  {
    id: "link-alpaca-keys",
    title: "The account opened: the sheet stands on Generate your key pair, Open app.alpaca.markets and Next, the first step done",
    url: "?form=alpaca-paper",
    get tree() { return { ...BASE, flows: alpacaFlow(1, { at: stands("keys") }), "agent/adapters": AGENT_ON }; },
    answers: OPENED,
  },
  {
    id: "link-alpaca-invalid",
    title: "Alpaca refused the pair: the sheet stands on Paste the paper key pair with Alpaca's sentence, the first two steps done",
    url: "?form=alpaca-paper",
    get tree() { return { ...BASE, flows: alpacaFlow(2, { at: stands("type", { word: "invalid_key", say: "Alpaca refused this key. Check it and paste it again." }) }), "agent/adapters": AGENT_ON }; },
  },
  {
    id: "link-massive-linked",
    title: "A Massive key linked on a plan without options: the last screen, Massive is linked, then what the plan serves, delays and lacks, Done prominent",
    url: "?form=massive",
    get tree() { return { ...BASE, flows: massiveFlow(3, { done: true, at: stands("type"), can: { equity: "realtime", index: "realtime", future: "history", crypto: "delayed", option: "refused", future_option: "refused" } }) }; },
    answers: { "link/data/link": { status: 200, body: { node: "link" } } },
    enter: { selector: '[data-eid="link.sheet.key"]', text: "mock-massive-api-key" },
    after: ["Link"],
  },
  {
    id: "link-robinhood-none",
    title: "A Robinhood login with no Agentic account: the sheet stands on Open an Agentic account with the kernel's sentence",
    url: "?form=robinhood-agentic",
    get tree() { return { ...BASE, flows: robinhoodAgenticFlow({ at: stands("account", { word: "no_agentic", say: says("robinhood-agentic", "no_agentic") }) }) }; },
    answers: OPENED,
  },
  {
    id: "link-ibkr-login",
    title: "No IB Gateway running: the sheet stands on Log in to IB Gateway with the kernel's sentence and Check again, four steps done",
    url: "?form=ibkr-paper",
    get tree() { return { ...BASE, flows: ibkrFlow(4, { at: stands("login", { word: "not_running", say: says("ibkr-paper", "not_running") }) }) }; },
  },
  {
    id: "link-steps-open",
    title: "The progress row opened on IBKR's Log in to IB Gateway: Step 5 of 6 and the six steps a line each, Yours after the user's own",
    url: "?form=ibkr-paper",
    get tree() { return { ...BASE, flows: ibkrFlow(4, { at: stands("login"), prompt: handPrompt("IBKR", "ibkr-paper") }), "agent/adapters": AGENT_ON }; },
    press: ["Step 5 of 6"],
  },
  {
    id: "link-alpaca-opened",
    title: "Open app.alpaca.markets pressed on Generate your key pair: Next is the prominent act now, Open a secondary",
    url: "?form=alpaca-paper",
    get tree() { return { ...BASE, flows: alpacaFlow(1, { at: stands("keys") }), "agent/adapters": AGENT_ON }; },
    answers: OPENED,
    after: ["Open app.alpaca.markets"],
  },
  {
    id: "link-tradovate-held",
    title: "Tradovate asked for a captcha: the sheet stands on Type your login and API key with its sentence and Try again after an hour from the attempt",
    url: "?form=tradovate-demo",
    get tree() { return {
      ...BASE,
      flows: tradovateFlow(3, {
        at: stands("type", {
          word: "captcha",
          say: says("tradovate-demo", "captcha"),
          until_utc: NOW + 3600,
        }),
      }),
    }; },
  },
  {
    id: "link-discord",
    title: "The Discord brief: why, what it reads, never, and the four steps by title",
    url: "?form=discord",
    get tree() { return { ...BASE, ...CHANNELS, flows: discordFlow(0) }; },
  },
  {
    id: "link-discord-needs-you",
    title: "Discord handed with needs_you on a do step: the strip reads Waiting on you and Show chat",
    url: "?form=discord",
    get tree() { return { ...BASE, ...CHANNELS, flows: discordFlow(0, { hand: { session: "s1", agent: "claude", name: "Claude Code", state: "needs_you", why: null, last: null, flow: "discord" } }) }; },
  },
  {
    id: "link-discord-app",
    title: "Past the brief: the sheet stands on Make your bot, Open discord.com and Next",
    url: "?form=discord",
    get tree() { return { ...BASE, ...CHANNELS, flows: discordFlow(0) }; },
    answers: OPENED,
    press: ["Continue"],
  },
  {
    id: "link-discord-carried",
    title: "The agent carried the bot token: in its input's place, its label, who filled it and Discard; Link live",
    url: "?form=discord",
    get tree() { return { ...BASE, ...CHANNELS, flows: DISCORD_CARRIED }; },
  },
  {
    id: "link-discord-cleared",
    title: "The carried token discarded: the input back and focused, Bot token cleared said",
    url: "?form=discord",
    get tree() { return { ...BASE, ...CHANNELS, flows: DISCORD_CARRIED }; },
    answers: { "flow/secret": { status: 200, body: { carried: [] } } },
    after: ["Discard Bot token"],
  },
  {
    id: "link-discord-invalid",
    title: "Discord refused the token: the sheet stands on Paste the bot token with Discord's sentence",
    url: "?form=discord",
    get tree() { return { ...BASE, ...CHANNELS, flows: discordFlow(2, { at: stands("type", { word: "invalid_key", say: DISCORD_INVALID }) }) }; },
  },
  {
    id: "link-discord-pair",
    title: "This sheet's post answered a code: Send the code with the code alone, the step's sentence above it",
    url: "?form=discord",
    get tree() { return { ...BASE, ...CHANNELS, ...DISCORD_PAIRING }; },
    answers: { "channels/link": { status: 200, body: { channel: "discord", pair: "kqtznpbm" } } },
    after: ["Show a new code"],
  },
  {
    id: "link-discord-pair-again",
    title: "Reopened on a pairing row: Send the code with its sentence and Show a new code",
    url: "?form=discord",
    get tree() { return { ...BASE, ...CHANNELS, ...DISCORD_PAIRING }; },
  },
  {
    id: "link-discord-carried-narrow",
    title: "The carried token at 520 px: docked to the foot, the acts stacked",
    url: "?form=discord",
    get tree() { return { ...BASE, ...CHANNELS, flows: DISCORD_CARRIED }; },
    width: 520,
  },
  {
    id: "link-discord-agent",
    title: "Claude Code alone installed: the brief under the row's sentence, Claude Code's mark and name, then Ask; no Your agent never sees them",
    url: "?form=discord",
    get tree() { return { ...BASE, ...CHANNELS, flows: DISCORD_AGENT_FLOW, "agent/adapters": AGENT_ON }; },
  },
  {
    id: "link-discord-agent-codex",
    title: "Codex is the last-used agent and Claude Code is not installed: Codex's mark and name, then Ask",
    url: "?form=discord",
    get tree() { return { ...BASE, ...CHANNELS, flows: DISCORD_AGENT_FLOW, "agent/adapters": AGENT_CODEX }; },
  },
  {
    id: "link-discord-agent-pick",
    title: "Four agents installed, Codex last used: the Agent dropdown starts on Codex, then Ask",
    url: "?form=discord",
    get tree() { return { ...BASE, ...CHANNELS, flows: DISCORD_AGENT_FLOW, "agent/adapters": AGENT_MANY }; },
  },
  {
    id: "link-discord-agent-app",
    title: "Past the brief with an agent installed: the row above Make your bot",
    url: "?form=discord",
    get tree() { return { ...BASE, ...CHANNELS, flows: DISCORD_AGENT_FLOW, "agent/adapters": AGENT_ON }; },
    answers: OPENED,
    press: ["Continue"],
  },
  {
    id: "link-discord-agent-narrow",
    title: "The same at 520 px: docked to the foot, the acts stacked",
    url: "?form=discord",
    get tree() { return { ...BASE, ...CHANNELS, flows: DISCORD_AGENT_FLOW, "agent/adapters": AGENT_ON }; },
    answers: OPENED,
    press: ["Continue"],
    width: 520,
  },
  {
    id: "link-discord-agent-asked",
    title: "Handed to Claude Code on Make your bot: the step's title, then the strip: Working, Browsing, Take over and Stop; no step acts",
    url: "?form=discord",
    get tree() { return { ...BASE, ...CHANNELS, flows: discordFlow(0, { prompt: handPrompt("Discord", "discord"), at: stands("app"), hand: discordHand({}) }), "agent/adapters": AGENT_ON }; },
  },
  {
    id: "link-discord-agent-stopped",
    title: "Claude Code stopped on Make your bot: Stopped, its last act, Show chat and Take over; no Stop",
    url: "?form=discord",
    get tree() { return { ...BASE, ...CHANNELS, flows: discordFlow(0, { prompt: handPrompt("Discord", "discord"), at: stands("app"), hand: discordHand({ state: "stopped" }) }), "agent/adapters": AGENT_ON }; },
  },
  {
    id: "link-discord-agent-failed",
    title: "Claude Code failed on Add the bot to your server: Failed, the error's sentence whole, Show chat and Take over",
    url: "?form=discord",
    get tree() { return {
      ...BASE,
      ...CHANNELS,
      flows: discordFlow(1, {
        prompt: handPrompt("Discord", "discord"),
        at: stands("install"),
        hand: discordHand({ state: "failed", why: "The browser tool lost its connection to the Discord Developer Portal." }),
      }),
      "agent/adapters": AGENT_ON,
    }; },
  },
  {
    id: "link-discord-agent-refused",
    title: "Ask pressed, 409 no_desk: the refusal's reason in the row",
    url: "?form=discord",
    get tree() { return { ...BASE, ...CHANNELS, flows: DISCORD_AGENT_FLOW, "agent/adapters": AGENT_ON }; },
    answers: { ...OPENED, "flow/hand": { status: 409, body: { error: "no_desk", reason: "Open a Desk first." } } },
    press: ["Continue"],
    after: ["Ask"],
  },
  {
    id: "link-discord-code",
    title: "Discord linked: the pairing code alone",
    url: "?form=discord",
    get tree() { return { ...BASE, ...CHANNELS, channels: channels({ discord: { state: "pairing" } }), flows: keyedFlow("discord") }; },
    answers: { "channels/link": { status: 200, body: { channel: "discord", pair: "kqtznpbm" } } },
    press: ["Continue"],
    enter: { selector: '[data-eid="link.sheet.token"]', text: "MTIzNDU2Nzg5MDEyMzQ1Njc4.GxYzAb.mock-bot-token" },
    after: ["Link"],
  },
  {
    id: "link-discord-paired",
    title: "The same once the code was sent and the channels read linked: Discord is linked, then the flow's `after`",
    url: "?form=discord",
    get tree() { return { ...BASE, ...CHANNELS, channels: channels({ discord: { state: "linked" } }), flows: keyedFlow("discord", false, null, { done: true, after: AFTER.discord }) }; },
    answers: { "channels/link": { status: 200, body: { channel: "discord", pair: "kqtznpbm" } } },
    enter: { selector: '[data-eid="link.sheet.token"]', text: "MTIzNDU2Nzg5MDEyMzQ1Njc4.GxYzAb.mock-bot-token" },
    after: ["Link"],
  },
  {
    id: "link-webhook-refused",
    title: "The webhook form over a URL the arm refused: its sentence under the field",
    url: "?form=webhook",
    get tree() { return { ...BASE, ...CHANNELS, flows: webhookFlow(1, { at: stands("type") }) }; },
    answers: { "channels/link": { status: 502, body: { error: "channel", reason: "url must be https" } } },
    enter: { selector: '[data-eid="link.sheet.url"]', text: "http://alerts.example.com/hook" },
    after: ["Link"],
  },
  {
    id: "link-imessage",
    title: "The iMessage brief: why, what it reads, never, and the three steps by title",
    url: "?form=imessage",
    get tree() { return { ...BASE, ...CHANNELS, flows: imessageFlow(0) }; },
  },
  {
    id: "link-imessage-access",
    title: "Link pressed without Full Disk Access: the sheet stands on Let Taji read Messages, macOS's sentence and Open System Settings",
    url: "?form=imessage",
    get tree() { return { ...BASE, ...CHANNELS, flows: imessageFlow(0, { at: imessageAt("access", "access") }) }; },
    answers: { ...OPENED, "channels/link": { status: 502, body: { error: "channel", reason: IMESSAGE_SAYS.access } } },
    after: ["Check again"],
  },
  {
    id: "link-imessage-chat",
    title: "Full Disk Access given, no chat with yourself: the sheet stands on Text yourself once, Open Messages and Check again",
    url: "?form=imessage",
    get tree() { return { ...BASE, ...CHANNELS, flows: imessageFlow(1, { at: imessageAt("chat", "no_chat") }) }; },
    answers: OPENED,
  },
  {
    id: "link-imessage-sending",
    title: "The hello being sent: the sheet stands on Let Taji send from Messages, Checking, the first two steps done",
    url: "?form=imessage",
    get tree() { return { ...BASE, ...CHANNELS, flows: imessageFlow(2, { at: stands("send") }) }; },
    answers: OPENED,
    held: ["channels/link"],
    after: ["Link"],
  },
  {
    id: "link-imessage-denied",
    title: "Don't Allow chosen at macOS's prompt: the sheet stands on Let Taji send from Messages with macOS's sentence and Check again",
    url: "?form=imessage",
    get tree() { return { ...BASE, ...CHANNELS, flows: imessageFlow(2, { at: imessageAt("send", "automation") }) }; },
    answers: OPENED,
  },
  {
    id: "link-imessage-linked",
    title: "The hello arrived: iMessage is linked, then the flow's `after`, all three steps done",
    url: "?form=imessage",
    get tree() { return { ...BASE, ...CHANNELS, channels: channels({ imessage: { state: "linked" } }), flows: imessageFlow(3, { done: true, after: AFTER.imessage }) }; },
    answers: { "channels/link": { status: 200, body: { channel: "imessage" } } },
    after: ["Link"],
  },
  {
    id: "link-imessage-broken",
    title: "A linked iMessage whose send failed later: the sheet opens on Let Taji send from Messages with macOS's sentence and Check again",
    url: "?form=imessage",
    get tree() { return {
      ...BASE,
      ...CHANNELS,
      channels: channels({ imessage: { state: "linked", error: IMESSAGE_SAYS.automation } }),
      flows: imessageFlow(2, { done: true, at: imessageAt("send", "automation") }),
    }; },
    answers: OPENED,
  },
  {
    id: "link-steps-narrow",
    title: "The chat step at 520 px: docked to the foot, the acts stacked",
    url: "?form=imessage",
    get tree() { return { ...BASE, ...CHANNELS, flows: imessageFlow(1, { at: imessageAt("chat", "no_chat") }) }; },
    answers: OPENED,
    width: 520,
  },
  {
    id: "link-steps-plain",
    title: "FRED with two plain steps before its key: the rail, Next past each, then the key field",
    url: "?form=fred",
    get tree() { return { ...BASE, flows: PLAIN_FLOW }; },
    answers: OPENED,
    press: ["Continue"],
    after: ["Next", "Next"],
  },
  { id: "link-remote", title: "The Remote Control brief: why, what Taji reads, what you'll need, the four steps, no vault line, the agent row", url: "?form=tailscale", get tree() { return { ...BASE, ...CHANNELS, ...remoteTree(), "agent/adapters": AGENT_ON, flows: remoteFlow(0) }; } },
  {
    id: "link-remote-account",
    title: "Begin pressed, the link waiting: Sign in to Tailscale, its Sign in the arm's address and prominent, the act Waiting for you",
    url: "?form=tailscale",
    get tree() { return { ...BASE, ...CHANNELS, ...remoteTree({ state: "linking", open: TS_AUTH }), "agent/adapters": AGENT_ON, flows: remoteFlow(0, { at: stands("account") }, true) }; },
    held: ["remote/link"],
    after: ["Begin"],
  },
  {
    id: "link-remote-public",
    title: "Signed in, the link moved on by itself: Allow your phone in, Open login.tailscale.com (the arm's consent), no Next",
    url: "?form=tailscale",
    get tree() { return { ...BASE, ...CHANNELS, ...remoteTree({ state: "linking", open: TS_FUNNEL }), "agent/adapters": AGENT_ON, flows: remoteFlow(1, { at: stands("public") }) }; },
    held: ["remote/link"],
    after: ["Begin"],
  },
  {
    id: "link-remote-resolving",
    title: "Funnel on, step 3 of 4: Get your address ready, no Open, no clock, the act Linking…",
    url: "?form=tailscale",
    get tree() { return { ...BASE, ...CHANNELS, ...remoteTree({ state: "linking" }), "agent/adapters": AGENT_ON, flows: remoteFlow(2, { at: stands("address") }) }; },
    held: ["remote/link"],
    after: ["Begin"],
  },
  {
    id: "link-remote-unanswered",
    title: "The address not answering: Get your address ready with the arm's sentence and Check again",
    url: "?form=tailscale",
    get tree() { return { ...BASE, ...CHANNELS, ...remoteTree({ state: "linking" }), "agent/adapters": AGENT_ON, flows: remoteFlow(2, { at: stands("address", { word: "unanswered", say: says("tailscale", "unanswered") }) }) }; },
  },
  {
    id: "link-remote-not-allowed",
    title: "The tailnet's admin has not allowed Funnel: Allow your phone in with the arm's sentence and Check again",
    url: "?form=tailscale",
    get tree() { return { ...BASE, ...CHANNELS, ...remoteTree({ state: "linking", open: TS_FUNNEL }), "agent/adapters": AGENT_ON, flows: remoteFlow(1, { at: stands("public", { word: "not_allowed", say: says("tailscale", "not_allowed") }) }) }; },
  },
  {
    id: "link-remote-unapproved",
    title: "The tailnet's admin has not approved the device: Sign in to Tailscale with the arm's sentence and Check again",
    url: "?form=tailscale",
    get tree() { return { ...BASE, ...CHANNELS, ...remoteTree({ state: "linking" }), "agent/adapters": AGENT_ON, flows: remoteFlow(0, { at: stands("account", { word: "unapproved", say: says("tailscale", "unapproved") }) }) }; },
  },
  {
    id: "link-remote-stopped",
    title: "Tailscale stopped on this device: Sign in to Tailscale with the arm's sentence and Check again",
    url: "?form=tailscale",
    get tree() { return { ...BASE, ...CHANNELS, ...remoteTree({ state: "linking" }), "agent/adapters": AGENT_ON, flows: remoteFlow(0, { at: stands("account", { word: "stopped", say: says("tailscale", "stopped") }) }) }; },
  },
  {
    id: "link-remote-agent",
    title: "Claude Code on Allow your phone in, waiting on you: the strip reads Needs you, Allow your phone in",
    url: "?form=tailscale",
    get tree() { return {
      ...BASE,
      ...CHANNELS,
      ...remoteTree({ state: "linking", open: TS_FUNNEL }),
      "agent/adapters": AGENT_ON,
      flows: remoteFlow(1, { at: stands("public"), hand: { session: "s1", agent: "claude", name: "Claude Code", state: "needs_you", why: "Allow your phone in", last: null, flow: "tailscale" } }),
    }; },
    held: ["remote/link"],
    after: ["Begin"],
  },
  {
    id: "link-remote-pair",
    title: "Pair your phone: the QR to the pair address, the code in mono under it",
    url: "?form=tailscale",
    get tree() { return { ...BASE, ...CHANNELS, ...remoteTree({ ...TS_ON, devices: [] }), "agent/adapters": AGENT_ON, flows: remoteFlow(3, { at: stands("pair") }) }; },
    answers: TS_LINKED,
    after: ["Show a new code"],
  },
  {
    id: "link-remote-paired",
    title: "The phone paired: iPhone is paired., then the Home Screen line and Turn off key expiry",
    url: "?form=tailscale",
    get tree() { return { ...BASE, ...CHANNELS, ...remoteTree(TS_ON), flows: remoteFlow(4, { done: true }) }; },
    answers: TS_LINKED,
    after: ["Show a new code"],
  },
  {
    id: "link-remote-signed-out",
    title: "Tailscale signed Taji out: a done flow standing on Sign in to Tailscale with the arm's sentence and Check again",
    url: "?form=tailscale",
    get tree() { return {
      ...BASE,
      ...CHANNELS,
      ...remoteTree({ ...TS_ON, state: "off", error: SIGNED_OUT }),
      flows: remoteFlow(0, { done: true, at: stands("account", { word: "signed_out", say: says("tailscale", "signed_out") }) }),
    }; },
  },
  { id: "phone-pair", title: "The phone from the QR: the padlocked host, Pair this phone with Taji?, its one line, the Name field filled iPhone, Pair", url: "", get tree() { return {}; }, width: 390, height: 844, touch: true, phone: { pair: "hjkmnpqr" } },
  {
    id: "phone-pair-typed",
    title: "The typed code's page (/app/pair): the Code field first under its line, then Name and Pair",
    url: "",
    get tree() { return {}; },
    width: 390,
    height: 844,
    touch: true,
    phone: { path: "/app/pair" },
  },
  {
    id: "phone-pair-wrong",
    title: "A typed code the kernel refused (401 code): the Code field ringed bad, That code doesn't match under it",
    url: "",
    get tree() { return {}; },
    width: 390,
    height: 844,
    touch: true,
    phone: { path: "/app/pair" },
    answers: { "remote/pair/options": { status: 401, body: { error: "code", reason: "That code doesn't match." } } },
    type: { selector: '[data-eid="phone.pair.code"]', text: "hjkmnpqx" },
    press: ["Pair"],
  },
  {
    id: "phone-pair-no-code",
    title: "A QR whose code is no longer live: the phone's Unlock",
    url: "",
    get tree() { return {}; },
    width: 390,
    height: 844,
    touch: true,
    phone: { pair: "hjkmnpqr" },
    answers: { "remote/pair/options": { status: 404, body: { error: "no_code" } } },
  },
  {
    id: "phone-pair-cancelled",
    title: "Passkey dismissed (the passkey sheet ends in NotAllowedError): The passkey didn't finish. Try again. above Pair",
    url: "",
    get tree() { return {}; },
    width: 390,
    height: 844,
    touch: true,
    phone: { pair: "hjkmnpqr" },
    // Headless Chrome leaves create() pending, so the ending arrives as the word `passkey.ts` gives a dismissed sheet.
    answers: { "remote/pair/options": { status: 400, body: { error: "cancelled" } } },
    press: ["Pair"],
  },
  {
    id: "phone-pair-old-ios",
    title: "A browser below the passkey floor: Update your phone to pair and the versions in place of the fields and Pair",
    url: "",
    get tree() { return {}; },
    width: 390,
    height: 844,
    touch: true,
    phone: { pair: "hjkmnpqr", old: true },
  },
  { id: "phone-unlock", title: "A returning phone: the host, Taji, Unlock", url: "", get tree() { return {}; }, width: 390, height: 844, touch: true, phone: {} },
  {
    id: "phone-step-up",
    title: "Place order on the phone past five minutes of its last unlock (401 passkey): Confirm it's you over the desk, Cancel and Continue",
    url: "?view=desk",
    get tree() { return { ...approvalsScene(), "agent/adapters": AGENT_ON }; },
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
    answers: { [`approvals/${APPROVED}/approve`]: STEP_UP },
    press: ["Not now", "Needs you · 2", "Place order"],
  },
  {
    id: "phone-step-up-cancelled",
    title: "Passkey dismissed on the step-up after Place order: The passkey didn't finish. Try again. under the line, the dialog still open",
    url: "?view=desk",
    get tree() { return { ...approvalsScene(), "agent/adapters": AGENT_ON }; },
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
    // Headless Chrome leaves get() pending, so the ending arrives as the word `passkey.ts` gives a dismissed sheet.
    answers: { [`approvals/${APPROVED}/approve`]: STEP_UP, "remote/challenge": { status: 400, body: { error: "cancelled" } } },
    press: ["Not now", "Needs you · 2", "Place order", "Continue"],
  },
  {
    id: "phone-home-hint",
    title: "The app in Safari on the phone: once, Add Taji to your Home Screen over its foot, the iOS line and Not now",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
  },
  { id: "phone-offline", title: "The kernel does not answer: Can't reach Taji, the line, Try again", url: "", get tree() { return {}; }, width: 390, height: 844, touch: true, phone: { offline: true } },
  {
    id: "phone-link-key",
    title: "A typed-key form on the phone: Alpaca paper's sheet docked to the foot, drawn by the page, its two key fields and Link paper",
    url: "?form=alpaca-paper",
    get tree() { return { ...BASE, flows: alpacaFlow(2, { at: stands("type") }), "agent/adapters": AGENT_ON }; },
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
  },
  {
    id: "phone-hand-off",
    title: "Handing a link flow to the agent on the phone: Ask yields the sheet and brings the floating Agent chat forward",
    url: "?form=alpaca-paper",
    get tree() { return {
      ...BASE,
      flows: alpacaFlow(2, { at: stands("type") }),
      "agent/adapters": AGENT_ON,
      [`agent/chats/${DESK}`]: [{ session: "01a1d1b3-aa55-76d7-a9a4-0000000000h1", agent: "claude", title: "Link Alpaca paper", at: new Date((NOW - 10) * 1000).toISOString(), pinned: false }],
    }; },
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
    answers: { "flow/hand": { status: 200, body: { opened: true, session: "01a1d1b3-aa55-76d7-a9a4-0000000000h1" } } },
    chats: {
      [DESK]: {
        session: "01a1d1b3-aa55-76d7-a9a4-0000000000h1",
        frames: [
          ["prompt", { text: "Help me link Alpaca paper.", mentions: [], images: [] }],
          ["update", { update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "I see Alpaca paper is on the key pair step. Open your Alpaca dashboard, generate a paper key pair, and paste the key and secret when ready." } } }],
          ["done", { stopReason: "end_turn" }],
        ],
      },
    },
    press: ["Ask"],
  },
  {
    id: "phone-link-finish",
    title: "Schwab's form on the phone: Finish on your device, its one line, Done",
    url: "?form=schwab",
    get tree() { return { ...BASE, flows: schwabFlow(0) }; },
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
  },
  {
    id: "phone-link-finish-pair",
    title: "Pair a phone, pressed on a phone: Finish on your device, pairing is at the device, Done",
    url: "?form=tailscale",
    get tree() { return { ...BASE, ...CHANNELS, ...remoteTree(), "agent/adapters": AGENT_ON, flows: remoteFlow(0) }; },
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
  },
  {
    id: "phone-vault-unlock",
    title: "A locked vault with a Touch ID slot, on the phone: the backup password's field and Unlock, no Touch ID act",
    url: "?form=vault",
    get tree() { return { ...BASE, link: linkWith({ vault: { state: "locked", locks_at: null, ttl_hours: 12, device: SLOT } }) }; },
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
  },
  {
    id: "phone-vault-mint",
    title: "An unsealed vault on the phone: Seal vault, then the backup password shown once, no Touch ID choice",
    url: "?form=vault",
    get tree() { return { ...BASE, link: linkWith({ vault: { state: "unsealed", locks_at: null, ttl_hours: 12, device: SLOT } }) }; },
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
    press: ["Seal vault"],
  },
  {
    id: "phone-vault-page",
    title: "The vault's page on the phone: the 12-hour lock and New backup password, no Touch ID row",
    url: "?view=settings&vault=1",
    get tree() { return { ...CONNECTIONS, link: linked({ vault: { state: "unlocked", locks_at: NOW + 8 * 60 * 60, ttl_hours: 12, device: SLOT } }) }; },
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
    // The Home Screen card, shown once per phone, goes first.
    press: ["Not now"],
  },
  {
    id: "phone-plugins-install",
    title: "A plugin's consent on the phone: its lines and Install, drawn by the page",
    url: "?form=plugins",
    get tree() { return { ...BASE, plugins: PLUGIN_ROWS, "plugins/index": OFFERS }; },
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
    press: ["Install…"],
    click: { at: "pre.in-text" },
    key: ["End", "Tab", "Tab"],
  },
  {
    id: "phone-link-step-up",
    title: "A key posted more than five minutes after unlock (401 passkey): Confirm it's you over the sheet, Cancel and Continue, the sheet under it still Linking",
    url: "?form=alpaca-paper",
    get tree() { return { ...BASE, flows: alpacaFlow(2, { at: stands("type") }), "agent/adapters": AGENT_ON }; },
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
    answers: { "link/venue/link": STEP_UP },
    type: { selector: '[data-eid="link.sheet.key"]', text: "PKTEST" },
    enter: { selector: '[data-eid="link.sheet.secret"]', text: "shh-secret-value", key: "Enter" },
  },
  // The phone's frame (`src/shell/Phone.tsx`), each a state of `ui/mock/phone/skeleton.html`.
  { id: "phone-desk", title: "The phone on Desk: AAPL over its price and Opening range · Layout 1 in the header, Chart in the strip, the chart alone, the bar with the orb at rest", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, width: 390, height: 844, touch: true, phone: { booted: true }, press: ["Not now"] },
  { id: "phone-desk-375", title: "phone-desk on a 375x667 phone", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, width: 375, height: 667, touch: true, phone: { booted: true }, press: ["Not now"] },
  {
    id: "phone-strip",
    title: "Three panes named in the strip, Ladder tapped: the ladder in front and marked, the layout's focus still the chart",
    url: "?view=desk",
    get tree() { return panesScene(); },
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
    press: ["Not now"],
    click: { at: '[data-eid="ph.strip.2"]' },
  },
  { id: "phone-positions", title: "Positions on the bar: the book chip (Paper, the account, its glance), then the pane at Everything on Positions, AAPL long on two lines with its ⋯", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, width: 390, height: 844, touch: true, phone: { booted: true }, press: ["Not now", "Positions"] },
  { id: "phone-positions-orders", title: "Positions on its Orders tab: the AAPL sell stop working, side, size and symbol over its type and status", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, settings: tradingOpen("orders"), width: 390, height: 844, touch: true, phone: { booted: true }, press: ["Not now", "Positions"] },
  { id: "phone-positions-menu", title: "AAPL's ⋯ on Positions: the sheet hugging its menu, Close position, Reverse position, Create new order…, Trading settings…", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, width: 390, height: 844, touch: true, phone: { booted: true }, press: ["Not now", "Positions", "AAPL actions"] },
  { id: "phone-positions-chip", title: "The book chip tapped on Positions: both stages' accounts, each row on two lines, each stage's own Total", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, width: 390, height: 844, touch: true, phone: { booted: true }, press: ["Not now", "Positions"], click: { at: '[data-eid="toolbar.book"]' } },
  { id: "phone-positions-375", title: "phone-positions on a 375x667 phone", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, width: 375, height: 667, touch: true, phone: { booted: true }, press: ["Not now", "Positions"] },
  { id: "phone-chats", title: "Chats on the bar: New chat, then each desk's chats under its name, a title over its last line", url: "?view=desk", ...threadScene(), width: 390, height: 844, touch: true, phone: { booted: true }, settings: { ...threadScene().settings, "taji.agent": "" }, press: ["Not now", "Chats"] },
  { id: "phone-more", title: "More on the bar: Accounts, Connections, Plugins, Settings, Remote Control", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, width: 390, height: 844, touch: true, phone: { booted: true }, press: ["Not now", "More"] },
  { id: "phone-needs", title: "Two approvals pending: Needs you · 2 on the chip over the orb, its badge 2, no card over the chart", url: "?view=desk", get tree() { return { ...approvalsScene(), "agent/adapters": AGENT_ON }; }, width: 390, height: 844, touch: true, phone: { booted: true }, press: ["Not now"] },
  {
    id: "phone-needs-open",
    title: "Two approvals pending, the orb tapped: the conversation sheet at half, its docked approval card with Approve and Decline in view above the agent chooser",
    url: "?view=desk",
    get tree() { return { ...approvalsScene(), "agent/adapters": AGENT_MANY.map((agent) => ({ ...agent, last: false })) }; },
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
    press: ["Not now"],
    click: { at: '[data-eid="ph.orb"]' },
  },
  {
    id: "phone-working",
    title: "The agent working: Working: Reading AAPL bars on the chip, no badge",
    url: "?view=desk",
    get tree() { return { ...deskScene("paper", 0), "agent/adapters": AGENT_ON }; },
    book: PAPER,
    hands: [discordHand({ flow: null, last: { text: "Reading AAPL bars", at_utc: NOW - 4 } })],
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
    press: ["Not now"],
  },
  {
    id: "phone-approve",
    title: "The approval's deep link (?approve=<id>): the sheet hugging the live AAPL buy's card, Claude Code and Live, Place order and its stakes sentence, Alpaca live, its rows with Stop None in red, its fill line and why, Place order over Decline",
    url: `?view=desk&approve=${APPROVED}`,
    get tree() { return { ...approvalsScene(), "agent/adapters": AGENT_ON }; },
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
  },
  {
    id: "phone-approve-done",
    title: "The deep link to an approval already approved: the same card, Approved on your device and Done",
    url: `?view=desk&approve=${APPROVED}`,
    get tree() { return (() => {
      const tree = approvalsScene();
      return { ...tree, "agent/adapters": AGENT_ON, approvals: (tree.approvals as { state: string }[]).map((one, i) => (i === 0 ? { ...one, state: "done" } : one)) };
    })(); },
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
  },
  {
    id: "phone-approve-gone",
    title: "The deep link to an id read/approvals no longer lists: This approval is no longer waiting. and Done",
    url: "?view=desk&approve=01a1d1b3-aa55-76d7-a9a4-0000000000ff",
    get tree() { return { ...approvalsScene(), "agent/adapters": AGENT_ON }; },
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
  },
  { id: "phone-unreachable", title: "The device unreachable: Can't reach your device on the chip, the orb grey", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, unreachable: true, width: 390, height: 844, touch: true, phone: { booted: true }, press: ["Not now"] },
  { id: "phone-sides-refused", title: "Sell tapped with the device unreachable: no ticket, the line under Sell and Buy, Can't reach your device. Orders are refused, not queued.", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, unreachable: true, width: 390, height: 844, touch: true, phone: { booted: true }, press: ["Not now"], click: { at: '[data-eid="ph.chart.sell"]' } },
  { id: "phone-stale", title: "The last beat 16 s ago, the socket still open: the header's price as of its time, the legend's figures grey", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, silent: 16, width: 390, height: 844, touch: true, phone: { booted: true }, press: ["Not now"] },
  { id: "phone-land", title: "The phone on its side (844x390): the chart alone, no header, strip or bar", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, width: 844, height: 390, touch: true, phone: { booted: true }, press: ["Not now"] },
  { id: "phone-draw", title: "Draw pressed on the phone: the drawing strip a row of 44px tools under the chip row, the plot under it", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, width: 390, height: 844, touch: true, phone: { booted: true }, press: ["Not now"], click: { at: '[data-eid="ph.chart.draw"]' } },
  { id: "phone-line-brackets", title: "AAPL's position line tapped: its bar under the pill, Reverse and Close, then the TP and SL chips, each 44px", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, width: 390, height: 844, touch: true, phone: { booted: true }, press: ["Not now"], click: { at: '[data-eid="ch.pill.pos"]' } },
  // The Cancel order sheet takes a tap above the orders layer's `pointer-events:none`.
  { id: "phone-line-cancel-ask", title: "A working limit's pill tapped, then Cancel: the Cancel order sheet, Cancel order over Keep order, each taking a tap", url: "?view=desk", get tree() { return twoOrdersScene(); }, book: PAPER, width: 390, height: 844, touch: true, phone: { booted: true }, press: ["Not now"], click: { at: '[data-eid="ch.pill.entry:0199a1b2-0000-7000-8000-000000000581"]' }, after: ["Cancel"] },
  { id: "phone-line-bracket-ask", title: "The bar's SL dragged out and released below the basis: Place stop loss in the sheet, Stop loss at its price over Cancel", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, width: 390, height: 844, touch: true, phone: { booted: true }, press: ["Not now"], click: { at: '[data-eid="ch.pill.pos"]' }, drag: ['[data-eid="ch.add.sl"]', [0, 60]], drop: true },
  { id: "phone-theatre", title: "Expand on the chip row: the plot alone, AAPL over its price top left and Exit top right on it, no header, strip, chips, Sell | Buy or bar", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, width: 390, height: 844, touch: true, phone: { booted: true }, press: ["Not now", "Expand the chart"] },
  { id: "phone-theatre-list", title: "Positions and orders expanded: AAPL over its price and Exit a row of their own over the pane, no pane head", url: "?view=desk", get tree() { return deskBookScene(); }, book: PAPER, width: 390, height: 844, touch: true, phone: { booted: true }, press: ["Not now", "Positions and orders", "Expand Positions and orders"] },
  { id: "phone-chart-more", title: "The chip row's ⋯ open: undo, redo, compare, chart settings, go to date, then time zone, session and ADJ", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, width: 390, height: 844, touch: true, phone: { booted: true }, press: ["Not now", "More chart acts"] },
  { id: "phone-indicators", title: "Indicators on the chip row: the sheet at half, MA and VWAP each a row with Settings and Remove, Add indicator at its foot", url: "?view=desk", get tree() { return boundScene((rows) => smaVwap(rows).slice(1)); }, book: PAPER, width: 390, height: 844, touch: true, phone: { booted: true }, press: ["Not now", "Indicators"] },
  {
    id: "phone-indicators-add",
    title: "Add indicator: the sheet at full, vw typed in its search, the catalog's matches under their categories",
    url: "?view=desk",
    get tree() { return boundScene((rows) => smaVwap(rows).slice(1)); },
    book: PAPER,
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
    press: ["Not now", "Indicators", "Add indicator"],
    enter: { selector: '[data-eid="ph.ind.search"]', text: "vw" },
  },
  {
    id: "link-discord-again",
    title: "The Discord form from a pairing row: the token field empty, the sealed one kept",
    url: "?form=discord",
    get tree() { return { ...BASE, ...CHANNELS, channels: channels({ discord: { state: "pairing" } }), flows: keyedFlow("discord") }; },
    press: ["Continue"],
  },
  {
    id: "link-slack",
    title: "The Slack brief with Ask Agent: why, what it reads, never, and the five steps by title",
    url: "?form=slack",
    get tree() { return { ...BASE, ...CHANNELS, flows: slackFlow(0, { prompt: handPrompt("Slack", "slack") }), "agent/adapters": AGENT_ON }; },
  },
  {
    id: "link-slack-app",
    title: "Past the brief: the sheet stands on Make your Slack app, Open api.slack.com and Next",
    url: "?form=slack",
    get tree() { return { ...BASE, ...CHANNELS, flows: slackFlow(0, { prompt: handPrompt("Slack", "slack") }), "agent/adapters": AGENT_ON }; },
    answers: OPENED,
    press: ["Continue"],
  },
  {
    id: "link-slack-carried",
    title: "The agent carried both tokens: each in its input's place with its label, who filled it and Discard; Link live",
    url: "?form=slack",
    get tree() { return { ...BASE, ...CHANNELS, flows: slackFlow(3, { at: stands("type"), carried: ["app_token", "bot_token"] }) }; },
  },
  {
    id: "link-slack-invalid",
    title: "Slack refused the app-level token: the sheet stands on Paste the app-level and bot tokens with Slack's sentence",
    url: "?form=slack",
    get tree() { return {
      ...BASE,
      ...CHANNELS,
      flows: slackFlow(3, { at: stands("type", { word: "invalid_app_token", say: says("slack", "invalid_app_token") }) }),
    }; },
  },
  {
    id: "link-slack-carried-narrow",
    title: "The carried tokens at 520 px: docked to the foot, the acts stacked",
    url: "?form=slack",
    get tree() { return { ...BASE, ...CHANNELS, flows: slackFlow(3, { at: stands("type"), carried: ["app_token", "bot_token"] }) }; },
    width: 520,
  },
  {
    id: "link-webhook",
    title: "The webhook brief: why, what it reads, never, and the two steps by title",
    url: "?form=webhook",
    get tree() { return { ...BASE, ...CHANNELS, flows: webhookFlow(0) }; },
  },
  {
    id: "link-webhook-receiver",
    title: "Past the brief: the sheet stands on Have a URL that takes a POST, no Open, Next",
    url: "?form=webhook",
    get tree() { return { ...BASE, ...CHANNELS, flows: webhookFlow(0) }; },
    press: ["Continue"],
  },
  {
    id: "link-webhook-send",
    title: "The URL did not take Taji's hello: the sheet stands on Paste your URL with the arm's sentence",
    url: "?form=webhook",
    get tree() { return {
      ...BASE,
      ...CHANNELS,
      flows: webhookFlow(1, { at: stands("type", { word: "send", say: says("webhook", "send") }) }),
    }; },
  },
  {
    id: "link-discord-nodm",
    title: "Discord would not deliver the bot's message: a done flow standing on Add the bot to your server, the arm's sentence and Check again",
    url: "?form=discord",
    get tree() { return {
      ...BASE,
      ...CHANNELS,
      channels: channels({ discord: { state: "linked", error: DISCORD_NODM } }),
      flows: discordFlow(1, { done: true, after: AFTER.discord, at: stands("install", { word: "no_dm", say: DISCORD_NODM }) }),
    }; },
    answers: OPENED,
  },
  {
    id: "schwab",
    title: "The Schwab form: the rail's two steps, standing on client ID, client secret and callback",
    url: "?form=schwab",
    get tree() { return { ...BASE, flows: keyedFlow("schwab") }; },
    press: ["Continue"],
  },
  {
    id: "link-schwab-review",
    title: "Schwab's app created: the sheet stands on Wait for Schwab's review, Usually ready by two days from the mark, You can close this, Come back later prominent",
    url: "?form=schwab",
    get tree() { return { ...BASE, flows: schwabFlow(2, { at: stands("review", { until_utc: NOW + 172800 }) }) }; },
  },
  {
    id: "link-schwab-review-ready",
    title: "Schwab's review window passed: Should be ready now, Next the prominent act",
    url: "?form=schwab",
    get tree() { return { ...BASE, flows: schwabFlow(2, { at: stands("review", { until_utc: NOW - 3600 }) }) }; },
  },
  {
    id: "link-schwab-app",
    title: "Create your app, its say three lines: each starts a line",
    url: "?form=schwab",
    get tree() { return {
      ...BASE,
      flows: schwabFlow(1, { at: stands("app") }),
    }; },
    answers: OPENED,
  },
  {
    id: "link-schwab-review-narrow",
    title: "The same at 520 px: docked to the foot, the acts stacked",
    url: "?form=schwab",
    get tree() { return { ...BASE, flows: schwabFlow(2, { at: stands("review", { until_utc: NOW + 172800 }) }) }; },
    width: 520,
  },
  {
    id: "schwab-relink",
    title: "The Schwab form, its 7-day sign-in due: a done flow standing on Sign in, the form's sentence once and the time it is due, no second relink paragraph",
    url: "?form=schwab",
    get tree() { return {
      ...SCHWAB_DUE,
      flows: schwabFlow(4, { done: true, at: stands("sign_in", { word: "due", say: "Your Schwab sign-in lasts 7 days and is due: sign in again.", until_utc: SCHWAB_VENUE.refresh_by_utc }) }),
    }; },
  },
  {
    id: "schwab-waiting",
    title: "A Schwab sign-in waiting on the browser: the rail stands on Sign in, the address paste offered",
    url: "?form=schwab",
    get tree() { return { ...SCHWAB_DUE, flows: keyedFlow("schwab", false, stands("sign_in")) }; },
    held: ["link/venue/oauth"],
    press: ["Sign in again with the sealed key"],
  },
  {
    id: "budget",
    title: "The device's data budget form, none set yet",
    url: "?form=budget",
    tree: BASE,
  },
  {
    id: "budget-confirm",
    title: "The device's data budget form over a $25 budget: Confirm posts it and closes",
    url: "?form=budget",
    get tree() { return { ...BASE, link: linkWith({ data_budget: "25" }) }; },
    press: ["Confirm"],
  },
  { id: "sheet-solo", title: "The sheet's own page alone, as a tab or a walk opens it: the Alpaca paper form on its own glass", url: "sheet/?form=alpaca-paper", tree: BASE },
  { id: "sheet-none", title: "The sheet's own page asked for a form Taji has none of", url: "sheet/?form=nonesuch", tree: BASE },
  {
    id: "sheet-browser",
    title: "A link form asked in a browser tab: the pane says linking happens in Taji's window",
    url: "?form=alpaca-paper",
    tree: BASE,
    browser: true,
  },
  { id: "desk-book", title: "Opening range on paper, feed live", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER },
  withBook({
    id: "venue-held",
    title: "What the venue holds: an AAPL buy limit at 183.00 drawn as a line to drag, an MSFT position with Close, its fills chipped Venue with each one's realized P&L",
    url: "?view=desk",
    get tree() { return venueHeldScene(); },
    book: PAPER,
    settings: TRADING_OPEN,
  }),
  withBook({
    id: "unconfirmed",
    title: "A fill Taji lost while down: 10 TSLA the venue holds, marked Unconfirmed beside its chip, Close as any venue-held row",
    url: "?view=desk",
    get tree() { return unconfirmedScene(); },
    book: PAPER,
    settings: TRADING_OPEN,
  }),
  {
    id: "venue-held-drag",
    title: "The venue's AAPL limit mid-drag up from 183.00, the same grip as an order Taji placed",
    url: "?view=desk",
    get tree() { return venueHeldScene(); },
    book: PAPER,
    drag: [
      [600, 405],
      [600, 300],
    ],
  },
  {
    id: "connections-tab-press",
    title: "Connections › Compare coverage: Equities held, the class bar's glass lifted into clear glass",
    url: "?view=connections&compare=1",
    tree: CONNECTIONS,
    height: 1300,
    drag: ['[data-eid="tab.equity"]', [0, 0]],
  },
  {
    id: "top-stage-press",
    title: "The book chip's Paper held, grown into the glass",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    drag: ['[data-eid="toolbar.book.stage"]', [0, 0]],
  },
  {
    id: "panel-pan",
    title: "The chart panned: bars stop at the price axis",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
  },
  { id: "chart-delayed", title: "Opening range on paper, Alpaca Basic: the legend's D · Delayed 15m, drawn", url: "?view=desk", get tree() { return deskScene("paper", 15); }, book: PAPER },
  { id: "chart-simulated", title: "SIMAI on simulated bars beside AAPL live: the left legend reads Simulated, the right Live", url: "?view=desk", get tree() { return simulatedScene(); }, book: PAPER, width: 1840 },
  { id: "desk-live", title: "Opening range on the live stage", url: "?view=desk", get tree() { return deskScene("live", 0); } },
  {
    id: "agent-chip-working",
    title: "The agent chip beside the book chip: Claude Code Working; its popover the working chat (Reading, Stop) and a done one",
    url: "?view=desk",
    get tree() { return agentChip(); },
    hands: [discordHand({ session: "s1", flow: null, last: { text: "Reading", at_utc: NOW - 4 } }), discordHand({ session: "s2", flow: null, state: "done", last: null })],
    press: ["Claude Code Working"],
  },
  {
    id: "agent-chip-waiting",
    title: "The agent chip gold on Waiting on you; its popover the step's title whole, Show chat and Take over",
    url: "?view=desk",
    get tree() { return agentChip(); },
    hands: [discordHand({ state: "needs_you", why: "Paste the bot token in the Discord sheet: the Developer Portal shows it once." })],
    press: ["Claude Code Waiting on you"],
  },
  {
    id: "agent-chip-failed",
    title: "The agent chip on Failed; its popover the error's sentence whole, Show chat and Take over",
    url: "?view=desk",
    get tree() { return agentChip(); },
    hands: [discordHand({ state: "failed", why: "The browser tool lost its connection to the Discord Developer Portal.", last: null })],
    press: ["Claude Code Failed"],
  },
  {
    id: "agent-chip-wakes",
    title: "The agent chip's count of two unread turns Taji started; its popover's Started by Taji: an alert's turn running, a fault's done, a strategy's failed and an alert's not started, each with why",
    url: "?view=desk",
    get tree() { return {
      ...agentChip(),
      "agent/wakes": {
        unread: 2,
        rows: [
          { id: "w4", kind: "watch", subject: `desk/${DESK}/watches/a1`, title: "NVDA crossed 190.00: check if it still ranks top five", at_utc: NOW - 90, desk: DESK, agent: "claude", session: "s1", state: "running", why: null, read: false, folded: 0 },
          { id: "w3", kind: "fault", subject: "plugins/breadth", title: "Breadth failed: TypeError: rows is undefined", at_utc: NOW - 3_600, desk: DESK, agent: "claude", session: "s3", state: "done", why: null, read: false, folded: 2 },
          { id: "w2", kind: "strategy", subject: "strategies/orb", title: "Taji held orb on paper: the plugin stopped answering", at_utc: NOW - 5 * 3_600, desk: DESK, agent: "claude", session: "s4", state: "failed", why: "Claude Code stopped: it was signed out.", read: true, folded: 0 },
          { id: "w1", kind: "watch", subject: `desk/${DESK}/watches/a2`, title: "AAPL crossed 185.00", at_utc: NOW - 26 * 3_600, desk: null, agent: null, session: null, state: "skipped", why: "6 turns started in the last hour", read: true, folded: 0 },
        ],
      },
    }; },
    hands: [discordHand({ flow: null, state: "working", last: { text: "Reading the Top movers table", at_utc: NOW - 4 } })],
    press: ["Claude Code Working"],
  },
  {
    id: "approvals",
    title: "Two parked acts at the canvas's top centre: Claude Code's live AAPL buy open on Taji glass, Live, Place order, Buy 10 AAPL at 185.00 limit · $1,850.00 · 1.13% of buying power · no stop, its rows, Decline and Place order; the IBKR paper link folded to one line under it; the chip reads Needs approval",
    url: "?view=desk",
    get tree() { return { ...approvalsScene(), "agent/adapters": AGENT_ON }; },
    hands: [discordHand({ flow: null, state: "asking", why: `AAPL · BUY · LIMIT 185.00 · 10 shares · DAY on ${LIVE}`, last: null })],
  },
  {
    id: "approvals-paper",
    title: "A paper bracket parked on the paper account: Paper, Place order, Buy 10 AAPL at 185.00 limit · $1,850.00 · 1.13% of buying power · stop 182.10 · risk $29.00, its stop and risk rows",
    url: "?view=desk",
    get tree() { return { ...approvalsPaper(), "agent/adapters": AGENT_ON }; },
    book: PAPER,
  },
  {
    id: "approvals-on-chart",
    title: "The paper bracket awaiting approval drawn on AAPL's chart: its entry at 185.00 and stop at 182.10 dashed and faded, each pill Awaiting approval · 10, the stop's stacked under the position's pill, no chip, grip or cancel; its card at the top centre",
    url: "?view=desk",
    get tree() { return { ...approvalsPaper(), [`trading/${PAPER}/awaiting`]: aaplAwaiting("01a1d1b3-aa55-76d7-a9a4-0000000000c1", ["182.10"], ["195.00"]), "agent/adapters": AGENT_ON }; },
    book: PAPER,
  },
  {
    id: "approvals-many",
    title: "Five parked acts: the live arm of orb open with LIVE, then three folded rows, Resume strategy, Place order and Link account, and +1 more; the open card's foot in view",
    url: "?view=desk",
    get tree() { return { ...approvalsMany(), "agent/adapters": AGENT_ON }; },
    hands: [discordHand({ flow: null, state: "asking", why: `arm orb on ${LIVE}`, last: null })],
  },
  {
    id: "agent-order-reason",
    title: "The agent's staged AAPL bracket placed on the live account and parked: Place order, its stop and $29.00 risk, then Claude Code's reason in a well clamped to three lines with More",
    url: "?view=desk",
    get tree() { return { ...approvalsReason(), "agent/adapters": AGENT_ON }; },
    hands: [discordHand({ flow: null, state: "asking", why: `AAPL · BUY · LIMIT 185.00 · 10 shares · DAY on ${LIVE}`, last: null })],
  },
  {
    id: "approvals-arm",
    title: "A parked arm of orb on the live account open: Arm strategy, Let orb place orders on its own with real money · up to $1,000.00 at a time, LIVE, its rows, its numbered lines grouped and the plugin's says, no Estimated, Arm strategy; the resume and the live buy folded under it",
    url: "?view=desk",
    get tree() { return { ...approvalsArm(), "agent/adapters": AGENT_ON }; },
    hands: [discordHand({ flow: null, state: "asking", why: `arm orb on ${LIVE}`, last: null })],
  },
  {
    id: "chat-approval",
    title: "Two parked acts docked under the floating conversation's head, at its width: the live AAPL buy open with Place order in view, the IBKR link folded; the chip reading Needs approval; the toast stack stays at the canvas's top centre",
    url: "?view=desk",
    get tree() { return { ...approvalsScene(), "agent/adapters": AGENT_ON }; },
    settings: { "taji.agent": "float" },
    hands: [discordHand({ flow: null, state: "asking", why: `AAPL · BUY · LIMIT 185.00 · 10 shares · DAY on ${LIVE}`, last: null })],
  },
  {
    id: "chat-approval-pane",
    title: "The live AAPL buy docked under the head of the conversation placed in a narrow Agent pane right of the AAPL chart, its sentence wrapping, Decline and Place order in view; the chip reading Needs approval",
    url: "?view=desk",
    get tree() { return { ...approvalsPane(), "agent/adapters": AGENT_ON }; },
    settings: { "taji.agent": "" },
    hands: [discordHand({ flow: null, state: "asking", why: `AAPL · BUY · LIMIT 185.00 · 10 shares · DAY on ${LIVE}`, last: null })],
  },
  {
    id: "chat-background",
    title: "The conversation hidden (taji.agent empty) while its chat's turn runs: the left bar's Size the opening range breakout row and the agent chip both say Working",
    url: "?view=desk",
    ...threadScene(),
    book: PAPER,
    width: 1600,
    settings: { "taji.agent": "", "taji.agent.adapter": "claude" },
  },
  { id: "desk-futures-rsi", title: "NQZ26 5m: RSI 14 in its own strip, SMA 20 on the price", url: "?view=desk", get tree() { return futuresScene(); }, book: PAPER },
  { id: "gex", title: "GEX on SPX 5m: strike profile and curve docked at the price axis, the levels across the price with axis tags, GEX net in its strip with its card, net by expiry in its own strip, the model open in the legend", url: "?view=desk", get tree() { return gexScene(); }, book: PAPER, width: 1440, height: 1040, press: ["GEX curve model"] },
  { id: "heatmap", title: "ESZ26 1m, 90 minutes of a book a second as the liquidity heatmap behind the candles at its defaults (ember ramp, sqrt scale): resting size by price, walls as long bright runs, the thin bands a tick or two wide around the touch", url: "?view=desk", get tree() { return heatScene(HEAT_BASE); }, book: PAPER, width: 960, height: 600 },
  { id: "heatmap-mono", title: "heatmap on the mono ramp: the ink's grey, faint to bright by size", url: "?view=desk", get tree() { return heatScene(HEAT_BASE, { ramp: "mono" }); }, book: PAPER, width: 960, height: 600 },
  { id: "heatmap-gap", title: "heatmap with the recorder down for six minutes: those columns draw not recorded as hatching on the plot's ground, never as an empty book or a ramp colour", url: "?view=desk", get tree() { return heatScene(HEAT_GAP); }, book: PAPER, width: 960, height: 600 },
  { id: "heatmap-day", title: "ESZ26 1m over the 23-hour Globex day, 82,800 book columns made by the mock kernel by the second, the 17:00 ET halt not recorded", url: "?view=desk", get tree() { return heatScene(HEAT_DAY); }, book: PAPER, width: 960, height: 600 },
  { id: "heatmap-day-bubbles", title: "heatmap-day with the trade bubbles over it", url: "?view=desk", get tree() { return heatScene(HEAT_DAY, {}, true); }, book: PAPER, width: 960, height: 600 },
  { id: "plugin-orderflow", title: "The docs home's order-flow loop: ESZ26 1m alone, the left bar and drawing strip off, the book's heatmap on the slate ramp, the trade bubbles and the best bid and ask in place of the candles, four hours of a tape that repeats every four", url: "?view=desk", get tree() { return flowScene(); }, book: PAPER, settings: { "taji.bar": "closed", "taji.strip": false }, width: 1236, height: 953, now: FLOW_NOW },
  { id: "plugin-gex", title: "The docs home's GEX loop: SPX 5m alone, the left bar and drawing strip off, taji-gex's levels across the price, its strike profile and curve docked at the axis", url: "?view=desk", get tree() { return gexLoop(); }, book: PAPER, settings: { "taji.bar": "closed", "taji.strip": false }, width: 1236, height: 925 },
  { id: "plugin-darkpool", title: "The docs home's dark pool loop: SPY 1m alone, the left bar and drawing strip off, blocks printed off-exchange as bubbles over the candles and their notional by price docked at the axis", url: "?view=desk", get tree() { return darkLoop(); }, book: PAPER, settings: { "taji.bar": "closed", "taji.strip": false }, width: 1236, height: 925 },
  { id: "plugin-sectors", title: "The docs home's sector loop: the sector map alone, the left bar off, $SPX's members by sector sized by index weight and coloured by the day's change", url: "?view=desk", get tree() { return sectorLoop(); }, plugin: () => import("../../../plugins/taji-sectors/ui/plugin"), book: PAPER, settings: { "taji.bar": "closed" }, width: 1236, height: 925 },
  { id: "bubbles", title: "heatmap with the trade bubbles over it: a pie disc per 8 px slice and price bucket, green for the buyers' share and red for the sellers', discs whose centres nearly coincide merged, radius by size from 4 px to 6% of the plot's height, the smallest 60% of groups hidden", url: "?view=desk", get tree() { return heatScene(HEAT_BASE, {}, true); }, book: PAPER, width: 960, height: 600 },
  { id: "footprint", title: "ESZ26 5m, 11 of 30 bars at a readable zoom, Volume footprint: each bar's sell size at every price left and buy size right of a thin candle, the side's share of the bar's largest in four steps of strength, the sizes printed in the cells", url: "?view=desk", get tree() { return footprintScene(FOOT_READ); }, book: PAPER, width: 960, height: 600 },
  { id: "footprint-far", title: "footprint zoomed out to all 30 bars: the coloured cells alone, no numbers, the candles thin", url: "?view=desk", get tree() { return footprintScene(null); }, book: PAPER, width: 960, height: 600 },
  { id: "footprint-heatmap", title: "footprint over the liquidity heatmap with the trade bubbles above: the book behind the cells, the candles under them, the prints over", url: "?view=desk", get tree() { return footprintScene(FOOT_READ, true); }, book: PAPER, width: 960, height: 600 },
  { id: "footprint-gap", title: "footprint with the feed's four dropped prints in one bar, the tooltip open at a cell of it: Size, Buy, Sell, Unknown and Gap 4", url: "?view=desk", get tree() { return footprintScene(FOOT_READ); }, book: PAPER, width: 960, height: 600, move: [511, 247] },
  { id: "footprint-daily", title: "ESZ26 D with the footprint bound: the candles at full width and the legend row Footprint · Draws on intraday charts", url: "?view=desk", get tree() { return footprintDaily(); }, book: PAPER, width: 960, height: 600 },
  { id: "chart-style-menu-footprint", title: "Chart: the bar style menu on a chart with the footprint bound, Volume footprint enabled and checked", url: "?view=desk", get tree() { return footprintScene(FOOT_READ); }, book: PAPER, width: 960, height: 860, press: ["Bar's style"] },
  { id: "gex-shaded", title: "gex with the strike profile under the draft plugins/taji-gex/ui/profile.wgsl, buckets off: each bar up or down by its net, deeper the larger it is, fading toward the zero line", url: "?view=desk", get tree() { return gexShaded(); }, book: PAPER, width: 1440, height: 1040 },
  { id: "layer-delayed", title: "SPX 5m with two GEX layers: the levels' stream says it runs 15 min late (a \"15 min delayed\" pill on its legend row), the curve's newest row became knowable 10 min ago (an \"as of\" pill on its row)", url: "?view=desk", get tree() { return layerDelayed(); }, book: PAPER, width: 1440, height: 900 },
  { id: "gex-pill", title: "GEX's levels alone (no docks) on an AAPL chart with a working buy limit at the magnet's strike: the magnet's label ends left of the order's pill, not under it", url: "?view=desk", get tree() { return gexPill(); }, book: PAPER, width: 1440, height: 900 },
  { id: "gex-coincident", title: "SPX 5m with GEX's layers alone, its call wall, magnet and max pain at one strike: one label naming the three and one axis tag; the default frame keeps the newest bar clear of the profile and curve docks", url: "?view=desk", get tree() { return gexCoincident(); }, book: PAPER, width: 1440, height: 900 },
  { id: "layer-off", title: "A layer off for each reason, each legend row's ! saying why: GEX profile's shader refused (the looped draft's line, cut to 120 characters), Heavy's shader over the GPU budget once about 90 frames are drawn (pan the chart), Slow built in over 50 ms; each still draws in its renderer's colours", url: "?view=desk", get tree() { return layerOff(); }, book: PAPER, width: 1440, height: 900, off: ["GEX profile", "Heavy", "Slow"] },
  { id: "layer-off-phone", title: "layer-off on the phone: Heavy and Slow, custom layers, say they draw in Taji's window only", url: "?view=desk", get tree() { return layerOff(); }, book: PAPER, width: 390, height: 844, off: ["GEX profile", "Heavy", "Slow"], touch: true, phone: { booted: true }, press: ["Not now"] },
  {
    id: "desk-crypto",
    title: "DOGE/USD 1h at five decimals, no session bands",
    url: "?view=desk",
    get tree() { return chartScene("DOGE/USD", "1h", walk(200, 3600, 0.12345, 0.004, 0.00001), CRYPTO, []); },
    book: PAPER,
  },
  {
    id: "chart-countdown",
    title: "AAPL 1m, its last bar forming: the last tag's price over the bar's time left",
    url: "?view=desk",
    get tree() { return chartScene("AAPL", "1m", walk(240, 60, 185, 0.6, 0.01).map((row, i, rows) => (i === rows.length - 1 ? { ...row, closed: false } : row)), EQUITY, []); },
    book: PAPER,
  },
  {
    id: "desk-treasury",
    title: "ZNZ26 1h in points and 32nds: the axis, and the axis + offering a limit at 110'16.5",
    url: "?view=desk",
    get tree() { return treasuryScene(); },
    book: PAPER,
    hover: ".plot",
    press: ["Alert, order or line at"],
  },
  {
    id: "desk-roll",
    title: "ES.c.0 5m, a continuous roll whose root lists no contract: the axis + offers an alert and a line, its foot ES.c.0 charts only · pick a contract",
    url: "?view=desk",
    get tree() { return chartScene("ES.c.0", "5m", walk(220, 300, 6_650, 12, 0.25), ROLL, []); },
    book: PAPER,
    hover: ".plot",
    press: ["Alert, order or line at"],
  },
  {
    id: "desk-roll-front",
    title: "@NQ 5m: the axis + orders the contract it trades as, Buy 1 NQZ26 @ … limit and Sell 1 NQZ26 @ … stop, Add order on @NQ",
    url: "?view=desk",
    get tree() { return chartScene("@NQ", "5m", walk(220, 300, 21_480, 60, 0.25), NQ_ROLL, []); },
    book: PAPER,
    replies: ROUTE(PAPER),
    hover: ".plot",
    press: ["Alert, order or line at"],
  },
  {
    id: "header-continuous-stated",
    title: "@NQ 5m: the header names the contract it trades as, @NQ · NQZ26",
    url: "?view=desk",
    get tree() { return chartScene("@NQ", "5m", walk(220, 300, 21_480, 60, 0.25), NQ_ROLL, []); },
    book: PAPER,
  },
  {
    id: "header-continuous-charted",
    title: "@NQ 5m, a provider with no continuous history: the header reads NQZ26 (@NQ)",
    url: "?view=desk",
    get tree() { return chartScene("@NQ", "5m", walk(220, 300, 21_480, 60, 0.25), NQ_CHARTED, []); },
    book: PAPER,
  },
  {
    id: "header-continuous-reading",
    title: "@NQ 5m, its contract still being read: the header shows @NQ alone",
    url: "?view=desk",
    get tree() { return chartScene("@NQ", "5m", walk(220, 300, 21_480, 60, 0.25), NQ_READING, []); },
    book: PAPER,
  },
  {
    id: "header-continuous-refused",
    title: "@NQ 5m, no contract stated: the header reads @NQ · no contract, the last part dimmed, and its tooltip gives the refusal's reason",
    url: "?view=desk",
    get tree() { return chartScene("@NQ", "5m", walk(220, 300, 21_480, 60, 0.25), NQ_REFUSED, []); },
    book: PAPER,
    hover: '[data-eid="pane.legend.symbol"]',
  },
  { id: "chart-plan", title: "Chart: the position, a working limit and its plan's pills inside the plot", url: "?view=desk", get tree() { return planScene(); }, book: PAPER },
  { id: "spy-orders", title: "The orders surface: a long position, a working buy limit and sell stop, the plan's take and stop, a buy and a sell execution with their labels", url: "?view=desk", get tree() { return ordersScene(); }, book: PAPER },
  { id: "spy-orders-projected", title: "The orders surface: a staged buy limit projected, its Buy label, TP and SL chips, faded", url: "?view=desk", get tree() { return projectedScene(); }, book: PAPER },
  {
    id: "chart-orders-quarter-chips",
    title: "Four AAPL quarter panes under the floating ticket holding a staged buy limit, in each top band: its TP and SL chips and pill clear of the legend's Sell and Buy",
    url: "?view=desk",
    get tree() { return quarterProjectedScene(); },
    book: PAPER,
    width: 1440,
    height: 900,
  },
  {
    id: "spy-orders-modify",
    title: "The orders surface: the working buy limit dragged up and dropped with One-click trading off, Discard and Confirm on its pill",
    url: "?view=desk",
    get tree() { return ordersScene(); },
    book: PAPER,
    drag: [BUY_PILL, [0, -48]],
    drop: true,
  },
  { id: "spy-orders-menu", title: "The orders surface: the working buy limit's pill right-clicked, the order menu", url: "?view=desk", get tree() { return ordersScene(); }, book: PAPER, click: { at: BUY_PILL, button: "right" } },
  { id: "plan-held", title: "Chart: an armed plan over held shares, one venue OCO and the runner's stop Taji holds, dashed", url: "?view=desk", get tree() { return planHeldScene(); }, book: PAPER },
  { id: "chart-position-chips", title: "Chart: an open long with no management, TP and SL chips on its pill", url: "?view=desk", get tree() { return barePositionScene(); }, book: PAPER },
  {
    id: "chart-position-tp-dropped",
    title: "Chart: the open long's TP chip dropped at 184.00 with One-click trading on: the take alone drawn as the position's plan, the SL chip still offered",
    url: "?view=desk",
    get tree() { return barePositionScene(); },
    created: droppedPlan(),
    book: PAPER,
    settings: { "taji.trading": { one_click: true } },
    drag: ['.o-pos [data-eid="ch.add.tp"]', { x: 600, price: 184 }],
    drop: true,
  },
  {
    id: "chart-position-tp-confirm",
    title: "Chart: the open long's TP chip dropped at 184.00 with One-click trading off: Place take profit asked first, nothing written",
    url: "?view=desk",
    get tree() { return barePositionScene(); },
    created: droppedPlan(),
    book: PAPER,
    drag: ['.o-pos [data-eid="ch.add.tp"]', { x: 600, price: 184 }],
    drop: true,
  },
  { id: "plans-two", title: "Two position managements on one account: AAPL's armed plan on its chart, MSFT's on its own beside it", url: "?view=desk", get tree() { return twoManagementsScene(); }, book: PAPER },
  {
    id: "plan-held-suspended",
    title: "Chart: the armed plan with the runner's held stop suspended, dimmed and worded so, its pill hovered for the reason",
    url: "?view=desk",
    get tree() { return planHeldScene("crossed 180.20 at 2026-11-03T14:31:00Z while Taji was closed"); },
    book: PAPER,
    hover: '[data-eid="ch.pill.sl2"]',
  },
  {
    id: "chart-pill-hover",
    title: "Chart: the staged entry pill hovered, its line lit",
    url: "?view=desk",
    book: PAPER,
    replies: ROUTE(PAPER),
    tree: TICKET,
    hover: '[data-eid="ch.pill.entry"] .q',
  },
  { id: "chart-tf-menu", title: "Chart: the chart head's interval menu, 5m current", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, press: ["Change interval"] },
  {
    id: "chart-all-cache",
    title: "Chart: All on a cache of 1m bars and no daily source takes 4h, the whole span",
    url: "?view=desk",
    ...cachedScene(false),
    book: PAPER,
    press: ["All"],
  },
  {
    id: "chart-all-stranded",
    title: "Chart: a persisted M nothing serves moves to 4h and shows the cache's bars",
    url: "?view=desk",
    ...cachedScene(true),
    book: PAPER,
  },
  { id: "chart-style-menu", title: "Chart: the chart head's bar style menu", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, press: ["Bar's style"] },
  {
    id: "chart-style-bars",
    title: "Chart: Bars, open and close ticks on the wick",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    press: ["Bar's style", "Bars"],
  },
  { id: "chart-style-line", title: "Chart: Line, pinned on the chart head, one line of closes", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, press: ["Line"] },
  { id: "chart-style-area", title: "Chart: Area, the close line over its wash", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, press: ["Bar's style", "Area"] },
  { id: "chart-style-heikin", title: "Chart: Heikin Ashi, HA bars, the legend's HA row, the last line at the vendor close", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, press: ["Bar's style", "Heikin Ashi"] },
  { id: "chart-renko", title: "Chart: Renko on the ATR box, the box field in the legend, the working stop's line", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, press: ["Bar's style", "Renko"] },
  { id: "chart-range", title: "Chart: range bars on the ATR box, the forming one last, the working stop's line", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, press: ["Bar's style", "Range"] },
  {
    id: "chart-style-hollow-candles",
    title: "Chart: Hollow candles, rising bodies open, falling ones filled",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    press: ["Bar's style", "Hollow candles"],
  },
  {
    id: "chart-style-volume-candles",
    title: "Chart: Volume candles, each body as wide as its volume",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    press: ["Bar's style", "Volume candles"],
  },
  {
    id: "chart-style-line-markers",
    title: "Chart: Line with markers, the close line with a dot on each bar",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    press: ["Bar's style", "Line with markers"],
  },
  {
    id: "chart-style-step-line",
    title: "Chart: Step line, the close held flat to the next bar",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    press: ["Bar's style", "Step line"],
  },
  {
    id: "chart-style-hlc-area",
    title: "Chart: HLC area, the high and low lines, the close between their fills",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    press: ["Bar's style", "HLC area"],
  },
  {
    id: "chart-style-baseline",
    title: "Chart: Baseline, the close above the window's middle green, below red",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    press: ["Bar's style", "Baseline"],
  },
  {
    id: "chart-style-columns",
    title: "Chart: Columns, a column per close, coloured against the previous close",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    press: ["Bar's style", "Columns"],
  },
  {
    id: "chart-style-high-low",
    title: "Chart: High-low, a bar from each low to its high",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    press: ["Bar's style", "High-low"],
  },
  {
    id: "chart-style-line-break",
    title: "Chart: Line break, three-line break bricks, the legend's Line Break [3]",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    press: ["Bar's style", "Line break"],
  },
  {
    id: "chart-style-kagi",
    title: "Chart: Kagi, yang and yin on the ATR reversal",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    press: ["Bar's style", "Kagi"],
  },
  {
    id: "chart-style-point-figure",
    title: "Chart: Point & figure, X and O columns on the ATR box, reversal 3",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    press: ["Bar's style", "Point & figure"],
  },
  {
    id: "dialog-settings-box-traditional",
    title: "Chart Settings on Renko: Traditional starts at 1, Ok posts it",
    url: "?view=desk",
    get tree() { return renkoScene(); },
    book: PAPER,
    press: ["Settings", "Box size assignment method", "Traditional"],
    after: ["Ok"],
  },
  {
    id: "dialog-settings-box-typed",
    title: "Chart Settings on Renko: a typed box of 0.333 posts as typed; the kernel snaps it (0.33 at two figures on a tickless symbol)",
    url: "?view=desk",
    get tree() { return renkoScene(); },
    book: PAPER,
    press: ["Settings", "Box size assignment method", "Traditional"],
    enter: { selector: '.sh-num[aria-label="Box size"]', text: "0.333" },
    after: ["Ok"],
  },
  {
    id: "dialog-settings-box-percent",
    title: "Chart Settings on point & figure: Percentage LTP at 1%, its One step back building row, Ok posts the percent",
    url: "?view=desk",
    get tree() { return renkoScene("point_figure"); },
    book: PAPER,
    press: ["Settings", "Box size assignment method", "Percentage LTP"],
    after: ["Ok"],
  },
  {
    id: "chart-bricks-crowded",
    title: "Chart: Renko on a 0.0001 box draws no bricks and says the box is too small",
    url: "?view=desk",
    get tree() { return renkoScene("renko", 0.0001); },
    book: PAPER,
  },
  {
    id: "dialog-settings-range",
    title: "Chart Settings on Range: its bar colours and no box method",
    url: "?view=desk",
    get tree() { return renkoScene("range"); },
    book: PAPER,
    press: ["Settings"],
  },
  {
    id: "chart-profile",
    title: "Chart: Volume Profile picked in the catalog: up and down rows, POC and value area, its legend row's ✕",
    url: "?view=desk",
    get tree() { return boundScene((rows) => [volumeBound(rows)]); },
    book: PAPER,
    key: "Escape",
  },
  {
    id: "chart-axis-menu",
    title: "Chart: the axis + and its menu: an alert, a buy limit, a sell stop, Add order and a horizontal line at the price, the account under them",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    hover: ".plot",
    press: ["Alert, order or line at"],
  },
  {
    id: "chart-plot-menu",
    title: "Chart: the plot's context menu, Paste live, the order rows' double chevrons and keys, no crosshair, the legend on the last bar",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    move: [400, 140],
    click: { at: [400, 140], button: "right" },
  },
  { id: "glass-plot-menu-busy", title: "Taji glass: the plot's context menu over candles and the buy limit's line, the bars a faint presence through it", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, move: [400, 300], click: { at: [400, 300], button: "right" } },
  {
    id: "glass-plot-menu-press",
    title: "Taji glass: the plot's menu over candles, motion on, Paste held pressed",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    move: [400, 300],
    click: { at: [400, 300], button: "right" },
    drag: ['[data-eid="pane.menu.paste"]', [0, 0]],
  },
  { id: "glass-plot-menu-opaque", title: "Taji glass: the plot's menu over candles under reduced transparency, solid", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, move: [400, 300], click: { at: [400, 300], button: "right" } },
  { id: "glass-chrome-ambient", title: "Taji glass chrome: rounded glass cards over a lit field, the chart card the plot's own, the plot menu open", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, move: [400, 300], click: { at: [400, 300], button: "right" } },
  { id: "glass-chrome-ambient-opaque", title: "Taji glass chrome under reduced transparency: every card solid", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, move: [400, 300], click: { at: [400, 300], button: "right" } },
  {
    id: "chart-lock-cursor",
    title: "Chart: Lock vertical cursor line by time on a bar, the pointer moved away: the line, its time label and lock stay, the legend on the pinned bar",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    click: { at: [400, 300], button: "right" },
    after: ["Lock vertical cursor line by time"],
  },
  {
    id: "chart-price-menu",
    title: "Chart: the price axis's menu from mid-axis, shifted up inside the window, the bar ratio beside its lock, no crosshair tag or +",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    move: [1240, 420],
    click: { at: [1240, 420], button: "right" },
  },
  {
    id: "chart-axis-labels",
    title: "Chart: the price axis menu's Labels ▸ open, its nine labels and No overlapping labels",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    // The pointer rests on the Labels row, which keeps its submenu open.
    move: [1120, 701],
    click: { at: [1240, 420], button: "right" },
    after: ["Labels"],
  },
  {
    id: "chart-axis-levels",
    title: "Chart: AAPL 5m, Symbol name, previous day close and bid and ask labels and lines on: AAPL beside the last tag, the prior close's grey tag and line, the ask's red and bid's blue stacked clear",
    url: "?view=desk",
    get tree() { return levelsScene(); },
    book: PAPER,
  },
  {
    id: "chart-volume",
    title: "Chart: a fresh pane's Volume, the band under the bars, its legend row's value, gear and ✕",
    url: "?view=desk",
    get tree() { return boundScene((rows) => [volumeBound(rows)]); },
    book: PAPER,
  },
  {
    id: "chart-volume-wheel",
    title: "Chart: one wheel notch in (6 to 6.6 CSS px a bar, a nine-notch i04 step): bodies and columns re-fit the wider slot",
    url: "?view=desk",
    get tree() { return boundScene((rows) => [volumeBound(rows)]); },
    book: PAPER,
  },
  {
    id: "chart-volume-settings",
    title: "Chart: Volume's settings: its Inputs, MA Length and Color based on previous close",
    url: "?view=desk",
    get tree() { return boundScene((rows) => [volumeBound(rows)]); },
    book: PAPER,
    hover: '[data-name="Vol"]',
    press: ["Settings for Vol"],
  },
  {
    id: "chart-pan-jitter",
    title: "Chart: Volume at 9,000 and 120,000 a bar in turn, the slow pan check's pane: its axis holds its width mid-pan",
    url: "?view=desk",
    get tree() { return boundScene((rows) => [volumeBound(rows)], jitterScene()); },
    book: PAPER,
  },
  {
    id: "chart-switch-pieces",
    title: "Chart: AAPL 5m, the symbol-switch check's pane: the next symbol's history lands newest first, then older, and the view stays on the latest",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
  },
  {
    id: "chart-volume-ma",
    title: "Chart: Volume with its MA on the band's scale, and an MA row",
    url: "?view=desk",
    get tree() { return boundScene((rows) => [volumeBound(rows, true)]); },
    book: PAPER,
  },
  {
    id: "chart-volume-hidden",
    title: "Chart: Volume's histogram hidden by its eye, its MA still on the band's scale",
    url: "?view=desk",
    get tree() { return boundScene((rows) => [volumeBound(rows, true)]); },
    book: PAPER,
    hover: '[data-name="Vol"]',
    press: ["Hide Vol"],
    click: { at: [700, 720] },
  },
  {
    id: "chart-session-bands",
    title: "Chart: SPY 5m from Monday's post-market to Wednesday's session, every bar: post blue, overnight purple, pre amber, the session bare",
    url: "?view=desk",
    // 573 bars back from NOW (Wed 15:45 ET) reach Mon 2026-09-28 16:00 ET.
    get tree() { return chartScene("SPY", "5m", walk(573, 300, 668, 2, 0.01), EQUITY, []); },
    book: PAPER,
  },
  { id: "chart-hilo", title: "Chart: AAPL 5m, the window's High and Low tags on the axis, each a grey dotted line across the plot", url: "?view=desk", get tree() { return hiloScene(); }, book: PAPER },
  { id: "chart-borders", title: "Chart: AAPL 5m, its candles bordered in magenta (Settings' Borders)", url: "?view=desk", get tree() { return bordersScene(); }, book: PAPER },
  {
    id: "chart-session-breaks",
    title: "Chart: AAPL 5m, the time axis's Session breaks on: a dashed blue line where the second session opens",
    url: "?view=desk",
    get tree() { return hiloScene(); },
    book: PAPER,
    click: { at: ".axis-t", button: "right" },
    after: ["Session breaks"],
  },
  { id: "chart-hilo-clash", title: "Chart: the last close equal to the window's high, so the High tag stacks above the last tag", url: "?view=desk", get tree() { return hiloClashScene(); }, book: PAPER },
  { id: "chart-date-range", title: "Chart: AAPL 1m on its last day, the range bar's 1D pressed", url: "?view=desk", get tree() { return dateRangeScene(); }, book: PAPER },
  lazy({ id: "chart-es-sessions", title: "Chart: ESZ26 over two Globex days with futures bars linked: RTH and ETH switch, 30m, 1h and 4h fold in each, Volume and a session-anchored VWAP", url: "?view=desk", book: PAPER }, ["tree", "timeframes"], esSessionsScene),
  lazy({ id: "display-p3", title: "Display-P3: the 32,500-bar pane and a row of the chromatic tokens at the P3 edge (the page is sRGB without a wide-gamut screen)", url: "?view=desk", book: PAPER }, ["tree", "timeframes", "binds"], longScene),
  lazy({ id: "chart-p3", title: "Chart: the 32,500-bar pane's up candles in Display-P3's pure green, outside sRGB (mock/app/gamut.ts reads it back)", url: "?view=desk", book: PAPER }, ["tree", "timeframes", "binds", "css"], p3Scene),
  { id: "chart-sharp", title: "Chart: the 32,500-bar pane's bars with a flat MA and a horizontal line (mock/app/sharp.ts counts the device rows they and the grid light)", url: "?view=desk", get tree() { return sharpScene().tree; }, book: PAPER },
  { id: "chart-indicators", title: "Chart: Volume, SMA 20, VWAP and the Desk's custom RSI TS in the legend, each row's gear and ✕", url: "?view=desk", get tree() { return indicatorsScene(); }, book: PAPER },
  { id: "chart-bollinger", title: "Chart: Bollinger Bands 20 SMA close 2 on the price, the area between the upper and lower filled", url: "?view=desk", get tree() { return boundScene((rows) => [volumeBound(rows), bollingerBound(rows)]); }, book: PAPER },
  { id: "chart-ichimoku", title: "Chart: Ichimoku Cloud 9 26 52 26 on the price, the leads and the two-colour cloud 25 bars ahead, past the last bar, and chikou 25 behind", url: "?view=desk", get tree() { return boundScene((rows) => [volumeBound(rows), ichimokuBound(rows)], swungDesk()); }, book: PAPER },
  {
    id: "chart-macd",
    title: "Chart: MACD 12 26 9 in its own pane, its histogram's four colours across zero both ways over the dashed Zero line; the zero-plot Zigzag script's row on the price",
    url: "?view=desk",
    get tree() { return withZigzag(boundScene((rows) => [volumeBound(rows), macdBound(rows)])); },
    book: PAPER,
  },
  { id: "chart-supertrend", title: "Chart: Supertrend 10 3 on the price, the up and down trends as breaking lines in green and red, each with its 10% background to the unticked Body Middle", url: "?view=desk", get tree() { return boundScene((rows) => [volumeBound(rows), supertrendBound(rows)], swungDesk()); }, book: PAPER },
  { id: "chart-parabolic-sar", title: "Chart: Parabolic SAR 0.02 0.02 0.2 on the price, its one output drawn as the default crosses", url: "?view=desk", get tree() { return boundScene((rows) => [volumeBound(rows), sarBound(rows)]); }, book: PAPER },
  {
    id: "chart-dashboard",
    title: "Chart: the zero-output Dashboard script's 2 × 3 table at the price pane's top right, fixed text, its legend row a name alone",
    url: "?view=desk",
    get tree() { return withDashboard(boundScene((rows) => [volumeBound(rows)])); },
    book: PAPER,
  },
  {
    id: "chart-indicator-hidden-interval",
    title: "Chart: MACD with the chart's interval unticked in Visibility: its pane empty, its row greyed with a crossed eye before its name and no values",
    url: "?view=desk",
    get tree() { return macdMinutesOff(); },
    book: PAPER,
  },
  {
    id: "chart-every-kind",
    title: "Chart: the every-kind script on the price: every plot kind incl. char, arrow, candle, bar, bgcolor and barcolor, the close line coloured per bar, a painted fill between the close and the open step and a flat one under the low area",
    url: "?view=desk",
    get tree() { return everyKindScene(); },
    book: PAPER,
  },
  {
    id: "chart-translucent-lines",
    title: "Chart: three SMAs in one blue at 100 %, 50 % and 10 % alpha (0, 50 and 90 % transparency: the fainter the line, the fainter, never absent)",
    url: "?view=desk",
    get tree() { return boundScene((rows) =>
      ([["#2962ff", 10], ["#2962ff80", 20], ["#2962ff1a", 40]] as const).map(([color, period], k) => ({
        id: `0199a1b2-0000-7000-8000-0000000006${k}0`,
        name: "MA",
        definition: indicator("sma").id,
        params: { period },
        color,
        series: [{ name: "SMA", kind: "line", v: sma(rows, period) }],
      })),
    ); },
    book: PAPER,
  },
  { id: "chart-zigzag", title: "Chart: the zero-plot Zig Zag 5 script on the price, its seven legs between swing highs and lows, the last ending on the last bar", url: "?view=desk", get tree() { return zigzagScene(); }, book: PAPER },
  {
    id: "chart-vwap-bands",
    title: "Chart: VWAP with its bands on, one legend row carrying its three values",
    url: "?view=desk",
    get tree() { return boundScene((rows) => smaVwap(rows, null, true)); },
    book: PAPER,
  },
  {
    id: "chart-indicator-color",
    title: "Chart: VWAP recoloured amber, its line and legend dot in it",
    url: "?view=desk",
    get tree() { return indicatorsScene("#f59e0b"); },
    book: PAPER,
  },
  {
    id: "chart-catalog",
    title: "Chart: the chart head's Indicators opens the Desk's catalog, Favorites and My scripts under Personal, Technicals under Built-In",
    url: "?view=desk",
    get tree() { return indicatorsScene(); },
    book: PAPER,
    press: ["Indicators"],
  },
  {
    id: "chart-indicator-settings",
    title: "Chart: VWAP's settings from its gear",
    url: "?view=desk",
    get tree() { return indicatorsScene(); },
    book: PAPER,
    hover: '[data-name="VWAP"]',
    press: ["Settings for VWAP"],
  },
  {
    id: "chart-indicator-preview",
    title: "Chart: SMA's settings with Length typed from 9 to 50, the MA behind the dialog already drawn at 50 before Ok",
    url: "?view=desk",
    ...previewScene(),
    book: PAPER,
    hover: '[data-name="SMA"]',
    press: ["Settings for SMA"],
    enter: { selector: '[data-eid="indicator.settings"] .sh-num[aria-label="Length"]', text: "50", key: "Enter" },
  },
  {
    id: "chart-indicator-preview-refused",
    title: "Chart: SMA's settings with Length typed to 30 and the kernel refusing its preview: the refusal said in the foot, the dialog open, the MA still at 9",
    url: "?view=desk",
    ...previewScene("period 30 reaches before the first bar held"),
    book: PAPER,
    hover: '[data-name="SMA"]',
    press: ["Settings for SMA"],
    enter: { selector: '[data-eid="indicator.settings"] .sh-num[aria-label="Length"]', text: "30", key: "Enter" },
  },
  {
    id: "chart-indicator-source",
    title: "Chart: SMA's settings, its Source open: the price fields, then each other plot on the pane as <legend name>: <output title>, OBV's among them",
    url: "?view=desk",
    get tree() { return boundScene((rows) => [...smaVwap(rows), obvBound(rows)]); },
    book: PAPER,
    hover: '[data-name="SMA"]',
    press: ["Settings for SMA", "Source"],
  },
  {
    id: "chart-indicator-style",
    title: "Chart: MACD's settings on Style: MACD and Signal line each a swatch and a plot style, the Histogram's Color 0..3 under Columns, the Zero level, Output values, Input values",
    url: "?view=desk",
    get tree() { return boundScene((rows) => [volumeBound(rows), macdBound(rows)]); },
    book: PAPER,
    hover: '[data-name="MACD"]',
    press: ["Settings for MACD", "Style"],
  },
  {
    id: "chart-sar-style",
    title: "Chart: Parabolic SAR's settings on Style, its plot style open: Price line, then the eleven plot styles, Cross current",
    url: "?view=desk",
    get tree() { return boundScene((rows) => [volumeBound(rows), sarBound(rows)]); },
    book: PAPER,
    hover: '[data-name="SAR"]',
    press: ["Settings for SAR", "Style", "ParabolicSAR plot style"],
  },
  {
    id: "chart-ichimoku-style",
    title: "Chart: Ichimoku's settings on Style: its seven lines in stream order, the two Kumo lines unticked, then Cloud Fill's Color 0 and Color 1 at 10% opacity, no plot style",
    url: "?view=desk",
    get tree() { return boundScene((rows) => [volumeBound(rows), ichimokuBound(rows)], swungDesk()); },
    book: PAPER,
    hover: '[data-name="Ichimoku"]',
    press: ["Settings for Ichimoku", "Style"],
  },
  {
    id: "chart-indicator-visibility",
    title: "Chart: MACD's settings on Visibility, Days unticked in its style: Ticks and Seconds disabled, Minutes to Months each a from, a two-thumbed slider and a to, Ranges disabled",
    url: "?view=desk",
    get tree() { return macdDaysOff(); },
    book: PAPER,
    hover: '[data-name="MACD"]',
    press: ["Settings for MACD", "Visibility"],
  },
  {
    id: "chart-zigzag-style",
    title: "Chart: the zero-output Zigzag script's settings on Style: Graphic objects' Lines, then Input values",
    url: "?view=desk",
    get tree() { return withZigzag(boundScene((rows) => [volumeBound(rows)])); },
    book: PAPER,
    hover: '[data-name="Zigzag"]',
    press: ["Settings for Zigzag", "Style"],
  },
  {
    id: "chart-dashboard-style",
    title: "Chart: the zero-output Dashboard script's settings on Style: Graphic objects' Tables, then Input values",
    url: "?view=desk",
    get tree() { return withDashboard(boundScene((rows) => [volumeBound(rows)])); },
    book: PAPER,
    hover: '[data-name="Dashboard"]',
    press: ["Settings for Dashboard", "Style"],
  },
  {
    id: "chart-custom-settings",
    title: "Chart: the Desk's custom RSI TS's settings on Inputs, off its manifest: Length, its Price source input as the Source select, then Timeframe",
    url: "?view=desk",
    get tree() { return indicatorsScene(); },
    book: PAPER,
    hover: '[data-name="RSI TS"]',
    press: ["Settings for RSI TS"],
  },
  {
    id: "chart-indicator-badges",
    title: "Chart: SMA computing from its origin, from <date> after its inputs; VWAP on 1h, the interval among its inputs",
    url: "?view=desk",
    get tree() { return badgesScene(); },
    book: PAPER,
  },
  {
    id: "chart-legend-hover",
    title: "Chart: the legend's VWAP row hovered, its eye, gear and ✕ shown",
    url: "?view=desk",
    get tree() { return indicatorsScene(); },
    book: PAPER,
    hover: '[data-name="VWAP"]',
  },
  {
    id: "chart-legend-hidden",
    title: "Chart: VWAP hidden by its eye, its row dimmed and its line undrawn, nothing posted",
    url: "?view=desk",
    get tree() { return indicatorsScene(); },
    book: PAPER,
    hover: '[data-name="VWAP"]',
    press: ["Hide VWAP"],
    click: { at: [700, 720] },
  },
  { id: "glyphs-sheet", title: "The drawing strip's glyphs on the ground, at 28px and at 56px (2×)", url: "", get tree() { return {}; } },
  { id: "chart-tools", title: "Chart: the drawing strip, Trendline picked", url: "?view=desk", get tree() { return drawingsScene(); }, book: PAPER, press: ["Trendline"] },
  {
    id: "strip-simple",
    title: "The drawing strip under the focused chart's legend: the cursor, Trendline, Horizontal line, Rectangle, Fib retracement, Text and Measure, then Ray picked from All tools in the slot, All tools and More",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    book: PAPER,
    press: ["All tools", "Ray"],
  },
  {
    id: "strip-moved",
    title: "Two charts: the right one's plot clicked focuses it, and the drawing strip moves to it from the left one",
    url: "?view=desk",
    get tree() { return syncScene(); },
    book: PAPER,
    focus: true,
    click: { at: [1000, 300] },
  },
  { id: "strip-all-tools", title: "All tools open beside the strip: the cursors, then every group's sections, each tool's glyph, name and hotkey", url: "?view=desk", get tree() { return drawingsScene(); }, book: PAPER, press: ["All tools"] },
  {
    id: "chart-tools-press",
    title: "Chart: the cursor tool held, grown into the glass",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    book: PAPER,
    drag: ['[data-eid="strip.cursor"]', [0, 0]],
  },
  ...DRAW_SCENES.map(([kind, what, tree]): Scene => ({ id: `draw-${kind}`, title: `Chart: ${what}`, url: "?view=desk", get tree() { return tree(); }, book: PAPER })),
  { id: "chart-alerts", title: "Chart: two alerts waiting on AAPL, crossing up at 186.00 and down at 181.20", url: "?view=desk", get tree() { return drawingsScene(); }, book: PAPER },
  {
    id: "chart-alert-hover",
    title: "Chart: the pointer on an alert line: its tag is the only price tag on the axis there",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    book: PAPER,
    // The 186.00 alert's line, 121 px down the page.
    move: [700, 121],
  },
  {
    id: "chart-alert-drag",
    title: "Chart: an alert line pressed and dragged, not released: its tag is the only price tag on the axis there",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    book: PAPER,
    drag: ['[data-eid="pane.alert"][data-state="active"] .hit', [0, 14]],
  },
  {
    id: "chart-drawing-selected",
    title: "Chart: Range high selected, its bar above it",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    book: PAPER,
    press: ["Range high"],
  },
  {
    id: "draw-placed",
    title: "Chart: a horizontal line just placed by ⌥H at the crosshair, left selected with its bar",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    annotate: true,
    click: { at: [500, 400] },
    key: "Alt+KeyH",
  },
  {
    id: "chart-callout-clicks",
    title: "Chart: a clean desk for a Callout placed by two clicks, its words typed in place",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    annotate: true,
  },
  {
    id: "draw-colour",
    title: "Chart: Range high's Line color open, the palette grid, + for a custom colour and its Opacity",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    book: PAPER,
    annotate: true,
    press: ["Range high", "Line color"],
  },
  {
    id: "chart-drawing-template",
    title: "Chart: Range high's Save drawing template, its name field",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    book: PAPER,
    press: ["Range high", "Templates", "Save drawing template as…"],
  },
  {
    id: "chart-trendline-draw",
    title: "Chart: a trendline mid-draw, its preview following the pointer",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    book: PAPER,
    press: ["Trendline"],
    drag: [
      [260, 560],
      [620, 300],
    ],
  },
  {
    id: "chart-trend-45",
    title: "Chart: a trendline drawn with Shift held, snapped to 45°",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    book: PAPER,
    press: ["Trendline"],
    drag: [
      [260, 560],
      [620, 300],
    ],
  },
  {
    id: "chart-drawing-moved",
    title: "Chart: the opening range's rectangle dragged by its body, mid-move",
    url: "?view=desk",
    get tree() { return rectScene(); },
    book: PAPER,
    press: ["First half hour"],
    drag: [
      [820, 335],
      [955, 270],
    ],
  },
  {
    id: "chart-zoom-right-edge",
    title: "Chart: a bare wheel up zoomed time in, the newest bar held at the right edge",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
  },
  {
    id: "chart-measure",
    title: "Chart: Shift+drag measures the move, its change, percent and bars",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    drag: [
      [300, 560],
      [620, 260],
    ],
  },
  {
    id: "chart-context-menu",
    title: "Chart: right-click on the empty plot, its menu",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    book: PAPER,
    click: { at: [400, 230], button: "right" },
  },
  {
    id: "chart-drawing-menu",
    title: "Chart: the trendline right-clicked: the drawing menu, the line selected under its floating bar",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    book: PAPER,
    click: { at: [600, 446], button: "right" },
  },
  {
    id: "chart-jump-live",
    title: "Chart: swiped back into history, the >> scroll to realtime at the plot's corner",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
  },
  {
    id: "chart-vertical",
    title: "Chart: a vertical line, picked by its stroke, its bar above it",
    url: "?view=desk",
    get tree() { return verticalScene(); },
    book: PAPER,
    // The line sits 29 bars left of the last bar (page x 973), 5.97 px a bar, clear of the bars under y 540.
    click: { at: [973, 560] },
  },
  {
    id: "chart-rect-selected",
    title: "Chart: the opening range's rectangle selected, its corners and bar",
    url: "?view=desk",
    get tree() { return rectScene(); },
    book: PAPER,
    press: ["First half hour"],
  },
  {
    id: "chart-fib-selected",
    title: "Chart: the fib selected by its 0.5 level, its two handles, bar and level tags",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    book: PAPER,
    click: { at: [1000, 378] },
  },
  {
    id: "chart-position-selected",
    title: "Chart: the long position selected, its zones, figures, four handles and the bar with Stage",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    book: PAPER,
    click: { at: POSITION_AT },
  },
  {
    id: "chart-position-staged",
    title: "Chart: the long staged from its bar at a $225 risk, the draft's entry, target and stop over the box, its tag the kernel's qty and dollars",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    seat: true,
    book: PAPER,
    click: { at: POSITION_AT },
    enter: { selector: '[data-eid="pane.position.risk"]', text: POSITION_RISK },
    after: ["Stage"],
  },
  {
    id: "chart-position-cost",
    title: "Chart: the long staged at a $225 risk, the ticket open on it",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    seat: true,
    book: PAPER,
    click: { at: POSITION_AT },
    enter: { selector: '[data-eid="pane.position.risk"]', text: POSITION_RISK },
    after: ["Stage"],
  },
  {
    id: "chart-position-percent",
    title: "Chart: the long staged at a 0.25% risk, the budget a quarter percent of the account's equity floored to cents",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    seat: true,
    book: PAPER,
    click: { at: POSITION_AT },
    enter: { selector: '[data-eid="pane.position.risk"]', text: "0.25" },
    after: ["$", "Stage"],
  },
  {
    id: "chart-position-settings",
    title: "Chart: the long's settings form open on the bar's gear, its entry, stop, target and risk",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    book: PAPER,
    click: { at: POSITION_AT },
    after: ["Edit"],
  },
  {
    id: "chart-position-settings-refused",
    title: "Chart: the long's settings applied with its stop above the entry, the kernel's refusal on the bar",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    book: PAPER,
    answers: {
      [`desk/${DESK}/chart/1/set_anchors`]: {
        status: 400,
        body: {
          error: "bad_ask",
          reason: "chart.set_anchors rejected",
          command_kind: "chart.set_anchors",
          violations: [
            {
              code: "cross_field_invariant",
              message: `position ObjectId(${POSITION_ID}): a long needs stop < entry < target, a short target < entry < stop`,
              pointer: "/anchors/payload",
            },
          ],
        },
      },
    },
    click: { at: POSITION_AT },
    after: ["Edit"],
    key: "Enter",
  },
  {
    id: "chart-text-editing",
    title: "Chart: the Breakout? note double-clicked, its text open in place",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    book: PAPER,
    dblclick: '[data-eid="pane.text"]',
  },
  {
    id: "chart-search",
    title: "Symbol search: GOO typed, All: the match lit in symbol and name, type and provider at right, a held row's Store",
    url: "?view=desk",
    get tree() { return searchScene({
      "get/search?search=GOO": found([
        row("GOOG", "Alphabet Inc.", "equity", "store"),
        row("GOOGL", "Alphabet Inc.", "equity", "alpaca"),
        row("GOOD", "Gladstone Commercial Corporation", "equity", "alpaca"),
        row("GOOS", "Canada Goose Holdings, Inc.", "equity", "alpaca"),
        row("GOO-USD", null, "crypto", "alpaca"),
      ]),
    }); },
    book: PAPER,
    press: ["Change symbol"],
    enter: { selector: '[data-eid="search.input"]', text: "GOO" },
  },
  {
    id: "chart-search-spx",
    title: "Symbol search: SPX typed, All: the index first, then six stocks of seven, then crypto",
    url: "?view=desk",
    get tree() { return searchScene({ "get/search?search=SPX": SEARCH_SPX }); },
    book: PAPER,
    press: ["Change symbol"],
    enter: { selector: '[data-eid="search.input"]', text: "SPX" },
  },
  {
    id: "chart-search-chip",
    title: "Symbol search: SPX with Indices chosen, the one provider's rows",
    url: "?view=desk",
    get tree() { return searchScene({
      "get/search?class=index&search=SPX": {
        product: "search",
        provider: "robinhood-agentic",
        count: 2,
        rows: [
          { symbol: "$SPX", name: "S&P 500" },
          { symbol: "$VIX", name: "CBOE Volatility Index" },
        ],
      },
    }); },
    book: PAPER,
    press: ["Change symbol", "Indices"],
    enter: { selector: '[data-eid="search.input"]', text: "SPX" },
  },
  {
    id: "chart-search-slow",
    title: "Symbol search: a slow provider: the first read's rows shown and Searching… under them, its rows added below when it answers",
    url: "?view=desk",
    get tree() { return searchScene({
      "get/search?search=GOO&first=1": found([row("GOOG", "Alphabet Inc.", "equity", "alpaca"), row("GOOGL", "Alphabet Inc.", "equity", "alpaca")]),
      "get/search?search=GOO": found([row("GOOG", "Alphabet Inc.", "equity", "alpaca"), row("GOOGL", "Alphabet Inc.", "equity", "alpaca"), row("GOOD", "Gladstone Commercial Corporation", "equity", "massive"), row("GOOS", "Canada Goose Holdings, Inc.", "equity", "massive")]),
    }); },
    stall: { "/get\\/search\\?search=GOO$/": 3000 },
    book: PAPER,
    press: ["Change symbol"],
    enter: { selector: '[data-eid="search.input"]', text: "GOO" },
  },
  { id: "chart-search-empty", title: "Symbol search: opened from the toolbar, holding the chart's ticker, selected, its rows under it", url: "?view=desk", get tree() { return searchScene({ "get/search?search=AAPL": SEARCH_AAPL }); }, book: PAPER, press: ["Change symbol"] },
  {
    id: "chart-search-none",
    title: "Symbol search: ZZZQ typed, no match",
    url: "?view=desk",
    get tree() { return searchScene({ "get/search?search=ZZZQ": found([]) }); },
    book: PAPER,
    press: ["Change symbol"],
    enter: { selector: '[data-eid="search.input"]', text: "ZZZQ" },
  },
  {
    id: "chart-search-refused",
    title: "Symbol search: Futures chosen with no futures provider, the refusal in the slot",
    url: "?view=desk",
    get tree() { return searchScene({}); },
    book: PAPER,
    press: ["Change symbol", "Futures"],
    enter: { selector: '[data-eid="search.input"]', text: "ES" },
    unread: {
      "get/search": { status: 409, body: { error: "no_source", reason: "no provider serves futures" } },
    },
  },
  {
    id: "chart-search-unserved",
    title: "Symbol search: nothing linked and nothing held matches, the empty words and where to link a source, never `not_served`",
    url: "?view=desk",
    get tree() { return searchScene({}); },
    book: PAPER,
    press: ["Change symbol"],
    enter: { selector: '[data-eid="search.input"]', text: "ZZZQ" },
    unread: { "get/search": { status: 501, body: { error: "not_served", product: "search", class: "equity", skipped: [], reason: "" } } },
  },
  {
    id: "chart-search-typed-enter",
    title: "Symbol search: ZZZQ typed, no row, Enter posts nothing and the field says no symbol matches",
    url: "?view=desk",
    get tree() { return searchScene({ "get/search?search=ZZZQ": found([]) }); },
    book: PAPER,
    press: ["Change symbol"],
    enter: { selector: '[data-eid="search.input"]', text: "ZZZQ" },
    key: "Enter",
  },
  {
    id: "search-empty",
    title: "Symbol search with its held ticker cleared: the last picks",
    url: "?view=desk",
    get tree() { return searchScene({}); },
    book: PAPER,
    settings: {
      "taji.search.recent": [
        { symbol: "NVDA", item: "equity:NVDA", name: "NVIDIA Corporation", cls: "equity", provider: "alpaca" },
        { symbol: "ES", item: "future:ES", name: "E-mini S&P 500", cls: "future", provider: "tradestation" },
        { symbol: "BTC/USD", item: "crypto:BTC/USD", name: "Bitcoin", cls: "crypto", provider: "alpaca" },
        { symbol: "MSFT", item: "equity:MSFT", name: "Microsoft Corporation", cls: "equity", provider: "alpaca" },
      ],
    },
    press: ["Change symbol", "Clear"],
  },
  {
    id: "search-typed",
    title: "Symbol search: AAPL typed, All: logo, symbol, name, type on each row, the match lit",
    url: "?view=desk",
    get tree() { return searchScene({ "get/search?search=AAPL": SEARCH_AAPL }); },
    book: PAPER,
    press: ["Change symbol"],
    enter: { selector: '[data-eid="search.input"]', text: "AAPL" },
  },
  {
    id: "search-arrows",
    title: "Symbol search: opened on AAPL, its first row lit, ↓ lights the second row, Enter charts it",
    url: "?view=desk",
    get tree() { return searchScene({ "get/search?search=AAPL": SEARCH_AAPL }); },
    book: PAPER,
    press: ["Change symbol"],
    enter: { selector: '[data-eid="search.input"]', text: "AAPL" },
    key: ["ArrowDown", "Enter"],
  },
  {
    id: "search-typed-enter-fast",
    title: "Symbol search: opened on AAPL, MSFT typed and Enter before its rows land: Enter waits for them and charts the MSFT row",
    url: "?view=desk",
    get tree() { return searchScene({ "get/search?search=AAPL": SEARCH_AAPL, "get/search?search=MSFT": found([row("MSFT", "Microsoft Corporation", "equity", "alpaca")]) }); },
    book: PAPER,
    press: ["Change symbol"],
    key: "Enter",
  },
  {
    id: "search-typed-enter-exact",
    title: "Symbol search: opened on AAPL, AAPU typed and Enter before its rows land: Enter waits and charts the exact AAPU row, not the top one",
    url: "?view=desk",
    get tree() { return searchScene({ "get/search?search=AAPL": SEARCH_AAPL, "get/search?search=AAPU": SEARCH_AAPL }); },
    book: PAPER,
    press: ["Change symbol"],
    key: "Enter",
  },
  {
    id: "search-typed-keys-enter",
    title: "Symbol search: opened on AAPL, M S F T typed key by key and Enter at a typist's pace: Enter waits for the rows and charts the MSFT row",
    url: "?view=desk",
    get tree() { return searchScene({ "get/search?search=AAPL": SEARCH_AAPL, "get/search?search=MSFT": found([row("MSFT", "Microsoft Corporation", "equity", "alpaca")]) }); },
    book: PAPER,
    press: ["Change symbol"],
    // The dialog's open lands (its ticker held, selected) before the first key.
    after: [],
    key: ["M", "S", "F", "T", "Enter"],
  },
  {
    id: "search-typed-enter-landed",
    title: "Symbol search: opened on AAPL, AAP typed and its rows landed, nothing lit: Enter charts the top row, AAPL, which is already the chart's: the dialog closes with nothing posted",
    url: "?view=desk",
    get tree() { return searchScene({ "get/search?search=AAPL": SEARCH_AAPL, "get/search?search=AAP": SEARCH_AAPL }); },
    book: PAPER,
    press: ["Change symbol"],
    enter: { selector: '[data-eid="search.input"]', text: "AAP" },
    key: "Enter",
  },
  {
    id: "search-typed-arrows",
    title: "Symbol search: opened on AAPL, AAP typed, ↓ twice lights the second row, Enter charts it",
    url: "?view=desk",
    get tree() { return searchScene({ "get/search?search=AAPL": SEARCH_AAPL, "get/search?search=AAP": SEARCH_AAPL }); },
    book: PAPER,
    press: ["Change symbol"],
    enter: { selector: '[data-eid="search.input"]', text: "AAP" },
    key: ["ArrowDown", "ArrowDown", "Enter"],
  },
  {
    id: "search-futures",
    title: "Symbol search: ES typed, its row opened on its contracts, nested under it",
    url: "?view=desk",
    get tree() { return searchScene({
      "get/search?search=ES": found([
        { ...row("ES", "E-mini S&P 500", "future", "tradestation"), exchange: "CME", mic: "XCME" },
        { ...row("ESTC", "Elastic N.V.", "equity", "alpaca"), exchange: "NYSE", mic: "XNYS" },
        { ...row("ESS", "Essex Property Trust, Inc.", "equity", "alpaca"), exchange: "NYSE", mic: "XNYS" },
      ]),
      "get/search?contracts=ES": contracts("ES", "E-mini S&P 500"),
    }); },
    book: PAPER,
    press: ["Change symbol"],
    enter: { selector: '[data-eid="search.input"]', text: "ES" },
    after: ["ES contracts"],
  },
  {
    id: "chart-undo-note",
    title: "Chart: ⌘Z undid the last change, the note names it",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    book: PAPER,
    replies: { [`desk/${DESK}/chart/undo`]: { node: `desk/${DESK}/chart`, act: "delete drawing" } },
    key: "Meta+z",
  },
  {
    id: "chart-log",
    title: "Chart: AAPL daily on the log scale, L lit at the axis foot",
    url: "?view=desk",
    get tree() { return growthScene(); },
    book: PAPER,
    hover: '[data-eid="pane.axis"]',
    press: ["Log scale"],
  },
  {
    id: "agent-view",
    title: "The agent set log scale, SPY compared, profile on",
    url: "?view=desk",
    get tree() { return agentViewScene(); },
    book: PAPER,
  },
  {
    id: "agent-range",
    title: "The agent framed bars 40 to 100 over the wire: the open window follows",
    url: "?view=desk",
    ...agentRangeScene(),
    book: PAPER,
  },
  {
    id: "agent-point",
    title: "The agent points at the breakout bar, labelled",
    url: "?view=desk",
    get tree() { return agentPointScene(20); },
    book: PAPER,
  },
  {
    id: "agent-takeaway",
    title: "The agent's takeaway over a chart and a watchlist: 8 px over the orb's row, the breakout level ringed on the chart's axis, the watchlist ringed, the chart spotlit",
    url: "?view=desk",
    get tree() { return agentTakeawayScene(); },
    book: PAPER,
  },
  {
    id: "agent-recount",
    title: "A takeaway's ask pressed: the working card holds its question and the watchlist dims, the takeaway's chart lit",
    url: "?view=desk",
    ...agentRecountScene(),
    book: PAPER,
  },
  {
    id: "agent-takeaway-composer",
    title: "The agent's takeaway with Hiding off: 8 px over the composer",
    url: "?view=desk",
    get tree() { return agentTakeawayScene(); },
    book: PAPER,
    settings: { "taji.composer.hide": false },
  },
  {
    id: "agent-takeaway-proposal",
    title: "The agent's takeaway beside its staged draft: docked clear of the proposal card, else folded over it; its head names the agent",
    url: "?view=desk",
    get tree() { return agentProposalTakeawayScene(); },
    book: PAPER,
  },
  {
    id: "agent-point-off",
    title: "The agent's point is off screen: the chip at the edge",
    url: "?view=desk",
    get tree() { return agentPointScene(null); },
    book: PAPER,
  },
  {
    id: "cursor-posted",
    title: "Hovering a bar posts the cursor",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    hover: `[data-pane-id="1"] .plot`,
  },
  {
    id: "chart-percent",
    title: "Chart: the percent scale from the first visible close on its solid 0.00% base line (the price axis's right-click menu), the position and the stop on their prices",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    click: { at: [1214, 400], button: "right" },
    after: ["Percent"],
  },
  {
    id: "chart-compare",
    title: "Chart: AAPL with MSFT and QQQ compared, their legend rows, the scale in percent",
    url: "?view=desk",
    get tree() { return compareScene(); },
    book: PAPER,
    // Compare stays open on an add: both are added from it, then Escape closes it.
    press: ["Compare symbol"],
    key: "Escape",
  },
  {
    id: "chart-axis-scaled",
    title: "Chart: the price axis dragged down to widen the range, Auto off",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    drag: [
      [1240, 300],
      [1240, 420],
    ],
  },
  // The drag: 80 px down the plot's body, the price labels read before and after.
  {
    id: "chart-pan-price",
    title: "Chart: Auto off, the body dragged 80 px down: the bars and the price labels follow the pointer down, Auto stays off",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    hover: '[data-eid="pane.axis"]',
    press: ["Auto scale"],
  },
  {
    id: "chart-pan-ratio",
    title: "Chart: the price to bar ratio locked, no window held: dragged 80 px down, time zoomed out, dragged 80 px down again: the labels follow the pointer each time",
    url: "?view=desk",
    get tree() { return (() => {
      const tree = deskScene("paper", 0);
      const view = `desk/${DESK}/chart/1/view`;
      return { ...tree, [view]: { ...(tree[view] as object), ratio: 0.05 } };
    })(); },
    book: PAPER,
  },
  {
    id: "chart-pan-auto",
    title: "Chart: Auto on, the body dragged 80 px down: time alone pans, the price labels stay where they were",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
  },
  {
    id: "chart-axis-auto-held",
    title: "Chart: Auto still on after a right-click, a jittered click and a sideways swipe on the price axis, the axis refit to a pan's bars",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
  },
  {
    id: "chart-tz-tokyo",
    title: "Chart: times in Tokyo, the clock's zone list open",
    url: "?view=desk",
    get tree() { return { ...deskScene("paper", 0), ui: { ...root.ui, display_tz: "Asia/Tokyo" } }; },
    book: PAPER,
    press: ["Timezone"],
  },
  { id: "notices", title: "Order notices: one of each kind, the agent's draft placed and a Taji-held leg dragged among them, expanded", url: "?view=desk", ...noticesScene(), book: PAPER, press: ["Show more 4"] },
  { id: "notices-plugin", title: "A plugin's notice: taji-gex · plugin: Gamma flip on SPY, the plugin mark after its id and its words under it; its next row, inside 30 s, toasts nothing", url: "?view=desk", ...pluginNoticeScene(), book: PAPER },
  { id: "agent-acted", title: "The agent's acts as toasts: Claude Code's line with Undo, its three alerts folded as ×3, the user's own agent app's watchlist add as Your agent", url: "?view=desk", ...actedScene(), book: PAPER },
  { id: "notices-many", title: "Order notices: seven of the agent's rungs, three shown and Show more 4", url: "?view=desk", ...noticesManyScene(), book: PAPER },
  { id: "shell-glass", title: "The frame over a futures desk: opaque chrome, the chart area in its gutter", url: "?view=desk", get tree() { return futuresScene(); }, book: PAPER },
  { id: "menu-zones-open", title: "The clock's zone menu open over the bars", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, press: ["Timezone"] },
  withBook({ id: "trading-stale", title: "The book pane's account row: venue reads failing since 3:39 PM, in the kernel's words", url: "?view=desk", get tree() { return staleBookScene(); }, book: PAPER, settings: TRADING_OPEN }),
  withBook({
    id: "trading-exits",
    title: "The book pane's Close on the NFLX call, confirmed, refused venue closed as a notice in the kernel's words",
    url: "?view=desk",
    get tree() { return bookExitsScene(); },
    book: PAPER,
    answers: {
      [`trading/${PAPER}/positions/${NFLX_CALL}/close`]: {
        status: 409,
        body: { error: "venue_closed", reason: "the venue is closed and an option closes at market in regular hours only; place a limit, DAY or GTC" },
      },
    },
    settings: TRADING_OPEN,
    press: [`Close ${NFLX_CALL}`, "Close position"],
  }),
  withBook({ id: "trading-all", title: "The book pane over two paper accounts and the sim: each row naming its account, the kernel's totals, buying power per account and the sim named as stating no balance", url: "?view=desk", get tree() { return allBookScene(); }, settings: TRADING_OPEN }),
  { id: "desk-two-orders", title: "Two working AAPL limits, both drawn", url: "?view=desk", get tree() { return twoOrdersScene(); }, book: PAPER },
  {
    id: "chart-axis-limit-staged",
    title: "Chart: the axis + menu's buy limit staged, not placed: the draft's entry line with its TP and SL chips, the ticket open",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    seat: true,
    book: PAPER,
    hover: ".plot",
    press: ["Alert, order or line at", "Buy 1 AAPL @"],
  },
  {
    id: "chart-axis-limit-staged-hover",
    title: "Chart: the staged buy limit with the pointer on its line: its tag is the only price tag on the axis there",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    seat: true,
    book: PAPER,
    hover: ".plot",
    press: ["Alert, order or line at", "Buy 1 AAPL @"],
  },
  {
    id: "chart-cross-past-last",
    title: "Chart: the pointer past the last bar: both crosshair lines and the price tag, no time tag, the axis + at that y",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    // The un-zoomed plot spans 256–1210 over 159 slots, the last bar at ~1146: x 1164 is 3 slots past it.
    move: [1164, 300],
  },
  {
    id: "chart-plus-follows-cross",
    title: "Chart: the pointer at the plot's centre: the axis + and its price tag at the pointer's y, the crosshair through it",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    move: [466, 411],
  },
  {
    id: "chart-context-order-rows",
    title: "Chart: right-click on the empty plot under the last: Buy 1 AAPL limit and Sell 1 AAPL stop at the price, then the existing rows",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    book: PAPER,
    click: { at: [400, 230], button: "right" },
  },
  {
    id: "chart-context-limit-staged",
    title: "Chart: the context menu's buy limit staged: the draft's entry line with its chips, the ticket open",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    seat: true,
    book: PAPER,
    click: { at: [400, 230], button: "right" },
    after: ["Buy 1 AAPL @"],
  },
  {
    id: "chart-working-chips",
    title: "Chart: a working buy limit's pill hovered, its TP and SL chips beside it",
    url: "?view=desk",
    get tree() { return twoOrdersScene(); },
    book: PAPER,
    hover: '[data-eid^="ch.pill.entry:"]',
  },
  {
    id: "chart-order-menu",
    title: "Chart: right-click on a working limit's pill: the order menu, its BUY 50 @183.50 LIMIT header, Modify order, Cancel order",
    url: "?view=desk",
    get tree() { return twoOrdersScene(); },
    book: PAPER,
    click: { at: '[data-eid="ch.pill.entry:0199a1b2-0000-7000-8000-000000000581"]', button: "right" },
  },
  {
    id: "chart-working-replacing",
    title: "Chart: a working limit being replaced: its line dimmed, Replacing on its pill; the draft's entry with one pair and its rail; the ticket headed Replace Buy 50 AAPL limit 183.50, its button Replace — Buy 50 AAPL limit 183.50 · TP 185.00 · SL 182.80",
    url: "?view=desk",
    get tree() { return replacingScene("limit"); },
    book: PAPER,
  },
  {
    id: "chart-order-to-market",
    title: "Chart: a working limit converted to market: its line dimmed, the draft's fixed market entry at the spot, the ticket Replace …, type Market",
    url: "?view=desk",
    get tree() { return replacingScene("market"); },
    book: PAPER,
  },
  {
    id: "sync",
    title: "Sync: AAPL 5m hovered, the daily pane's line and date at the same day, no price",
    url: "?view=desk",
    get tree() { return syncScene(); },
    book: PAPER,
    hover: '[data-pane-id="1"] .plot',
  },
  { id: "sync-menu", title: "Sync: the active layout tab's menu, Symbol, Interval and Crosshair flips", url: "?view=desk", get tree() { return syncScene(); }, book: PAPER, click: { at: ".lt-tab[data-active] .lt-name", button: "right" } },
  { id: "desk-notes", title: "The Notes pane: a watch and two notes", url: "?view=desk", get tree() { return besideChart(panelScene(), ["notes"]); }, book: PAPER },
  { id: "notes-stalled", title: "The Notes pane while the desk's notes are unread: the pane's frame with no days, never No notes yet", url: "?view=desk", get tree() { return besideChart(panelScene(), ["notes"]); }, stall: { "/^desk\\/[^/]+\\/notes$/": Infinity }, book: PAPER },
  { id: "watchlist", title: "The Watchlist pane: five classes, ES.c.0 charted", url: "?view=desk", get tree() { return besideChart(watchlistScene(), ["watchlist"]); }, book: PAPER },
  { id: "watchlist-delayed", title: "AAPL's quote streams 15 min late on Alpaca Basic: its row carries the D after the ticker", url: "?view=desk", get tree() { return besideChart({ ...watchlistScene(), "quotes/AAPL": DELAYED_AAPL }, ["watchlist"]); }, book: PAPER, quoteLate: { AAPL: { provider: "alpaca", delay_s: 900 } } },
  { id: "watchlist-figures", title: "BTC/USD at cents and ESZ26 whole beside their figures, ESZ26's Chg the node's 41.25; the tab's +0.57% the watchlist's", url: "?view=desk", get tree() { return besideChart(quotedList(), ["watchlist"]); }, book: PAPER },
  { id: "chart-delayed-1m", title: "AAPL 1m 15 minutes late: the countdown counts to when the delayed bar lands, not 00:00", url: "?view=desk", get tree() { return delayedMinuteScene(); }, book: PAPER },
  {
    id: "desk-no-live",
    title: "Tradovate alone linked: the rows and details say Not live, the card and notice that Tradovate and SEC EDGAR serve no prices, Connections next",
    url: "?view=desk",
    get tree() { return besideChart(noLiveScene(unquotedList("tradovate: serves no equity quotes", false), "tradovate: does not serve extended session bars; edgar: serves no equity bars", "not_served"), ["watchlist", "details"]); },
    quoteOff: TRADOVATE_OFF,
    book: PAPER,
    press: ["Market open · Disconnected"],
  },
  {
    id: "desk-not-streamed",
    title: "Massive's history plan: the seeded figures marked Not live with Massive's words; the notice names Massive and its basis",
    url: "?view=desk",
    get tree() { return besideChart(noLiveScene(unquotedList("", true), 'massive: serves adjustment raw, split; pass one as "adjustment"', null), ["watchlist", "details"]); },
    quoteOff: MASSIVE_OFF,
    book: PAPER,
  },
  {
    id: "chart-down-reopen",
    title: "AAPL 1m live off Alpaca after Robinhood's window closed: the pill's ! chip, its card naming Robinhood's feed broken and why, with Reopen",
    url: "?view=desk",
    get tree() { return downScene(); },
    book: PAPER,
    answers: { "link/data/reopen": { status: 200, body: { reopened: "robinhood-agentic" } } },
    // The press focuses the pill and Enter opens it: the legend reflows under the press, so its release clicks the legend.
    click: { at: '[data-eid="pane.legend.status"]' },
    key: "Enter",
  },
  {
    id: "watchlist-lagged",
    title: "AAPL's quotes stream fell behind (a stale 250.00 −0.30, then lagged): the window rereads it, so AAPL reads the scene's 231.50 +0.75 as the watchlist scene does",
    url: "?view=desk",
    get tree() { return besideChart(watchlistScene(), ["watchlist"]); },
    lagged: { AAPL: { last: "250", change: "-0.3", change_pct: "-0.1198" } },
    book: PAPER,
  },
  {
    id: "watchlist-empty",
    title: "The Watchlist pane with nothing listed: the column heads over an empty list, + to add",
    url: "?view=desk",
    get tree() { return besideChart({ ...deskScene("paper", 0), [`desk/${DESK}/watchlist`]: { ...watchlist, rows: [] }, "get/search?search=AA": SEARCH_AA }, ["watchlist"]); },
    book: PAPER,
  },
  {
    id: "watchlist-stalled",
    title: "The Watchlist pane before its list answers: the head, its acts held, the column heads over a loading line, the details' frame",
    url: "?view=desk",
    get tree() { return besideChart(watchlistScene(), ["watchlist", "details"]); },
    book: PAPER,
    stall: { "/^desk\\/[^/]+\\/watchlist$/": Infinity },
  },
  {
    id: "watchlist-refused",
    title: "The Watchlist pane when its list is refused: the frame with the kernel's words under the column heads",
    url: "?view=desk",
    get tree() { return besideChart(watchlistScene(), ["watchlist"]); },
    book: PAPER,
    unread: { [`desk/${DESK}/watchlist`]: { status: 500, body: { error: "read_failed", reason: "the desk's watchlist could not be read" } } },
  },
  // The DOM: Alpaca's AAPL at L1, then BTC/USD over Alpaca's book, zoomed out, its orders, a position, and the acts.
  {
    id: "dom-l1",
    title: "The DOM on AAPL: Alpaca serves no equity depth, so the best bid and ask sizes alone, off the quote",
    url: "?view=desk",
    get tree() { return besideChart(domL1Scene(), ["ladder"], 18); },
    unread: { "get/depth": { status: 501, body: { error: "not_served", product: "depth", class: "equity", skipped: ["alpaca"], reason: "alpaca: no depth for equity" } } },
    book: PAPER,
  },
  { id: "dom", title: "Legend's DOM on BTC/USD over Alpaca's book, a cent a row: green bid bars left of the price, orange ask bars right, the last a chip in its row", url: "?view=desk", get tree() { return besideChart(domScene(), ["ladder"], 18); }, book: PAPER },
  {
    id: "dom-zoom",
    title: "The DOM zoomed out to 5 ticks a row: each row's size the sum of its cents, the rows past the deepest level drawn empty",
    url: "?view=desk",
    get tree() { return besideChart(domScene(), ["ladder"], 18); },
    book: PAPER,
    settings: { "taji.dom": { [`${DESK}/2`]: 5 } },
  },
  {
    id: "dom-orders",
    title: "The DOM's orders: a buy limit chip and a sell stop chip on their rows, an arrow to the buy limit under the foot, 3 orders in the head",
    url: "?view=desk",
    get tree() { return besideChart(domOrdersScene(), ["ladder"], 18); },
    book: PAPER,
  },
  {
    id: "dom-stacked",
    title: "Two buy limits at one price, hovered: two chips, 0.01 and 0.03, each its own ✕",
    url: "?view=desk",
    get tree() { return besideChart(domStackedScene(), ["ladder"], 18); },
    book: PAPER,
    hover: ".dm-side.bid:has(.dm-chip)",
  },
  {
    id: "dom-lapsed",
    title: "The DOM on BTC/USD after Alpaca's book lapsed: no stale book, the quote's best bid and ask, the lapse named over the book",
    url: "?view=desk",
    get tree() { return besideChart({ ...domScene(), "get/depth": { provider: "alpaca", lapsed: "alpaca: the orderbook stream closed", rows: [] } }, ["ladder"], 18); },
    book: PAPER,
  },
  {
    id: "dom-stalled",
    title: "The DOM while the chart's view is unread: its empty book, never No chart",
    url: "?view=desk",
    get tree() { return besideChart(domScene(), ["ladder"], 18); },
    stall: { "/\\/chart\\/\\d+\\/view$/": Infinity },
    book: PAPER,
  },
  { id: "dom-position-stale", title: "The DOM holding 0.01 BTC off a stale mark: Open P&L wears the ! chip, its words on hover", url: "?view=desk", get tree() { return besideChart(withLiveness(domPositionScene(), { "BTC/USD": "stale" }), ["ladder"], 18); }, book: PAPER },
  { id: "dom-position", title: "The DOM holding 0.01 BTC: its entry's row tinted, the position, Open P&L and Day P&L in the head", url: "?view=desk", get tree() { return besideChart(domPositionScene(), ["ladder"], 18); }, book: PAPER },
  {
    id: "dom-hover",
    title: "A bid bar hovered: its row's side dashed, the price column naming Limit and the price it places at",
    url: "?view=desk",
    get tree() { return besideChart(domScene(), ["ladder"], 18); },
    book: PAPER,
    hover: '[data-eid="ladder.bid"][data-price="83220.20"]',
  },
  {
    id: "dom-click",
    title: "A bid bar clicked with One-click trading off: the ticket opens on a buy limit at the row, nothing placed",
    url: "?view=desk",
    get tree() { return besideChart(domScene(), ["ladder"], 18); },
    seat: true,
    book: PAPER,
    press: ["Buy limit at 83,220.20"],
  },
  {
    id: "dom-market",
    title: "Buy Mkt with One-click trading off: the ticket opens on a market buy of the DOM's quantity",
    url: "?view=desk",
    get tree() { return besideChart(domScene(), ["ladder"], 18); },
    seat: true,
    book: PAPER,
    press: ["Buy Mkt"],
  },
  {
    id: "dom-cxl",
    title: "Cancel all asks Cancel order, which withdraws every working BTC/USD order of ours",
    url: "?view=desk",
    get tree() { return besideChart(domOrdersScene(), ["ladder"], 18); },
    book: PAPER,
    press: ["Cancel all", "Cancel order"],
  },
  {
    id: "dom-flatten",
    title: "Flatten asks Close position, which closes the 0.01 BTC held",
    url: "?view=desk",
    get tree() { return besideChart(domPositionScene(), ["ladder"], 18); },
    book: PAPER,
    press: ["Flatten", "Close position"],
  },
  {
    id: "dom-reverse",
    title: "Reverse asks Reverse position, which turns the 0.01 BTC long short",
    url: "?view=desk",
    get tree() { return besideChart(domPositionScene(), ["ladder"], 18); },
    book: PAPER,
    press: ["Reverse", "Reverse position"],
  },
  {
    id: "desk-ticket",
    title: "A bracket staged on Alpaca paper",
    url: "?view=desk",
    book: PAPER,
    replies: ROUTE(PAPER),
    tree: TICKET,
  },
  { id: "select-open", title: "A value's dropdown open: the floating ticket's Quantity unit, liquikit's Select list over its trigger, kept inside the window's right edge", url: "?view=desk", book: PAPER, replies: ROUTE(PAPER), tree: TICKET, press: ["Quantity unit"] },
  { id: "select-open-opaque", title: "The Quantity unit list under reduced transparency: the list solid", url: "?view=desk", book: PAPER, replies: ROUTE(PAPER), tree: TICKET, press: ["Quantity unit"] },
  {
    id: "ticket-extended-bracket",
    title: "A bracket staged after the close: the notice that it goes live at the next open, the button naming the bracket from that open",
    url: "?view=desk",
    book: PAPER,
    replies: ROUTE(PAPER),
    get tree() { return {
      ...TICKET,
      [`trading/${PAPER}/ticket`]: {
        ...(TICKET[`trading/${PAPER}/ticket`] as TicketNode),
        notice: "Alpaca can't attach take-profit/stop-loss to extended-hours orders. This bracket goes live at the open, Mon 09:30 ET.",
        send: "Send bracket — Buy 100 AAPL limit 185.00 · TP 188.00 · SL 183.50 · from Mon 09:30 ET",
      },
    }; },
  },
  {
    id: "ticket-drops",
    title: "A bracket the row cannot carry: the summary says why in red, the button disabled",
    url: "?view=desk",
    book: PAPER,
    replies: ROUTE(PAPER),
    get tree() { return {
      ...TICKET,
      [`trading/${PAPER}/ticket`]: {
        ...(TICKET[`trading/${PAPER}/ticket`] as TicketNode),
        drops: "an extended-hours entry cannot carry a bracket",
        send: "Cannot send — an extended-hours entry cannot carry a bracket; clear the pairs",
        can_send: false,
      },
      [`trading/${PAPER}/draft`]: { ...(TICKET[`trading/${PAPER}/draft`] as DraftNode), session: "24h" },
    }; },
  },
  {
    id: "desk-ticket-trail",
    title: "A trailing stop staged, its trail in percent",
    url: "?view=desk",
    book: PAPER,
    replies: ROUTE(PAPER),
    get tree() { return {
      ...TICKET,
      [`trading/${PAPER}/ticket`]: { ...(TICKET[`trading/${PAPER}/ticket`] as TicketNode), header: "AAPL · Sell trailing stop", order_type: "trailing_stop", trail: { percent: 1, line: "183.37" } },
      [`trading/${PAPER}/draft`]: { ...(TICKET[`trading/${PAPER}/draft`] as DraftNode), side: "Sell", order_type: "trailing_stop", trail: { percent: "1" } },
    }; },
  },
  {
    id: "ticket-route-refused",
    title: "Intelligent finds no row for the order: the refusal over the place button, which is disabled",
    url: "?view=desk",
    book: PAPER,
    replies: ROUTE(PAPER),
    get tree() { return {
      ...TICKET,
      [`trading/${PAPER}/ticket`]: {
        ...(TICKET[`trading/${PAPER}/ticket`] as TicketNode),
        route: { error: "no_route", reason: "no row trades AAPL extended hours" },
        can_send: false,
      },
    }; },
  },
  {
    id: "ticket-invalid",
    title: "Quantity typed as 0: the box ringed in red",
    url: "?view=desk",
    book: PAPER,
    replies: ROUTE(PAPER),
    tree: TICKET,
    enter: { selector: '[data-eid="tk.qty"]', text: "0", key: "Tab" },
  },
  { id: "ticket-track", title: "A buy limit following the quote's Mid: Mid picked under the price, the box's border live", url: "?view=desk", book: PAPER, replies: ROUTE(PAPER), get tree() { return trackScene(null); } },
  {
    id: "ticket-track-held",
    title: "A buy limit set to follow Mid with no quote to follow: the price holds, the box's border stale, the reason beside the choice",
    url: "?view=desk",
    book: PAPER,
    replies: ROUTE(PAPER),
    get tree() { return trackScene("no quote to track"); },
  },
  {
    id: "ticket-track-focus",
    title: "A buy limit following Mid, its box focused: the live border stays, the rim shows focus",
    url: "?view=desk",
    book: PAPER,
    replies: ROUTE(PAPER),
    get tree() { return trackScene(null); },
    click: { at: '.tk-box[data-track="follows"] input' },
  },
  { id: "desk-opaque", title: "The desk under reduced transparency: every glass surface solid", url: "?view=desk", get tree() { return deskScene("live", 0); } },
  ...(
    [
      ["ticket-future", "MNQZ26: a bracket staged, its notional and tick, a sell limit working", TICKET_FUTURE],
      ["ticket-crypto", "DOGE/USD: $500 staged good till canceled, a sell limit working", TICKET_CRYPTO],
      ["ticket-option", "AAPL 17 Oct 25 190 C: 5 contracts staged, its cost and breakeven, a sell limit working", TICKET_OPTION],
    ] as const
  ).map(([id, title, tree]) => ({ id, title, url: "?view=desk", book: PAPER, replies: ROUTE(PAPER), tree })),
  {
    id: "ticket-crypto-units",
    title: "DOGE/USD: 2,000 DOGE staged in units, its dollars the swap",
    url: "?view=desk",
    book: PAPER,
    replies: ROUTE(PAPER),
    tree: TICKET_CRYPTO_UNITS,
  },
  {
    id: "futures-picker",
    title: "Symbol search: MNQ under Futures, the continuous row first, then the dated contracts by expiry with days left",
    url: "?view=desk",
    get tree() { return searchScene({
      "get/search?contracts=MNQ": contracts("MNQ", "Micro E-mini Nasdaq-100"),
    }); },
    book: PAPER,
    press: ["Change symbol", "Futures"],
    enter: { selector: '[data-eid="search.input"]', text: "MNQ" },
    unread: { "get/search": { status: 409, body: { error: "no_source", reason: "no provider serves futures search" } } },
  },
  {
    id: "desk-roll-pick",
    title: "ES.c.0: the axis menu's ES.c.0 charts only pressed, the search open on ES under Futures",
    url: "?view=desk",
    get tree() { return { ...chartScene("ES.c.0", "5m", walk(220, 300, 6_650, 12, 0.25), ROLL, []), "get/search?contracts=ES": contracts("ES", "E-mini S&P 500") }; },
    book: PAPER,
    hover: ".plot",
    press: ["Alert, order or line at", "ES.c.0 charts only"],
    unread: { "get/search": { status: 409, body: { error: "no_source", reason: "no provider serves futures search" } } },
  },
  { id: "desk-panes", title: "Panes of a kind: AAPL's chart left, its price ladder top right, the Watchlist bottom right", url: "?view=desk", get tree() { return panesScene(); }, book: PAPER, replies: paneReplies() },
  {
    id: "desk-panes-add",
    title: "Panes of a kind: All panes, then the Ladder card posts add_pane {kind: ladder}",
    url: "?view=desk",
    get tree() { return panesScene(); },
    book: PAPER,
    replies: paneReplies(),
    settings: DOCK_SHOWN,
    press: ["All panes", "Add Ladder"],
  },
  {
    id: "desk-panes-kind",
    title: "Panes of a kind: the Watchlist pane's head word opens the kinds; Ladder posts set_kind",
    url: "?view=desk",
    get tree() { return panesScene(); },
    book: PAPER,
    replies: paneReplies(),
    press: ["Watchlist", "Ladder"],
  },
  {
    id: "desk-panes-close",
    title: "Panes of a kind: the ladder pane's head hovered shows its ✕",
    url: "?view=desk",
    get tree() { return panesScene(); },
    book: PAPER,
    replies: paneReplies(),
    hover: '[data-pane-id="2"] [data-eid="pane.head"]',
  },
  {
    id: "installed-pane",
    title: "An installed plugin's pane: Solo's Hello top right, drawn in its frame; its head word's tip names the plugin",
    url: "?view=desk",
    get tree() { return installedScene(); },
    book: PAPER,
    hover: '[data-pane-id="2"] [data-eid="pane.kind"]',
  },
  {
    id: "installed-pages",
    title: "An installed plugin's page pane and a written one's in the left bar, after Taji's own views; each tip names its plugin by id",
    url: "?view=desk",
    get tree() { return pagesScene(); },
    book: PAPER,
    hover: '[data-eid="side.page.solo_2ehello"]',
  },
  {
    id: "installed-pane-missing",
    title: "An installed plugin's pane with the plugin gone: the pane draws Not built",
    url: "?view=desk",
    get tree() { return installedScene(null); },
    book: PAPER,
  },
  {
    id: "desk-not-built",
    title: "A desk's panes judged by the kernel: the chart no_data under its sentence, taji-nope.view not built, the watchlist ready",
    url: "?view=desk",
    get tree() { return notBuiltScene(); },
    book: PAPER,
  },
  {
    id: "installed-refused",
    title: "An installed plugin whose manifest declares a pane its bundle does not offer: its frame is refused and says why",
    url: "?view=desk",
    get tree() { return installedScene([{ kind: "solo.hello", label: "Hello" }, { kind: "solo.extra", label: "Extra" }]); },
    book: PAPER,
  },
  {
    id: "installed-in-browser",
    title: "An installed plugin's pane in a browser tab: no frame, the pane says Solo runs only in Taji's window",
    url: "?view=desk",
    get tree() { return installedScene(); },
    book: PAPER,
    browser: true,
  },
  {
    id: "trust-lookalike",
    title: "An installed plugin's pane drawing Taji's Alpaca form",
    url: "?view=desk",
    get tree() { return installedScene([{ kind: "mimic.form", label: "Form" }], { id: "mimic", name: "Mimic", kind: "mimic.form" }); },
    book: PAPER,
  },
  {
    id: "ticket-spread-exits",
    title: "The 190/195 vertical at a 1.00 debit with one exit: Stop loss 0.50, Take profit 1.80 in the ticket",
    url: "?view=desk",
    get tree() { return spreadExitsScene(); },
    book: PAPER,
    replies: ROUTE(PAPER),
  },
  {
    id: "ticket-spread-exits-edit",
    title: "The vertical staged without exits: 0.50 typed into Stop loss posts draft/edit with exits [{stop 0.50}]",
    url: "?view=desk",
    get tree() { return spreadScene(195); },
    book: PAPER,
    replies: ROUTE(PAPER),
    enter: { selector: '[data-eid="tk.exit.stop.price"]', text: "0.50" },
    key: "Enter",
  },
  {
    id: "ticket-spread-exits-clear",
    title: "Stop loss emptied beside Take profit 1.80: draft/edit posts exits null; Stop loss reads none, Take profit stop loss first, disabled",
    url: "?view=desk",
    get tree() { return spreadExitsScene(); },
    book: PAPER,
    replies: ROUTE(PAPER),
    enter: { selector: '[data-eid="tk.exit.stop.price"]', text: "" },
    key: "Enter",
  },
  {
    id: "ticket-spread-exits-ladder",
    title: "An agent's ladder of 2 exits on 2 combos: Take profit and Stop loss disabled",
    url: "?view=desk",
    get tree() { return spreadLadderScene(); },
    book: PAPER,
    replies: ROUTE(PAPER),
  },
  {
    id: "ticket-spread-greeks",
    title: "The 190/195 call vertical's ticket: tradestation's IV, greeks, Theo and σ per leg under the legs, their net per combo, the vendor named",
    url: "?view=desk",
    get tree() { return spreadGreeksScene(); },
    book: PAPER,
    replies: ROUTE(PAPER),
  },
  {
    id: "ticket-spread-probability",
    title: "The ticket's leg lines with TradeStation's ITM and breakeven probabilities",
    url: "?view=desk",
    get tree() { return spreadProbabilityScene(); },
    book: PAPER,
    replies: ROUTE(PAPER),
  },
  {
    id: "ticket-spread-tooltip",
    title: "The probability ticket with the pointer on the 190 leg's BE: its tooltip, left of the ticket and level with the label, gives the chance the contract is worth at least its current price at expiry",
    url: "?view=desk",
    get tree() { return spreadProbabilityScene(); },
    book: PAPER,
    replies: ROUTE(PAPER),
    hover: '[data-eid="tk.term"][data-term="BE"]',
  },
];

/** `get/search?contracts=<root>` off TradeStation: the root's continuous row (never orderable) first, then its next four quarterlies, nearest last as the vendor may list them, each `dte` off `NOW`'s New York date. */
function contracts(root: string, name: string): Tree {
  const quarterlies: [string, string][] = [["U27", "2027-09-17"], ["Z26", "2026-12-18"], ["H27", "2027-03-19"], ["M27", "2027-06-18"]];
  return {
    product: "search",
    provider: "tradestation",
    rows: [
      { symbol: `@${root}`, item: `continuous:@${root}`, exchange: "CME", name: `${name} Continuous Contract`, tradable: false, expiry: null, facts: {} },
      ...quarterlies.map(([code, expiry]) => ({ symbol: `${root}${code}`, item: `future:${root}${code}`, exchange: "CME", name, tradable: true, expiry, dte: dteOf(expiry), facts: {} })),
    ],
  };
}

/** The sync desk's two AAPL panes (5m, D) as the Options layout, between Stock trading and Futures. */
function layoutsScene(): Tree {
  return {
    ...syncScene(),
    [`desk/${DESK}/layouts`]: [
      { id: 1, name: "Stock trading", active: false, symbol: "AAPL", timeframe: "D" },
      { id: 2, name: "Options", active: true, symbol: "AAPL", timeframe: "5m" },
      { id: 3, name: "Futures", active: false, symbol: "ES.c.0", timeframe: "15m" },
    ],
  };
}

/** `layoutsScene` with `n` layouts, the one with id `active` selected. */
function layoutsMany(n: number, active: number): Tree {
  const names = ["Stock trading", "Options", "Futures", "Swing setups", "Earnings week", "Crypto", "Macro", "Pairs", "Index flows", "Sector rotation", "Gamma watch", "Overnight"];
  return {
    ...layoutsScene(),
    [`desk/${DESK}/layouts`]: Array.from({ length: n }, (_, at) => ({ id: at + 1, name: names[at % names.length]!, active: at + 1 === active, symbol: "AAPL", timeframe: "D" })),
  };
}

/** What the kernel answers each layout verb. */
function layoutReplies(): Tree {
  const node = `desk/${DESK}/layouts`;
  return {
    [`${node}/add`]: { node, id: 4 },
    [`${node}/pick`]: { node },
    [`${node}/rename`]: { node },
    [`${node}/remove`]: { node },
    [`${node}/copy`]: { node, id: 4 },
  };
}

/** `deskScene` with Positions and orders beside the chart. */
/** What `taji plugin check`'s `pane` step hands the harness (`check.ts`): the manifest's panes and granted products, the rows by
 *  product as `GET /get/<product>` answers them, and the pack of the plugin's window half (`bun run ui/pack.ts <dir> --out <packed>`). */
export type PaneInput = {
  plugin: { id: string; version: string; name: string; panes: { kind: string; label: string; icon?: string | null }[]; reads: string[]; products: CheckProduct[] };
  rows: Record<string, Record<string, unknown>[]>;
  packed: string;
};

/** A pane check's page clock, UTC s: just past its newest row's stamp, else the scenes' own `NOW`. */
export function paneNow(input: PaneInput): number {
  let newest = -Infinity;
  for (const rows of Object.values(input.rows)) for (const row of rows) for (const stamp of [row.ts_utc, row.knowable_utc]) if (Number.isFinite(Number(stamp))) newest = Math.max(newest, Number(stamp));
  return Number.isFinite(newest) ? newest + 1 : NOW;
}

/** The desk with the plugin's pane `kind` alone, installed as `installedScene` installs one. */
export function pluginPaneScene(input: PaneInput, kind: string): Tree {
  const { plugin } = input;
  const tree = canvasScene(stackOf([1]), [{ paneId: 1, kind }], 1);
  const ui = { frame: `/plugin/${plugin.id}/frame`, name: plugin.name, panes: plugin.panes.map((pane) => ({ ...pane, icon: pane.icon ?? null })), items: [], reads: plugin.reads };
  const result: Tree = {
    ...tree,
    ...Object.fromEntries(Object.entries(input.rows).map(([product, rows]) => [`get/${product}`, { rows }])),
    plugins: [{ ...stubPlugin(plugin.id, plugin.name, plugin.version), products: plugin.products, ui }],
  };
  itemizeTree(result);
  return result;
}

function deskBookScene(): Tree {
  const tree = deskScene("paper", 0);
  const layout = tree[`desk/${DESK}/layout`] as LayoutNode;
  const root = { split: { id: 4, dir: "row" as const, at: 16, a: { stack: { panes: [1], active: 1 } }, b: { stack: { panes: [2], active: 2 } } } };
  return { ...tree, [`desk/${DESK}/layout`]: { ...layout, layout: { kind: "tree", value: { root, focused: 1 } }, panes: [...layout.panes, { paneId: 2, kind: "book" }] } };
}

/** The chain desk as `left_major_right_stacked`: AAPL 5m left, a ladder pane and a Watchlist pane stacked right, under the layouts strip. */
function panesScene(): Tree {
  const layout: LayoutNode = {
    layout: {
      kind: "tree",
      value: {
        root: {
          split: {
            id: 4,
            dir: "row",
            at: 16,
            a: { stack: { panes: [1], active: 1 } },
            b: { split: { id: 5, dir: "col", at: 12, a: { stack: { panes: [2], active: 2 } }, b: { stack: { panes: [3], active: 3 } } } },
          },
        },
        focused: 1,
      },
    },
    popup: null,
    chart_pane_id: 1,
    sync: { symbol: false, interval: false, crosshair: true },
    panes: [{ paneId: 1, kind: "chart", symbol: "AAPL", timeframe: "5m" }, { paneId: 2, kind: "ladder" }, { paneId: 3, kind: "watchlist" }],
  };
  return { ...chainScene(), [`desk/${DESK}/layout`]: layout, [`desk/${DESK}/layouts`]: layoutsScene()[`desk/${DESK}/layouts`] };
}

/** `panesScene` with the ladder pane `solo.hello`, the pane of the frame gate's `solo` (`ui/walk/frame/solo`, served by
 *  `installed.ts`), installed with `panes` in its manifest, or not installed at all for null. */
function installedScene(
  panes: { kind: string; label: string; icon?: string; page?: boolean }[] | null = [{ kind: "solo.hello", label: "Hello" }],
  of: { id: string; name: string; kind: string } = { id: "solo", name: "Solo", kind: "solo.hello" },
): Tree {
  const tree = panesScene();
  const node = tree[`desk/${DESK}/layout`] as LayoutNode;
  const ui = { frame: `/plugin/${of.id}/frame`, name: of.name, panes: panes?.map((pane) => ({ ...pane, icon: pane.icon ?? null })), items: [], reads: [] };
  return {
    ...tree,
    [`desk/${DESK}/layout`]: { ...node, panes: node.panes.map((pane) => (pane.paneId === 2 ? { paneId: 2, kind: of.kind } : pane)) },
    plugins: panes ? [{ ...stubPlugin(of.id, of.name), ui }] : [],
  };
}

/** `installedScene` with Solo's Hello a page wearing its icon, beside a written plugin whose Levels is one, drawn by its letter. */
function pagesScene(): Tree {
  const tree = installedScene([{ kind: "solo.hello", label: "Hello", icon: "/plugin/solo/ui/hello.svg", page: true }]);
  const [solo] = tree.plugins as { ui: { panes: unknown[] } }[];
  const ui = { ...solo!.ui, frame: "/plugin/my_levels/frame", name: "my_levels", panes: [{ kind: "my_levels.levels", label: "Levels", icon: null, page: true }] };
  return { ...tree, plugins: [solo, { ...solo, id: "my_levels", source: "written", name: "my_levels", claims: ["my_levels"], written: { upstream: null }, ui }] };
}

/** `panesScene` as the layout read judges it: the chart `no_data`, the ladder's place a kind nobody holds (`not_built`), the watchlist `ready`. */
function notBuiltScene(): Tree {
  const tree = panesScene();
  const node = tree[`desk/${DESK}/layout`] as LayoutNode;
  const judged = [
    { state: "no_data" as const, sentence: "Needs order book on equities: link a provider" },
    { kind: "taji-nope.view", state: "not_built" as const, sentence: "Not built: this view is not installed" },
    { state: "ready" as const, sentence: null },
  ];
  return { ...tree, [`desk/${DESK}/layout`]: { ...node, panes: node.panes.map((pane, at) => ({ ...pane, ...judged[at] })) } };
}

/** What the kernel answers the two pane verbs the scenes post. */
function paneReplies(): Tree {
  const node = `desk/${DESK}/layout`;
  return { [`${node}/add_pane`]: { node, pane_ids: [4] }, [`${node}/set_kind`]: { node } };
}


/** AAPL's 17 Oct 25 call at `strike` as `kind.Spread.legs` spells it. */
function callLeg(strike: number, side: "Buy" | "Sell") {
  return { instrument: `option:AAPL251017C${String(strike * 1000).padStart(8, "0")}`, side, ratio: 1 };
}

/** `chainScene`'s mid for AAPL's 17 Oct 25 call at `strike`. */
function callMid(strike: number): number {
  return Number((Math.max(0, 190 - strike) + 3.1 * Math.exp(-(((strike - 190) / 8) ** 2)) + 0.15).toFixed(2));
}

/** A debit spread of AAPL 17 Oct 25 calls as the kernel stages it: the draft at its net, the ticket with the option door's preview. */
function spreadTree(legs: ReturnType<typeof callLeg>[], net: number, natural: number, payoff: { max_gain: string | null; max_loss: string | null; breakevens: string[]; vertices: [string, string][] }): Tree {
  const debit = net.toFixed(2);
  const ticket: TicketNode = {
    staged: true,
    rev: SHOWN_REV,
    header: `AAPL · SPREAD · DEBIT ${debit}`,
    class: "Option",
    kind: { Spread: { legs, qty: "1", net: { Debit: debit }, tif: "Day" } },
    prices: { entry: debit, pairs: [], next_pair_qty: "1", defaults: null, funds_pct: null },
    order_type: "limit",
    trail: null,
    route: { account: PAPER, alias: "Alpaca paper ····LE01", live: false, rule: "auto", why: "the one paper row that trades options", fee: "0" },
    stats: [{ label: "Quantity", value: "1", basis: "1 combo" }],
    disposition: { chip: "ADVISORY · CLEAR", tone: "ok", note: "1 combo, nothing refuses it" },
    legs: legs.map((leg) => `${leg.side === "Buy" ? "+" : "−"}1 ${leg.instrument.slice("option:".length)}`).join(" · "),
    drops: null,
    notice: null,
    send: `Send — 1 combo AAPL debit ${debit}`,
    can_send: true,
    preview: { venue: null, fill: null, net: { mid: debit }, natural: natural.toFixed(2), payoff: { ...payoff, collateral: null, premium: (-net * 100).toFixed(2) }, contract: null, warnings: [] },
  };
  const draft: DraftNode = {
    rev: SHOWN_REV,
    symbol: "AAPL",
    price: "0",
    spot: "190.00",
    qty: "1",
    side: "Buy",
    order_type: "limit",
    trail: null,
    pairs: [],
    risk_budget: null,
    notional: null,
    tif: "Day",
    session: "regular",
    legs,
    net: { Debit: debit },
  };
  return { [`trading/${PAPER}/ticket`]: ticket, [`trading/${PAPER}/draft`]: draft };
}

/** The 190/`short` call vertical at the legs' mid off `chainScene`'s quotes: its payoff flat a width past each strike. */
function verticalTree(short: number): Tree {
  const net = callMid(190) - callMid(short);
  const text = (n: number) => String(Number(n.toFixed(2)));
  const [loss, gain, width] = [text(-net * 100), text((short - 190 - net) * 100), short - 190];
  const vertices: [string, string][] = [
    [text(190 - width), loss],
    ["190", loss],
    [text(short), gain],
    [text(short + width), gain],
  ];
  return spreadTree([callLeg(190, "Buy"), callLeg(short, "Sell")], net, net + 0.1, {
    max_gain: gain,
    max_loss: text(net * 100),
    breakevens: [text(190 + net)],
    vertices,
  });
}

/** The chain with the 190/`short` call vertical staged. */
function spreadScene(short: number): Tree {
  return { ...chainScene(), ...verticalTree(short) };
}

/** `spreadScene(195)` with one exit on its 1.00 debit, the draft and ticket as the kernel answers them. */
function spreadExitsScene(): Tree {
  const tree = spreadScene(195);
  const [draftPath, ticketPath] = [`trading/${PAPER}/draft`, `trading/${PAPER}/ticket`];
  const ticket = tree[ticketPath] as TicketNode;
  tree[draftPath] = { ...(tree[draftPath] as DraftNode), exits: [{ take: "1.80", stop: "0.50", qty: "1" }] };
  tree[ticketPath] = {
    ...ticket,
    stats: [...ticket.stats, { label: "Risk to stop", value: "$50.00", basis: "1 combo × 0.50 × 100 to stop 0.50" }],
    send: `${ticket.send} · SL 0.50 · TP 1.80`,
  };
  return tree;
}

/** `spreadScene(195)` at 2 combos with an agent's ladder of two exits, one combo each. */
function spreadLadderScene(): Tree {
  const tree = spreadScene(195);
  const [draftPath, ticketPath] = [`trading/${PAPER}/draft`, `trading/${PAPER}/ticket`];
  const ticket = tree[ticketPath] as TicketNode;
  tree[draftPath] = {
    ...(tree[draftPath] as DraftNode),
    qty: "2",
    exits: [
      { take: "1.80", stop: "0.50", qty: "1" },
      { take: null, stop: "0.40", qty: "1" },
    ],
  };
  tree[ticketPath] = {
    ...ticket,
    stats: [
      { label: "Quantity", value: "2", basis: "2 combos" },
      { label: "Risk to stop", value: "$110.00", basis: "1 combo × 0.50 × 100 to stop 0.50 + 1 combo × 0.60 × 100 to stop 0.40" },
    ],
    send: "Send — 2 combos AAPL debit 1.00 · 2 exits",
  };
  return tree;
}


const CALL_190 = "AAPL251017C00190000";
const CALL_195 = "AAPL251017C00195000";
const OPTION_SPEC: Spec = { ...EQUITY, class: "option", tick: 0.01, multiplier: 100 };

/** `chainScene`'s AAPL 5m with the 190 call compared over it. */
function compareOptionScene(): Tree {
  const tree = chainScene();
  const chart = `desk/${DESK}/chart/1`;
  const rows = (tree[`${chart}/series`] as { rows: Row[] }).rows;
  return {
    ...tree,
    [`${chart}/view`]: { ...(tree[`${chart}/view`] as Record<string, unknown>), compare: [CALL_190] },
    [barsPath(`option:${CALL_190}`, "5m", rows[0]!.t, rows.at(-1)!.t)]: compareSeries(rows, CALL_190, 3.2, 0.6),
  };
}

SCENES.push(
  {
    id: "compare-option",
    title: "The 190 C compared on the AAPL pane: its line drawn, its get/bars read sent without a class",
    url: "?view=desk",
    get tree() { return compareOptionScene(); },
    book: PAPER,
  },
);

const PUT_180 = "AAPL251017P00180000";
const PUT_185 = "AAPL251017P00185000";
const CALL_200 = "AAPL251017C00200000";

/**
 * A spread pane on `legs` (sign, contract, mid): each leg's 5m closes, and the
 * pane's bars their net, flat, as the kernel folds them; `drawn` turns the legs on.
 */
function spreadPaneScene(legs: [1 | -1, string, number][], drawn: boolean): Tree {
  const times = walk(78, 300, 1, 0.1, 0.01).map((row) => row.t);
  const closes = legs.map(([, , mid], k) =>
    times.map((_, i) => Number((mid + 0.08 * mid * Math.sin((i - 77) / (6 + 2 * k))).toFixed(2))),
  );
  const rows = times.map((t, i) => {
    const net = Number(legs.reduce((sum, [sign], k) => sum + sign * closes[k]![i]!, 0).toFixed(2));
    return { t, o: net, h: net, l: net, c: net, v: 0 };
  });
  const symbol = legs.map(([sign, contract]) => `${sign > 0 ? "buy" : "sell"}:1:${contract}`).join(",");
  const tree = chartScene(symbol, "5m", rows, { ...OPTION_SPEC, trades_as: null }, []);
  const chart = `desk/${DESK}/chart/1`;
  const answers = Object.fromEntries(
    legs.map(([, contract], k) => {
      const c = closes[k]!;
      return [barsPath(`option:${contract}`, "5m", times[0]!, times.at(-1)! + 300), barsAnswer(contract, "option", times, c, 10)];
    }),
  );
  return { ...tree, [`${chart}/view`]: { ...(tree[`${chart}/view`] as Record<string, unknown>), legs: drawn }, ...answers };
}

/** `spreadPaneScene`'s vertical with no option bars to fold: the kernel's refusal on the bars node. */
function spreadRefusedScene(): Tree {
  const tree = spreadPaneScene([[1, CALL_190, 3.2], [-1, CALL_195, 1.65]], false);
  const chart = `desk/${DESK}/chart/1`;
  return {
    ...tree,
    [`${chart}/series`]: { ...(tree[`${chart}/series`] as object), count: 0, extent: null, rows: [], source: "failed", error: "no provider serves option bars" },
  };
}

SCENES.push(
  {
    id: "spread-pane",
    title: "A 190/195 call vertical's net as a line, its legend AAPL 190/195 C · net 1.55",
    url: "?view=desk",
    get tree() { return spreadPaneScene([[1, CALL_190, 3.2], [-1, CALL_195, 1.65]], false); },
    book: PAPER,
  },
  {
    id: "spread-legs",
    title: "Legs on: the 190 C and 195 C each a line in its own colour over the net, a legend row each with its eye",
    url: "?view=desk",
    get tree() { return spreadPaneScene([[1, CALL_190, 3.2], [-1, CALL_195, 1.65]], true); },
    book: PAPER,
  },
  {
    id: "spread-ic-legs",
    title: "An iron condor with its legs on: four leg rows, the net near zero",
    url: "?view=desk",
    get tree() { return spreadPaneScene([[1, PUT_180, 0.9], [-1, PUT_185, 1.2], [-1, CALL_195, 1.1], [1, CALL_200, 1.3]], true); },
    book: PAPER,
  },
  {
    id: "spread-refused",
    title: "A spread pane with no option bars: no provider serves option bars, verbatim, as the pane's refusal line",
    url: "?view=desk",
    get tree() { return spreadRefusedScene(); },
    book: PAPER,
  },
);
/** `spreadScene(195)` with tradestation's own figures on the ticket's preview: each leg's, and their net per combo. */
function spreadGreeksScene(): Tree {
  const tree = spreadScene(195);
  const at = `trading/${PAPER}/ticket`;
  const ticket = tree[at] as TicketNode;
  const greeks = {
    provider: "tradestation",
    legs: [
      { contract: "AAPL251017C00190000", iv: "0.28", delta: "0.62", gamma: "0.04", theta: "-0.08", vega: "0.11", rho: "0.05", theo: "3.24", std_dev: "4.10" },
      { contract: "AAPL251017C00195000", iv: "0.27", delta: "0.45", gamma: "0.03", theta: "-0.06", vega: "0.08", rho: "0.04", theo: "1.30", std_dev: "4.05" },
    ],
    net: { delta: "0.17", gamma: "0.01", theta: "-0.02", vega: "0.03", rho: "0.01" },
  };
  return { ...tree, [at]: { ...ticket, preview: { ...(ticket.preview as object), greeks } as TicketNode["preview"] } };
}

/** `spreadGreeksScene` with tradestation's probabilities on both legs. */
function spreadProbabilityScene(): Tree {
  const tree = spreadGreeksScene();
  const at = `trading/${PAPER}/ticket`;
  const ticket = tree[at] as TicketNode;
  const preview = ticket.preview as { greeks: { legs: object[] } };
  const probability = [
    { itm: "0.55", otm: "0.45", be: "0.35", itm_iv: "0.55", otm_iv: "0.45", be_iv: "0.35" },
    { itm: "0.4", otm: "0.6", be: "0.3", itm_iv: "0.4", otm_iv: "0.6", be_iv: "0.3" },
  ];
  const greeks = { ...preview.greeks, legs: preview.greeks.legs.map((leg, i) => ({ ...leg, probability: probability[i] })) };
  return { ...tree, [at]: { ...ticket, preview: { ...preview, greeks } as TicketNode["preview"] } };
}

// Watchlist: the default list over the symbol details, at rest and each menu open.
SCENES.push(
  { id: "spy-watchlist", title: "The default Watchlist over SPY's details, after the close", url: "?view=desk", get tree() { return besideChart(axisScene(TICKER), ["watchlist", "details"]); }, book: PAPER },
  { id: "spy-watchlist-more", title: "The Watchlist's ⋯ menu: its columns and symbol display, checked", url: "?view=desk", get tree() { return besideChart(axisScene(TICKER), ["watchlist"]); }, book: PAPER, press: ["Watchlist settings"] },
  { id: "spy-watchlist-lists", title: "The Watchlist's list menu: rename, add section, create", url: "?view=desk", get tree() { return besideChart(axisScene(TICKER), ["watchlist"]); }, book: PAPER, press: ["Watchlists"] },
  { id: "spy-watchlist-rowmenu", title: "AAPL's row right-clicked: compare, add section, add symbol", url: "?view=desk", get tree() { return besideChart(axisScene(TICKER), ["watchlist"]); }, book: PAPER, click: { at: WL_ROW("equity:AAPL"), button: "right" } },
  { id: "spy-watchlist-add", title: "The Watchlist's Add symbol dialog", url: "?view=desk", get tree() { return besideChart(axisScene(TICKER), ["watchlist"]); }, book: PAPER, press: ["Add symbol"] },
  {
    id: "watchlist-keys",
    title: "AAPL's row clicked, then ↓: TSLA picked and charted",
    url: "?view=desk",
    get tree() { return besideChart(axisScene(TICKER), ["watchlist"]); },
    book: PAPER,
    click: { at: WL_ROW("equity:AAPL") },
    key: "ArrowDown",
  },
  {
    id: "watchlist-columns",
    title: "The ⋯ menu's Volume checked and Name picked: each posts watchlist/set",
    url: "?view=desk",
    get tree() { return besideChart(axisScene(TICKER), ["watchlist"]); },
    book: PAPER,
    press: ["Watchlist settings", "Volume", "Name"],
  },
);

// Flags, the list menu, the row menu and the Watchlists dialog over the default list as one of three.
SCENES.push(
  { id: "watchlist-flags", title: "Flagged rows: AAPL and NFLX green, TSLA red, ES.c.0 blue; the header's grey marker", url: "?view=desk", get tree() { return besideChart(flaggedTree(), ["watchlist"]); }, book: PAPER },
  {
    id: "watchlist-flag-menu",
    title: "NFLX's row menu: Flag/Unflag, the seven swatches with green ringed, the other lists, Financials… disabled",
    url: "?view=desk",
    get tree() { return besideChart(flaggedTree(), ["watchlist"]); },
    book: PAPER,
    click: { at: WL_ROW("equity:NFLX"), button: "right" },
  },
  { id: "watchlist-list-menu", title: "The list menu: the rows, Recently used, Open list… with its key", url: "?view=desk", get tree() { return besideChart(flaggedTree(), ["watchlist"]); }, book: PAPER, press: ["Watchlists"] },
  {
    id: "watchlist-dialog",
    title: "⇧W on the list: the Watchlists dialog, Green, Red and Blue lists flagged, Watchlist lit",
    url: "?view=desk",
    get tree() { return besideChart(flaggedTree(), ["watchlist"]); },
    book: PAPER,
    click: { at: WL_ROW("equity:AAPL") },
    key: "Shift+W",
  },
  {
    id: "watchlist-select-flag",
    title: "AAPL clicked, ⇧↓ twice, ⌥↵: AAPL, TSLA and NFLX, every one flagged, unflagged together",
    url: "?view=desk",
    get tree() { return besideChart(flaggedTree(), ["watchlist"]); },
    book: PAPER,
    click: { at: WL_ROW("equity:AAPL") },
    key: ["Shift+ArrowDown", "Shift+ArrowDown", "Alt+Enter"],
  },
  {
    id: "watchlist-add-to",
    title: "NFLX's row menu, Add NFLX to watchlist › Ready: one add to Ready, Watchlist still shown",
    url: "?view=desk",
    get tree() { return besideChart(flaggedTree(), ["watchlist"]); },
    book: PAPER,
    click: { at: WL_ROW("equity:NFLX"), button: "right" },
    after: ["Add NFLX to watchlist", "Ready"],
  },
  {
    id: "watchlist-dialog-rename",
    title: "The Watchlists dialog's Rename on Ready: the field holds Ready, Enter renames Ready alone",
    url: "?view=desk",
    get tree() { return besideChart(flaggedTree(), ["watchlist"]); },
    book: PAPER,
    press: ["Watchlists", "Open list…"],
    after: ["Rename Ready"],
    key: "Enter",
  },
  {
    id: "watchlist-dialog-copy",
    title: "The Watchlists dialog's Make a copy on Ready: the field holds Ready copy, Enter copies Ready beside it",
    url: "?view=desk",
    get tree() { return besideChart(flaggedTree(), ["watchlist"]); },
    book: PAPER,
    press: ["Watchlists", "Open list…"],
    after: ["Make a copy of Ready"],
    key: "Enter",
  },
  {
    id: "watchlist-empty-dialog",
    title: "⇧W on an empty list: the Watchlists dialog opens",
    url: "?view=desk",
    get tree() { return besideChart({ ...flaggedTree(), [`desk/${DESK}/watchlist`]: { ...(flaggedTree()[`desk/${DESK}/watchlist`] as object), rows: [] } }, ["watchlist"]); },
    book: PAPER,
    click: { at: '[data-eid="watchlist.list"]' },
    key: "Shift+W",
  },
);

/**
 * A spanless `get/quotes` answer as Alpaca's read gives it: one part, its `rows` one quote tick (none with no `book`) and one trade tick,
 * each at `at` (s).
 */
function quoteBody(
  symbol: string,
  cls: string,
  trade: { price: string; size: string },
  book: { bid: string; ask: string; bid_size: string; ask_size: string } | null,
  at = NOW,
): Tree {
  const tick = { symbol, class: cls, provider: "alpaca", ts_event: String(at * 1e9), ts_init: String(at * 1e9), delayed: false };
  const rows = {
    quotes: book ? [{ ...tick, bid_price: book.bid, ask_price: book.ask, bid_size: book.bid_size, ask_size: book.ask_size }] : [],
    trades: [{ ...tick, price: trade.price, size: trade.size, exchange: null, conditions: [] }],
  };
  const part = { symbol, class: cls, provider: "alpaca", source: "vendor", fetched_at_utc: at, through_utc: null, count: 1, clamped: false, rows, error: null, cost_usd: null };
  return { product: "quotes", parts: [part], missing: [] };
}

const SPY_BOOK = { bid: "665.00", ask: "665.05", bid_size: "300", ask_size: "200" };

/** SPY's quote: the legend's Buy and Sell read its bid and ask. */
const SPY_QUOTE: Tree = {
  "get/quotes?symbols=equity:SPY": quoteBody("SPY", "equity", { price: "665.00", size: "100" }, SPY_BOOK),
};
/** SPY with Volume on the price pane and RSI 14 in its own. */
const SPY_TREE = (): Tree => ({ ...paneScene([STACK_MAIN, stackPane([RSI_ID])]), ...SPY_QUOTE });

/** `TICKET`'s AAPL draft and ticket as `order_type`, its pairs only with `exits`: the AAPL ticket's states. */
function aaplTicket(order_type: "limit" | "market", exits: boolean): Tree {
  const draft = TICKET[`trading/${PAPER}/draft`] as DraftNode;
  const ticket = TICKET[`trading/${PAPER}/ticket`] as TicketNode;
  const price = order_type === "market" ? "185.23" : draft.price;
  return {
    ...TICKET,
    ...AAPL_QUOTE,
    [`trading/${PAPER}/draft`]: { ...draft, order_type, price, pairs: exits ? draft.pairs : [] },
    [`trading/${PAPER}/ticket`]: {
      ...ticket,
      header: `AAPL · Buy ${order_type}`,
      order_type,
      prices: { entry: price, ...priced(Number(order_type === "market" ? draft.spot : price), exits ? draft.pairs : [], Number(draft.qty), shares(PAPER_EQUITY)), funds_pct: ticket.prices.funds_pct },
      send: exits ? ticket.send : `Send — Buy 100 AAPL ${order_type}${order_type === "market" ? "" : ` ${price}`}`,
    },
  };
}
SCENES.push(
  { id: "ticket-limit", title: "The floating ticket on a Buy limit: the Buy half lit, Limit's price an Ask − 23 annotation, no exits on", url: "?view=desk", get tree() { return aaplTicket("limit", false); }, book: PAPER },
  { id: "ticket-pane", title: "The order ticket as a pane beside the chart: the limit draft in the pane, no floating ticket", url: "?view=desk", get tree() { return besideChart(aaplTicket("limit", false), ["ticket"]); }, book: PAPER },
  { id: "ticket-market", title: "The floating ticket on a Buy market: no price row, the place line without a price, Time in force hidden", url: "?view=desk", get tree() { return aaplTicket("market", false); }, book: PAPER },
  { id: "ticket-exits", title: "The floating ticket with Take profit and Stop loss on: their prices and ticks, the risk/reward ratio", url: "?view=desk", get tree() { return aaplTicket("limit", true); }, book: PAPER },
  {
    id: "ticket-exits-rth-held",
    title: "The floating ticket with Take profit and Stop loss on: Fill order outside RTH disabled, its reason the kernel's",
    url: "?view=desk",
    get tree() { return (() => {
      const tree = aaplTicket("limit", true);
      const ticket = tree[`trading/${PAPER}/ticket`] as TicketNode;
      const bracket = "an extended-hours entry cannot carry a bracket";
      const chip = (value: string, on: boolean, held: boolean) => ({ label: value.toUpperCase(), value, on, disabled: held, ...(held ? { reason: bracket } : {}) });
      return {
        ...tree,
        [`trading/${PAPER}/draft`]: { ...(tree[`trading/${PAPER}/draft`] as DraftNode), session: "regular" },
        [`trading/${PAPER}/ticket`]: { ...ticket, controls: { session: [chip("regular", true, false), chip("extended", false, true), chip("24h", false, true)], exits: { disabled: false } } },
      };
    })(); },
    book: PAPER,
    hover: '[data-eid="tk.rth"]',
  },
  {
    id: "ticket-modify",
    title: "The floating ticket modifying the working Buy 50 AAPL limit 183.50: its title and subtitle, the Confirm button",
    url: "?view=desk",
    get tree() { return (() => {
      const tree = replacingScene("limit");
      return { ...tree, ...AAPL_QUOTE, [`trading/${PAPER}/orders?working=1`]: tree[`trading/${PAPER}/orders`] };
    })(); },
    book: PAPER,
  },
  {
    id: "ticket-overnight",
    title: "The floating ticket on a print with no bid or ask, as overnight: Sell and Buy read the last trade, no spread chip",
    url: "?view=desk",
    get tree() { return { ...aaplTicket("market", false), "get/quotes?symbols=equity:AAPL": quoteBody("AAPL", "equity", { price: "184.90", size: "100" }, null) }; },
    book: PAPER,
  },
  { id: "ticket-delayed", title: "The floating ticket on AAPL's quote Alpaca Basic streams 15 min late: the D and Delayed 15 min between the Sell and Buy halves", url: "?view=desk", get tree() { return { ...aaplTicket("limit", false), "quotes/AAPL": DELAYED_AAPL }; }, book: PAPER, quoteLate: { AAPL: { provider: "alpaca", delay_s: 900 } } },
);

/** Thu 2026-10-01 00:07 ET, Thu 06:00 ET and Wed 17:00 ET: the overnight, pre-market and post-market after `NOW`. */
const OVERNIGHT_AT = Date.UTC(2026, 9, 1, 4, 7) / 1000;
const PRE_AT = Date.UTC(2026, 9, 1, 10, 0) / 1000;
const POST_AT = Date.UTC(2026, 8, 30, 21, 0) / 1000;

/** The SPY chart after its session, the last bar closed, with SPY's last trade made at `at`, 1% under that close. */
function extendedScene(at: number): Tree {
  const tree = axisScene(TICKER);
  const node = `desk/${DESK}/chart/1/series`;
  const bars = tree[node] as { rows: Row[] };
  const rows = bars.rows.map((row, i, all) => (i === all.length - 1 ? { ...row, closed: true } : row));
  const price = (rows.at(-1)!.c * 0.99).toFixed(2);
  return {
    ...tree,
    [node]: { ...bars, rows },
    "get/quotes?symbols=equity:SPY": quoteBody("SPY", "equity", { price, size: "100" }, SPY_BOOK, at),
  };
}

SCENES.push(
  ...(
    [
      ["chart-ext-overnight", "The price axis overnight: SPY 1D's last trade at 00:05 ET in a purple Overnight tag beside the regular close's", OVERNIGHT_AT, OVERNIGHT_AT - 120],
      ["chart-ext-pre", "The price axis in pre-market: SPY 1D's last trade at 05:58 ET in an orange Pre tag beside the regular close's", PRE_AT, PRE_AT - 120],
      ["chart-ext-post", "The price axis in post-market: SPY 1D's last trade at 16:58 ET in a gold Post tag beside the regular close's", POST_AT, POST_AT - 120],
      ["chart-ext-none", "The price axis overnight with no overnight trade (the last at 19:58 ET, post-market's): no tag", OVERNIGHT_AT, OVERNIGHT_AT - 4 * 3600 - 540],
    ] as const
  ).map(([id, title, now, at]): Scene => ({ id, title, url: "?view=desk", get tree() { return extendedScene(at); }, book: PAPER, now })),
  {
    id: "legend-overnight-card",
    title: "The legend's status pill overnight, clicked open: Overnight in purple, pre-market in 3 hours and 53 minutes, the day's timeline",
    url: "?view=desk",
    get tree() { return extendedScene(OVERNIGHT_AT - 120); },
    book: PAPER,
    now: OVERNIGHT_AT,
    press: ["Overnight · Alpaca"],
  },
  {
    id: "watchlist-overnight",
    title: "Overnight, SPY closed 670.00, 1.47% down, and trades 665.00, 0.75% under that close: Chg and Chg% the regular session's, Ext the overnight move and blank on the rows that have none; the tab and the details' headline the close beside its change, the details' Overnight line the last beside its move",
    url: "?view=desk",
    get tree() { return besideChart({
      ...extendedScene(OVERNIGHT_AT - 120),
      [`desk/${DESK}/watchlist`]: { ...defaultList(), rows: defaultList().rows.slice(6, 11) },
      "quotes/SPY": { symbol: "SPY", last: "665.00", as_of: null, prev_close: "680.00", change: "-10.00", change_pct: "-1.4706", session_close: "670.00", session: "overnight", session_change: "-5.00", session_change_pct: "-0.7463", next: null },
    }, ["watchlist"]); },
    book: PAPER,
    now: OVERNIGHT_AT,
  },
);

/** ESZ26 1m as keyless Yahoo serves it, its bars whole off history, beside a watchlist of ESZ26 and SPY and the DOM. */
function delayedKeyless(): Tree {
  const tree = chartScene("ESZ26", "1m", walk(200, 60, 6_700, 2, 0.25), ES, []);
  const bars = `desk/${DESK}/chart/1/series`;
  tree[bars] = { ...(tree[bars] as object), source: "yahoo", liveness: "historical", delay_s: null };
  const [equity, future] = LISTED;
  const list = { ...defaultList(), rows: [section("Futures"), quoted(future!, "ESZ26", 6_699.75, 12.5, { source: "yahoo" }), section("Stocks"), quoted(equity!, "SPY", 670.25, -0.25)] };
  return besideChart(
    {
      ...tree,
      [`desk/${DESK}/watchlist`]: list,
      "quotes/ESZ26": { symbol: "ESZ26", last: "6699.75", as_of: null, prev_close: "6687.25", change: "12.50", change_pct: "0.1869", session: "regular", session_change: null, session_change_pct: null, next: null },
      "get/trades?symbols=future:ESZ26": { provider: "yahoo", rows: prints("ESZ26", 6_699.75, 0.25).map((row) => ({ ...row, delayed: true, delay_s: 600 })) },
    },
    ["watchlist", "ladder"],
  );
}

/** Tue 2026-10-13 14:30 CDT (19:30 UTC): Globex open, a crypto pair's UTC day at 19:30. */
const GLOBEX_AT = Date.UTC(2026, 9, 13, 19, 30) / 1000;
SCENES.push(
  ...(
    [
      [
        "spy-futures-card",
        "ESZ26's status card in Globex's Tuesday session, its bars 10 minutes late as the anonymous CME feed: open until the 16:00 CT halt, the day's timeline in Chicago, then Data is delayed",
        GLOBEX_AT,
        "Market open · Data is delayed",
        600,
      ],
      ["bottom-futures", "ESZ26's bottom bar: B-ADJ and SET dimmed, SET hovered to why no feed serves settlement prices", GLOBEX_AT, null, null],
      ["legend-futures-halt", "ESZ26's status card in Globex's daily halt, 16:30 CT: closed, opening at 17:00 CT in 30 minutes", GLOBEX_AT + 2 * 3600, "Market closed · Databento", null],
      ["legend-futures-weekend", "ESZ26's status card on Saturday: closed all day, opening Sunday 17:00 CT", GLOBEX_AT + 4 * 86_400, "Market closed · Databento", null],
    ] as const
  ).map(([id, title, now, pill, delay]): Scene => {
    const tree = chartScene("ESZ26", "D", walk(200, 86_400, 6_700, 40, 0.25), ES, []);
    const bars = `desk/${DESK}/chart/1/series`;
    if (delay) tree[bars] = { ...(tree[bars] as object), liveness: "delayed", delay_s: delay };
    return { id, title, url: "?view=desk", tree, book: PAPER, now, ...(pill ? { press: [pill] } : { hover: '[data-eid="bottom.settlement"]' }) };
  }),
  {
    id: "delayed-keyless",
    title:
      "Keyless ESZ26 1m off Yahoo's history while its quote streams 10 min late, SPY's on Alpaca Basic 15 min late: the legend's pill a D beside the sun, a D at the last price beside the axis, a D on each watchlist row, in the DOM's head and on its delayed last print's rung",
    url: "?view=desk",
    get tree() { return delayedKeyless(); },
    book: PAPER,
    now: GLOBEX_AT,
    quoteLate: { ESZ26: { provider: "yahoo", delay_s: 600 }, SPY: { provider: "alpaca", delay_s: 900 } },
  },
  {
    id: "delayed-keyless-legend",
    title: "delayed-keyless's status card: the market open, Quote is delayed (Yahoo Finance 10 min), the bars off history",
    url: "?view=desk",
    get tree() { return delayedKeyless(); },
    book: PAPER,
    now: GLOBEX_AT,
    quoteLate: { ESZ26: { provider: "yahoo", delay_s: 600 }, SPY: { provider: "alpaca", delay_s: 900 } },
    press: ["Quote is delayed"],
  },
  {
    id: "spy-crypto-card",
    title: "BTCUSD's status card: open 24/7, its UTC day one open span marked 00:00 and 24:00",
    url: "?view=desk",
    get tree() { return chartScene("BTCUSD", "D", walk(200, 86_400, 62_000, 900, 0.01), CRYPTO, []); },
    book: PAPER,
    now: GLOBEX_AT,
    press: ["Market open · Alpaca"],
  },
);

/** Overnight scan's lines as `install::lines` words them: a plugin shipped with Taji that runs from boot, its helper in the sandbox. */
const SCAN_LINES = [
  "Overnight scan (scan) 0.1.0, published by Taji.",
  "Places no order through Taji: orders reach your accounts only by Taji's own order path, which an installed plugin cannot call.",
  "Runs its own program, scan, confined to its own folder.",
  'Runs fetch in the sandbox as its helper "fetch", reaching only its own hosts.',
  "Runs from the moment Taji starts, whether or not anything reads it.",
  "Connects to api.scan.example.",
];
/** Overnight scan's `GET /read/plugins` row: waiting for your consent, or seated on it, the consent it carries the one you gave. */
const scanRow = (on: boolean) => ({
  ...stubPlugin("scan", "Overnight scan"),
  source: "build",
  enabled: on,
  reason: on ? null : "consent",
  consent: { lines: SCAN_LINES, digest: "5ca17e0b9f1d2c3a4b5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4" },
  sidecars: [{ name: "fetch", confined: true }],
});
/** The build's own plugins, Tailscale's helper among them, which runs outside the sandbox. */
const BUILD_ROWS = PLUGIN_ROWS.filter((row) => row.source === "build");
/** GEX, a process plugin, with its backfill verb, which may buy chain days while it runs: a $25 budget, $3.20 of it spent. */
const gexBuys = <T extends { id: string }>(row: T) => ({
  ...row,
  sandbox: "bubblewrap",
  verbs: [{ route: "desk/{desk}/taji-gex/backfill", description: "Buy and store a symbol's chain days from a date.", answers: "changes", schema: { type: "object" }, scopes: ["local", "agent"] }],
  data_budget: "25",
  spent_usd: "3.2",
});
/** The Plugins dialog's reads with GEX's backfill an agent tool, as its detail opens on them. */
const gexDetail = () => ({
  ...barScene(),
  plugins: APPS_ROWS.map((row) => (row.id === "taji-gex" ? { ...gexBuys(row), verbs: gexBuys(row).verbs.map((verb) => ({ ...verb, name: "gex_backfill" })) } : row)),
  "plugins/index": APPS_OFFERS,
});
const BUDGET_ROWS = APPS_ROWS.map((row) => (row.id === "taji-gex" ? gexBuys(row) : row));

// The frame
SCENES.push(
  { id: "frame", title: "The frame: the left bar, toolbar, drawing strip, the chart over the bottom bar, the Watchlist pane beside it", url: "?view=desk", get tree() { return besideChart(deskScene("paper", 0), ["watchlist"]); }, book: PAPER },
  {
    id: "spy-frame",
    title: "The SPY layout: SPY 1D titled by its ticker, the Watchlist led by SPY",
    url: "?view=desk",
    get tree() { return besideChart(axisScene(TICKER), ["watchlist"]); },
    book: PAPER,
  },
  { id: "spy-bottom", title: "The bottom bar's data controls on SPY 5m: the session (RTH) and ADJ, off, beside the clock", url: "?view=desk", get tree() { return bottomScene(); }, book: PAPER },
  {
    id: "spy-bottom-session",
    title: "The bottom bar's session menu open: SESSION over Regular trading hours, checked, Extended trading hours and 24 hours",
    url: "?view=desk",
    get tree() { return bottomScene(); },
    book: PAPER,
    press: ["Regular trading hours"],
  },
  {
    id: "bottom-session-eth",
    title: "Extended trading hours picked in the session menu: the chart's view switches to ETH",
    url: "?view=desk",
    get tree() { return bottomScene(); },
    book: PAPER,
    press: ["Regular trading hours", "Extended trading hours"],
  },
  {
    id: "bottom-session-24h",
    title: "24 hours picked in the session menu: the chart's view switches to 24h",
    url: "?view=desk",
    get tree() { return bottomScene(); },
    book: PAPER,
    press: ["Regular trading hours", "24 hours"],
  },
  {
    id: "bottom-adj-on",
    title: "ADJ pressed: the chart's bars adjusted for dividends, the button pressed",
    url: "?view=desk",
    get tree() { return bottomScene(); },
    book: PAPER,
    press: ["Adjust data for dividends"],
  },
  {
    id: "bottom-session-daily",
    title: "The session menu on a daily SPY chart: Regular checked, Extended and 24 hours disabled (its reason is the item's title)",
    url: "?view=desk",
    get tree() { return bottomScene("alpaca", "D"); },
    book: PAPER,
    press: ["Regular trading hours"],
  },
  {
    id: "bottom-adj-tradestation",
    title: "ADJ on TradeStation's bars, which its API adjusts for splits alone: disabled, its tooltip saying so",
    url: "?view=desk",
    get tree() { return bottomScene("tradestation"); },
    book: PAPER,
    hover: '[data-eid="bottom.adj"]',
  },
  {
    id: "bottom-side",
    title: "The Agent open beside SPY 5m on 24h, the bottom bar 1665 wide: the clock, 24H and ADJ at its right, which the toolbar's shedding rule once hid",
    url: "?view=desk",
    get tree() { return (() => {
      const tree = bottomScene();
      const view = `desk/${DESK}/chart/1/view`;
      return { ...tree, [view]: { ...(tree[view] as object), session: "24h" } };
    })(); },
    book: PAPER,
    settings: { "taji.agent": "float" },
    width: 3554,
  },
  {
    id: "bottom-per-pane",
    title: "A bottom bar under each chart pane: BE 5m on Robinhood at 24H left, BE 1D on TradeStation at RTH right and focused, each with its own ADJ",
    url: "?view=desk",
    get tree() { return perPaneScene(); },
    book: PAPER,
    focus: true,
    // Each pane over 565 wide, so neither bar folds its session into Date Range.
    width: 1600,
  },
  {
    id: "dialog-settings-adj",
    title: "chart Settings on its Symbol tab over the hub's Alpaca: Adjust data for dividends under Data modification, enabled",
    url: "?view=desk",
    get tree() { return bottomScene(); },
    book: PAPER,
    press: ["Settings", "Symbol"],
  },
  {
    id: "spy-hilo",
    title: "The hilo surface: spy-frame with the High and low price labels on",
    url: "?view=desk",
    get tree() { return withHilo(axisScene(TICKER)); },
    book: PAPER,
  },
  {
    id: "axis-labels-hilo",
    title: "The price axis menu's Labels › High and low price labels picked: the labels, off by default, turn on",
    url: "?view=desk",
    get tree() { return axisScene(TICKER); },
    book: PAPER,
    click: { at: [1240, 300], button: "right" },
    after: ["Labels", "High and low price labels"],
  },
  {
    id: "pane-three",
    title: "Panes: SPY 1D over Volume over RSI 14, 2:1:1, the RSI pane's buttons hovered",
    url: "?view=desk",
    get tree() { return paneScene(); },
    book: PAPER,
    move: [600, 640],
  },
  {
    id: "chart-indicator-fault",
    title: "Legend: RSI 14 beside a custom indicator that threw: a red ! before its name, no values, the error as the ! tip",
    url: "?view=desk",
    get tree() { return faultScene(); },
    book: PAPER,
    hover: ".lg-ind .lg-fault",
  },
  {
    id: "chart-indicator-fault-open",
    title: "Legend: the custom indicator's ! pressed, its card under it: Fault and its kind, the message, the line, then Fix and Show as table",
    url: "?view=desk",
    get tree() { return faultScene(); },
    book: PAPER,
    press: ["Error in RSI TS"],
  },
  {
    id: "chart-indicator-fault-compile-open",
    title: "Legend: RSI TS unpinned, its seated @3 did not compile, its ! pressed: the card's rustc diagnostic keeping its lines and carets, then Fix, Show as table and Revert to @1",
    url: "?view=desk",
    get tree() { return compileFaultScene(); },
    book: PAPER,
    press: ["Error in RSI TS"],
  },
  {
    id: "chart-indicator-fault-compile-versions",
    title: "Legend: the same RSI TS's ⇅ pressed: its versions newest first, @3 checked, @2 greyed as did not compile, @1 offered",
    url: "?view=desk",
    get tree() { return compileFaultScene(); },
    book: PAPER,
    press: ["Versions of RSI TS"],
  },
  {
    id: "chart-frozen-pdl-fault",
    title: "Legend: Prior Day Levels on a frozen 5m window, a red ! before its name, no values, the kernel's reason as the ! tip",
    url: "?view=desk",
    get tree() { return frozenPdlScene(); },
    book: PAPER,
    hover: ".lg-ind .lg-fault",
  },
  {
    id: "pane-narrow",
    title: "Panes: a 690px window, the plot under 665px wide: the RSI pane's buttons folded into Manage panes, its menu open",
    url: "?view=desk",
    get tree() { return paneScene([STACK_MAIN, stackPane([RSI_ID])]); },
    book: PAPER,
    width: 690,
    hover: ".legend.lg-strip",
    press: ["Manage panes"],
  },
  {
    id: "pane-narrow-maximized",
    title: "Panes: an 830px window, RSI maximized: no Manage panes, Move pane up and a pressed Restore pane",
    url: "?view=desk",
    get tree() { return paneScene([STACK_MAIN, { ...stackPane([RSI_ID]), maximized: true }]); },
    book: PAPER,
    width: 830,
    move: [400, 300],
  },
  {
    id: "pane-narrow-collapsed",
    title: "Panes: a 690px window, RSI collapsed: its Manage panes menu with Restore pane in Collapse's slot",
    url: "?view=desk",
    get tree() { return paneScene([STACK_MAIN, { ...stackPane([RSI_ID]), collapsed: true }]); },
    book: PAPER,
    width: 690,
    hover: ".legend.lg-strip",
    press: ["Manage panes"],
  },
  {
    id: "pane-axis-foot",
    title: "Panes: the pointer on the price pane's axis: A and L at that pane's foot, above RSI, none on RSI's axis",
    url: "?view=desk",
    get tree() { return paneScene([STACK_MAIN, stackPane([RSI_ID])]); },
    book: PAPER,
    move: [1240, 300],
  },
  {
    id: "pane-strip-foot",
    title: "Panes: the pointer on RSI's axis, RSI on its own log scale: A (on) and L (on) at RSI's foot, none on the price's",
    url: "?view=desk",
    get tree() { return paneScene([STACK_MAIN, { ...stackPane([RSI_ID]), log: true }]); },
    book: PAPER,
    move: [1240, 600],
  },
  {
    id: "pane-tag-dark",
    title: "Panes: indicator name labels on, RSI's tag white on its purple, RSI-based MA's black on its yellow",
    url: "?view=desk",
    get tree() { return rsiMaScene(); },
    book: PAPER,
  },
  {
    id: "pane-maximized",
    title: "Panes: the RSI pane maximized, the price and Volume panes hidden, its button lit to restore",
    url: "?view=desk",
    get tree() { return paneScene([STACK_MAIN, stackPane([VOLUME_ID]), { ...stackPane([RSI_ID]), maximized: true }]); },
    book: PAPER,
    move: [600, 400],
  },
  {
    id: "pane-resized",
    title: "Panes: the separator over RSI dragged up and held, Volume at the 30px floor and RSI the taller",
    url: "?view=desk",
    get tree() { return paneScene(); },
    book: PAPER,
    drag: [[600, 588], [600, 300]],
  },
  {
    id: "pane-fib-clipped",
    title: "Panes: a fib retracement off the price's high to its low, its 1.618 to 4.236 levels past the price pane: bands, lines and level tags clipped to the price pane, none over RSI below",
    url: "?view=desk",
    get tree() { return fibPaneScene("below"); },
    book: PAPER,
  },
  {
    id: "pane-fib-clipped-above",
    title: "Panes: RSI over the price, a fib retracement off the low to the high, its 1.618 to 4.236 levels past the price pane's top: none over RSI above",
    url: "?view=desk",
    get tree() { return fibPaneScene("above"); },
    book: PAPER,
  },
  {
    id: "pane-fib-draw",
    title: "Panes: a fib retracement mid-draw down the price pane, its preview's levels past the price pane clipped there, none over RSI below",
    url: "?view=desk",
    get tree() { return paneScene([STACK_MAIN, stackPane([RSI_ID])]); },
    book: PAPER,
    press: ["Fib retracement"],
    drag: [
      [500, 160],
      [640, 360],
    ],
  },
  {
    id: "layout-sync",
    title: "Sync: Time and Date range on, the 5m chart scrolled back, the daily chart at the same right-edge time",
    url: "?view=desk",
    get tree() { return layoutSyncScene(); },
    book: PAPER,
    // Inside the 5m chart (x 258-760), clear of its strip: a drag that ends over the daily chart leaves the 5m chart's + riding or off by
    // when the browser tells it the pointer left.
    drag: [[330, 400], [590, 400]],
    drop: true,
  },
  ...(
    [
      ["spy-legend", "The legend surface: SPY 1D with Volume on the price and RSI 14 in its own pane, nothing hovered", {}],
      ["spy-legend-hover", "The legend surface with RSI's row hovered to its Hide, Settings, Remove and More", { hover: '.lg-ind .r[data-name="RSI"] .lg-t' }],
      ["spy-legend-card", "The legend surface with its status pill clicked open: the market open, the feed real-time, its last update", { press: ["Market open · Alpaca"] }],
      [
        "legend-sell",
        "⇧S on the chart, One-click trading off: a sell market routed to the paper book and staged, the ticket open on it",
        { seat: true, click: { at: [400, 400] }, key: "Shift+S" },
      ],
      [
        "legend-buy",
        "⇧B on the chart, One-click trading off: a buy market routed to the paper book and staged, the ticket open on it",
        { seat: true, click: { at: [400, 400] }, key: "Shift+B" },
      ],
      [
        "ticket-key",
        "⇧T on the chart, One-click trading off: the ticket opens on Market, a buy market staged",
        { seat: true, click: { at: [400, 400] }, key: "Shift+T" },
      ],
      ["spy-goto", "The bottom bar's Go to: the dialog on Date, today picked in its month", { press: ["Go to"] }],
      ["spy-goto-range", "Go to on Custom range: From the window's first day, To today, the days between marked", { press: ["Go to", "Custom range"] }],
      ["spy-ranges-menu", "A narrow window: the bottom bar's tabs and Go to folded into Date Range, its menu open", { width: 520, press: ["Date Range"] }],
      ["spy-table", "The plot menu's Table view as a popup pane: SPY's bars newest first, Vol and RSI 14 in their groups", { click: { at: [400, 200], button: "right" }, after: ["Table view"] }],
      [
        "spy-table-copied",
        "The Table view with a Close cell clicked: the row and cell lit, Value copied to your clipboard",
        { click: { at: [400, 200], button: "right" }, after: ["Table view"], drag: ['[data-eid="table.row"] td:nth-child(5)', [0, 0]], drop: true },
      ],
      ["spy-table-export", "The Table view's Download data: Download chart data, the chart fixed, Time format on UNIX timestamp", { click: { at: [400, 200], button: "right" }, after: ["Table view", "Download data"] }],
    ] as [string, string, Partial<Scene>][]
  ).map(([id, title, more]) => ({ id, title, url: "?view=desk", get tree() { return SPY_TREE(); }, book: PAPER, ...more })),
  {
    id: "spy-legend-vol",
    title: "The legend surface with Settings › Status line › Volume on: the last bar's Vol on the series line",
    url: "?view=desk",
    get tree() { return legendVol(); },
    book: PAPER,
  },
  {
    id: "legend-unquoted",
    title: "The legend's Buy and Sell with no quote for SPY: a dash over each side word, the spread empty",
    url: "?view=desk",
    get tree() { return paneScene([STACK_MAIN, stackPane([RSI_ID])]); },
    book: PAPER,
  },
  { id: "spy-unit", title: "The unit surface: the price axis hovered, its USD label shown", url: "?view=desk", get tree() { return spyScene(); }, book: PAPER, hover: '[data-eid="pane.axis"]' },
  { id: "spy-unit-menu", title: "The unit surface: the USD label's Currencies menu, USD on, the rest disabled for want of an FX source", url: "?view=desk", get tree() { return spyScene(); }, book: PAPER, click: { at: [1239, 99] } },
  { id: "dialog-indicators", title: "The dialogs surface: the chart head's Indicators dialog, Technicals on Indicators", url: "?view=desk", get tree() { return spyScene(); }, book: PAPER, press: ["Indicators"] },
  { id: "dialog-settings", title: "The dialogs surface: chart Settings on its Canvas tab", url: "?view=desk", get tree() { return spyScene(); }, book: PAPER, press: ["Settings", "Canvas"] },
  { id: "dialog-settings-symbol", title: "The dialogs surface: chart Settings on its Symbol tab: Borders, Precision, the Template menu's foot", url: "?view=desk", get tree() { return spyScene(); }, book: PAPER, press: ["Settings", "Symbol"] },
  { id: "dialog-settings-trading", title: "The dialogs surface: chart Settings on its Trading tab, the General and Appearance rows", url: "?view=desk", get tree() { return spyScene(); }, book: PAPER, press: ["Settings", "Trading"] },
  {
    id: "dialog-settings-sounds",
    title: "The dialogs surface: chart Settings on its Sounds tab, every cue on but placed and modified, an own sound picked for Rejected",
    url: "?view=desk",
    get tree() { return { ...spyScene(), "ui/sounds": [{ name: "Desk bell", file: "desk-bell.wav" }] }; },
    settings: { "taji.sounds": { cues: { rejected: { on: true, sound: "Desk bell" } } } },
    book: PAPER,
    press: ["Settings", "Sounds"],
  },
  {
    id: "dialog-settings-sounds-own",
    title: "The dialogs surface: chart Settings' Sounds scrolled to Your sounds, each own sound with Play and Remove, then Add sound…",
    url: "?view=desk",
    get tree() { return { ...spyScene(), "ui/sounds": [{ name: "Desk bell", file: "desk-bell.wav" }, { name: "Gong", file: "gong.mp3" }] }; },
    book: PAPER,
    press: ["Settings", "Sounds"],
  },
  {
    id: "chart-auto-zoom",
    title: "Chart Settings on Scales and lines: Auto timeframe's rows, its bar widths and ladder; the walk then wheels a 5m pane out past 1.5 px onto 15m, the span kept",
    url: "?view=desk",
    get tree() { return chartScene("AAPL", "5m", walk(600, 300, 190, 3, 0.01), EQUITY, []); },
    get timeframes() { return { "15m": chartScene("AAPL", "15m", walk(400, 900, 190, 3, 0.01), EQUITY, [])[`desk/${DESK}/chart/1/series`] as BarsNode }; },
    book: PAPER,
    press: ["Settings", "Scales and lines"],
  },
  // The auto timeframe's gate over a 5m pane wheeled out toward 15m: the walk steps the page's clock a frame at a time.
  ...[
    ["c-autozoom-approach", "A 5m pane wheeled into the detent before 15m: the gate centred on the plot, its thumb stretched about 60% toward 15m"],
    ["c-autozoom-cross", "The same pane wheeled past 1.5 px: the gate's thumb at its spring's overshoot into 15m, the haptic's crossing"],
  ].map(([id, title]) => ({
    id: id!,
    title: title!,
    url: "?view=desk",
    get tree() { return chartScene("AAPL", "5m", walk(600, 300, 190, 3, 0.01), EQUITY, []); },
    get timeframes() { return { "15m": chartScene("AAPL", "15m", walk(400, 900, 190, 3, 0.01), EQUITY, [])[`desk/${DESK}/chart/1/series`] as BarsNode }; },
    book: PAPER,
  })),
  // The pane wide as a full-screen 5K display's (2560 CSS px): the zoom out past the first bar still narrows the bar.
  ...[
    ["chart-auto-zoom-edge", 1800],
    ["chart-auto-zoom-edge-wide", 2560],
  ].map(([id, width]) => ({
    id: id as string,
    title: `A ${width} px 4h pane over 330 bars of extended hours and a D over the same days, all the history there is: the walk wheels it out past its first bar onto D`,
    url: "?view=desk",
    get tree() { return chartScene("AAPL", "4h", walk(330, 14_400, 190, 3, 0.01, (t) => new Date(t * 1000).getUTCHours() < 8 || [0, 6].includes(new Date(t * 1000).getUTCDay())), EQUITY, []); },
    get timeframes() { return { D: chartScene("AAPL", "D", walk(83, 86_400, 190, 3, 0.01, (t) => [0, 6].includes(new Date(t * 1000).getUTCDay())), EQUITY, [])[`desk/${DESK}/chart/1/series`] as BarsNode }; },
    nothingOlder: true,
    width: width as number,
    height: 1000,
    book: PAPER,
  })),
  {
    id: "chart-auto-zoom-in",
    title: "A 5m pane of extended hours: the walk pans past its last bar and pinches in near it onto 1m",
    url: "?view=desk",
    get tree() { return chartScene("AAPL", "5m", walk(600, 300, 190, 3, 0.01, (t) => new Date(t * 1000).getUTCHours() < 8), EQUITY, []); },
    get timeframes() { return { "1m": chartScene("AAPL", "1m", walk(6000, 60, 190, 3, 0.01, (t) => new Date(t * 1000).getUTCHours() < 8), EQUITY, [])[`desk/${DESK}/chart/1/series`] as BarsNode }; },
    book: PAPER,
  },
  lazy(
    {
      id: "chart-auto-zoom-walk",
      title: "A 1m pane over every rung of the ladder, each finer one held less far back, as a vendor's are: the walk wheels it to M and back",
      url: "?view=desk",
      nothingOlder: true,
      book: PAPER,
    },
    ["tree", "timeframes"],
    () => {
      const bars = (tf: string, n: number, step: number) => chartScene("AAPL", tf, walk(n, step, 190, 3, 0.01), EQUITY, [])[`desk/${DESK}/chart/1/series`] as BarsNode;
      const day = 86_400;
      const timeframes = { "5m": bars("5m", 10 * 288, 300), "15m": bars("15m", 30 * 96, 900), "1h": bars("1h", 90 * 24, 3600), "4h": bars("4h", 180 * 6, 14_400), D: bars("D", 3 * 365, day), W: bars("W", 300, 7 * day), M: bars("M", 120, 2_629_746) };
      return { tree: chartScene("AAPL", "1m", walk(3 * 1440, 60, 190, 3, 0.01), EQUITY, []), timeframes: { ...timeframes, "1m": bars("1m", 3 * 1440, 60) } };
    },
  ),
  {
    id: "chart-auto-zoom-slow",
    title: "A 5m pane whose 15m comes 0.8 s late and whose 1h is empty: the walk switches mid-load, with a live bar, auto turned off and on",
    url: "?view=desk",
    get tree() { return chartScene("AAPL", "5m", walk(600, 300, 190, 3, 0.01), EQUITY, []); },
    get timeframes() { return {
      "15m": chartScene("AAPL", "15m", walk(400, 900, 190, 3, 0.01), EQUITY, [])[`desk/${DESK}/chart/1/series`] as BarsNode,
      "1h": { ...(chartScene("AAPL", "1h", walk(2, 3600, 190, 3, 0.01), EQUITY, [])[`desk/${DESK}/chart/1/series`] as BarsNode), rows: [], count: 0, extent: null },
    }; },
    slow: { "15m": 800 },
    book: PAPER,
  },
  { id: "dialog-settings-precision", title: "The dialogs surface: chart Settings' Precision menu, Default to 15 decimals", url: "?view=desk", get tree() { return spyScene(); }, book: PAPER, press: ["Settings", "Symbol", "Precision"] },
  ...(
    [
      ["dialog-study", "The dialogs surface: RSI's settings on Inputs, from its legend row double-clicked", []],
      ["dialog-study-style", "The dialogs surface: RSI's settings on Style", ["Style"]],
    ] as [string, string, string[]][]
  ).map(([id, title, press]) => ({ id, title, url: "?view=desk", get tree() { return paneScene([STACK_MAIN, stackPane([RSI_ID])]); }, book: PAPER, dblclick: '.lg-ind .r[data-name="RSI"] .lg-t', press })),
  {
    id: "dialog-indicators-keys",
    title: "The Indicators dialog driven by keys: Down three times lights the third script, Enter binds it and the dialog stays open",
    url: "?view=desk",
    get tree() { return spyScene(); },
    book: PAPER,
    press: ["Indicators"],
    key: ["ArrowDown", "ArrowDown", "ArrowDown", "Enter"],
  },
  {
    id: "dialog-study-ok",
    title: "RSI's settings: Length typed to 21, Ok posts it in one update_indicator",
    url: "?view=desk",
    get tree() { return paneScene([STACK_MAIN, stackPane([RSI_ID])]); },
    book: PAPER,
    dblclick: '.lg-ind .r[data-name="RSI"] .lg-t',
    enter: { selector: '[data-eid="indicator.settings"] .sh-num[aria-label="Length"]', text: "21" },
    after: ["Ok"],
  },
  {
    id: "dialog-settings-ok",
    title: "Chart Settings: Canvas's background picked Gradient from its menu over the dialog, Ok posts it in one set_view and the plot draws it",
    url: "?view=desk",
    get tree() { return spyScene(); },
    book: PAPER,
    press: ["Settings", "Canvas", "Background", "Gradient"],
    after: ["Ok"],
  },
  {
    id: "legend-indicators",
    title: "Legend: RSI 14 and MACD 12 26 9 in the colours, the RSI row hovered to its Hide, Settings, Remove and More",
    url: "?view=desk",
    get tree() { return macdScene(); },
    book: PAPER,
    hover: '.lg-ind .r[data-name="RSI"]',
  },
  {
    id: "legend-folded",
    title: "Legend: the indicator rows folded under the chevron",
    url: "?view=desk",
    get tree() { return boundScene((rows) => [...smaVwap(rows)], spyScene()); },
    book: PAPER,
    press: ["Hide indicator legend"],
  },
  {
    id: "linking-chip",
    title: "Symbol sync on: the chain-link key in the focused chart's title row end, after its flag",
    url: "?view=desk",
    get tree() { return syncScene(); },
    book: PAPER,
  },
  {
    id: "linking-menu",
    title: "The left chart's chain-link key pressed: Chart syncing and its five groups",
    url: "?view=desk",
    get tree() { return syncScene(); },
    book: PAPER,
    press: ["Symbol/interval chart syncing"],
  },
  { id: "spy-menu", title: "The SPY layout with the interval menu open", url: "?view=desk", get tree() { return spyScene(); }, book: PAPER, press: ["Change interval"] },
  ...(
    [
      ["spy-styles", "The frame surface: the chart head's bar style menu open", "Bar's style", {}],
      ["spy-layouts", "The frame surface: the pane gallery open", "All panes", DOCK_SHOWN],
    ] as const
  ).map(([id, title, press, settings]) => ({ id, title, url: "?view=desk", get tree() { return axisScene(TICKER); }, book: PAPER, settings, press: [press] })),
  ...(
    [
      ["spy-inverted", "The SPY layout with its price axis inverted", { invert: true }],
      ["spy-indexed", "The SPY layout indexed to 100", { scale: "indexed" }],
      ["spy-left", "The SPY layout with its price axis moved to the left", { axis: "left" }],
    ] as const
  ).map(([id, title, patch]) => ({ id, title, url: "?view=desk", get tree() { return axisScene({ ...TICKER, ...patch }); }, book: PAPER })),
  { id: "bar-open", title: "The left bar open: the pages, three desks, the second current, The Wheel folded, the account and Plugins at its foot", url: "?view=desk", get tree() { return barScene(); }, book: PAPER, settings: { "taji.bar.folded": [WHEEL] } },
  ...(
    [
      ["apps", {}],
      ["apps-wide", { width: 1440, height: 1000 }],
      // under 900 the bar is a drawer: Sidebar opens it
      ["apps-narrow", { width: 800, height: 1000, press: ["Sidebar", "Plugins"] }],
    ] as [string, Pick<Scene, "width" | "height" | "press">][]
  ).map(([id, size]): Scene => ({
    id,
    title: `The Plugins dialog over the dimmed frame${size.width ? ` at ${size.width} × ${size.height}` : ""}: Plugins over its say line; Brief under Installed with its pane, Hello under Development; under Built in the Taji card with its panes and chart layers, GEX, Order flow, Dark pool and Sector heatmap with their marks, and Robinhood, its helper running with your access; Tide, Ping and Solo under Available, each card a mark tile, a by-line where one says something, its description and one line of what it adds`,
    url: "?view=desk",
    get tree() { return { ...barScene(), plugins: APPS_ROWS, "plugins/index": APPS_OFFERS }; },
    book: PAPER,
    press: ["Plugins"],
    ...size,
  })),
  {
    id: "apps-empty",
    title: "The Plugins dialog with nothing installed and no plugin registry set up: no Installed or Available section, no alert, the foot line asking your agent to write a plugin",
    url: "?view=desk",
    get tree() { return { ...barScene(), plugins: APPS_ROWS.filter((row) => row.source === "build") }; },
    unread: { "plugins/index": { status: 503, body: { error: "no_registry", reason: "the setting taji.plugins.registry names no registry" } } },
    book: PAPER,
    press: ["Plugins"],
  },
  { id: "apps-opaque", title: "The Plugins dialog under reduced transparency: the same cards on solid glass", url: "?view=desk", get tree() { return { ...barScene(), plugins: APPS_ROWS, "plugins/index": APPS_OFFERS }; }, book: PAPER, press: ["Plugins"] },
  {
    id: "apps-shipped",
    title: "The Plugins dialog with Overnight scan shipped to run from boot: under Built in it reads Off, Waits for your consent, its helper program and Turn on; Robinhood's helper outside Taji's sandbox, with your access",
    url: "?view=desk",
    get tree() { return { ...barScene(), plugins: [...APPS_ROWS, scanRow(false)], "plugins/index": APPS_OFFERS }; },
    book: PAPER,
    press: ["Plugins"],
  },
  {
    id: "apps-switched",
    title: "The Plugins dialog after two switches: GEX, a bundled package, Off at once with Turn on; Robinhood, compiled in, still On with Off after relaunch",
    url: "?view=desk",
    get tree() {
      const plugins = APPS_ROWS.map((row) =>
        row.id === "taji-gex" ? { ...row, enabled: false, reason: "disabled" } : row.id === "robinhood-agentic" ? { ...row, relaunch: false } : row,
      );
      return { ...barScene(), plugins, "plugins/index": APPS_OFFERS };
    },
    book: PAPER,
    press: ["Plugins"],
  },
  {
    id: "apps-budget",
    title: "The Plugins dialog with GEX able to buy data while its backfill runs: under Built in its data budget, $25.00, $3.20 spent, and Set budget at its card's foot",
    url: "?view=desk",
    get tree() { return { ...barScene(), plugins: BUDGET_ROWS, "plugins/index": APPS_OFFERS }; },
    book: PAPER,
    press: ["Plugins"],
  },
  {
    id: "apps-detail",
    title:
      "The Plugins dialog opened on GEX: Back, its mark, name and On, Turn off and Set budget in its head; its screenshot strip, its About in three paragraphs, its chart layers, its agent tool, what it may do and its facts",
    url: "?view=desk",
    get tree() { return gexDetail(); },
    book: PAPER,
    press: ["Plugins"],
    click: { at: '[data-eid="apps.taji-gex.open"]' },
  },
  {
    id: "plugins-gex-shot",
    title: "The Plugins dialog opened on GEX, its screenshot pressed: the shot at its natural size over the dialog, fitted to the window, its caption and Close under it",
    url: "?view=desk",
    get tree() { return gexDetail(); },
    book: PAPER,
    press: ["Plugins"],
    click: { at: '[data-eid="apps.taji-gex.open"]' },
    after: ["View full size: Call wall, put wall, flip and magnet on SPX, with the strike profile"],
  },
  {
    id: "apps-states",
    title: "The Plugins dialog's states: Brief On, LIVE beside its name, its Trades line, Turn off and Remove; Echo installed and Off, its pane, Turn on and Remove",
    url: "?view=desk",
    get tree() { return { ...barScene(), plugins: APPS_STATES, "plugins/index": APPS_OFFERS }; },
    book: PAPER,
    press: ["Plugins"],
  },
  {
    id: "sheet-plugin-budget",
    title: "The data budget of GEX (taji-gex) in the sheet, as Set budget opens it, naming taji-gex: now $25.00, $3.20 spent, the field holding 25 and Set",
    url: "sheet/?form=plugins&target=taji-gex",
    get tree() { return { ...BASE, plugins: BUDGET_ROWS, "plugins/index": OFFERS }; },
  },
  {
    id: "sheet-plugin-budget-refused",
    title: "The data budget of GEX (taji-gex) set from a tab: the kernel answers 403 hand, its sentence beside the field",
    url: "sheet/?form=plugins&target=taji-gex",
    get tree() { return { ...BASE, plugins: BUDGET_ROWS, "plugins/index": OFFERS }; },
    press: ["Set"],
    answers: { "plugins/budget": { status: 403, body: { error: "hand", reason: "this is done by hand in Taji's own window: quit Taji and open it again" } } },
  },
  {
    id: "sheet-plugins-live",
    title: "Plugins in the sheet with Trend opted in to trade live: LIVE in red beside its name, and Live trading on its row",
    url: "sheet/?form=plugins",
    get tree() { return { ...BASE, plugins: [{ ...scanRow(true), id: "trend", name: "Trend", source: "installed", publisher: "Taji", orders: true, live: true, consent: null, sidecars: [] }], "plugins/index": OFFERS }; },
  },
  {
    id: "sheet-plugins-shipped",
    title: "Plugins in the sheet with Overnight scan on by your consent: under Shipped with Taji, its helper and Turn off, no Uninstall",
    url: "sheet/?form=plugins",
    get tree() { return { ...BASE, plugins: [...PLUGIN_ROWS, scanRow(true)], "plugins/index": OFFERS }; },
  },
  {
    id: "sheet-plugins-shipped-consent",
    title: "Turn on for Overnight scan answered 409 consent: the consent page draws the kernel's lines, run from boot among them, Turn on armed to post their digest",
    url: "sheet/?form=plugins",
    get tree() { return { ...BASE, plugins: [...BUILD_ROWS, scanRow(false)], "plugins/index": OFFERS }; },
    press: ["Turn on"],
    answers: {
      "plugins/enable": {
        status: 409,
        body: { error: "consent", reason: "Read what this plugin may do, then consent to it.", ...scanRow(false).consent },
      },
    },
  },
  { id: "bar-closed", title: "The left bar closed (taji.bar): the frame takes the window, the toolbar's sidebar switch off", url: "?view=desk", get tree() { return barScene(); }, book: PAPER, settings: { "taji.bar": "closed" } },
  { id: "bar-account", title: "The left bar's account menu open upward: Accounts, Connections and its dot, then Watchlist, Alerts, Drawings panel, Quit Taji", url: "?view=desk", get tree() { return barScene(); }, book: PAPER, press: ["Account"] },
  { id: "bar-narrow", title: "Under 900px the left bar is a drawer over the dimmed frame, opened by the toolbar's sidebar switch", url: "?view=desk", get tree() { return barScene(); }, book: PAPER, width: 860, press: ["Sidebar"] },
  {
    id: "bar-threads",
    title: "The open desk's seven conversations, newest first: one in each hand state (Working, Needs approval and Waiting on you, Stopped, Failed, Done) and one with none; the one the Agent shows is current; Swing has one, The Wheel none",
    url: "?view=desk",
    ...threadScene(),
    book: PAPER,
    width: 1600,
  },
  {
    id: "bar-search",
    title: "Search typed (spy): the desks and conversations that match stay, The Wheel is gone",
    url: "?view=desk",
    ...threadScene(),
    book: PAPER,
    width: 1600,
    type: { selector: '[data-eid="side.search"]', text: "spy" },
  },
  {
    id: "bar-search-deep",
    title: "Search typed (fomc): Main keeps Trade around the FOMC, the one title that matches; In conversations lists the two chats whose replies mention it (Place the AAPL buy, and SPY levels for Friday on Swing) with the words round the match, the titled chat not twice",
    url: "?view=desk",
    ...deepScene(),
    book: PAPER,
    width: 1600,
    type: { selector: '[data-eid="side.search"]', text: "fomc" },
  },
  {
    id: "bar-pinned",
    title: "Two conversations pinned, listed first in the user's order with the pin mark: Backtest the breakout on SPY, then How volatile is SPY lately?, whose menu is open: Rename, Move up, Unpin, Move to, Delete…",
    url: "?view=desk",
    ...pinnedScene(),
    book: PAPER,
    width: 1600,
    press: ["How volatile is SPY lately? actions"],
  },
  {
    id: "bar-move",
    title: "A conversation dragged onto another desk: Place the AAPL buy lifted onto Swing, Swing's head ringed in the accent and no line; the release posts agent/move once",
    url: "?view=desk",
    ...threadScene(),
    book: PAPER,
    width: 1600,
    drag: ['[data-eid="side.thread.00000000-0000-4000-8000-00000000b002"]', [0, -150]],
  },
  {
    id: "bar-mcp",
    title: "Under the open desk's two conversations, the MCP sessions that acted on it: Claude Code (its mark, 3 acts) and Zed (a dot, 1 act); Claude Code's acts open, newest first, Add indicator with Undo",
    url: "?view=desk",
    get tree() { return mcpScene(); },
    book: PAPER,
    press: ["Claude Code 3 acts · 2 minutes ago"],
  },
  {
    id: "bar-drag",
    title: "A desk dragged: The Wheel lifted up between Swing and Main, a ghost at the pointer and the 2px accent line at the slot; the release posts desks/order once",
    url: "?view=desk",
    get tree() { return barScene(); },
    book: PAPER,
    drag: [`[data-eid="side.desk.${WHEEL}.name"]`, [0, -92]],
  },
  { id: "tabs-layouts", title: "The top bar's tabs are the open desk's layouts: Stock trading, Options (selected, its bar in gold) and Futures, each with its ⋮ on hover, `+` after them", url: "?view=desk", get tree() { return layoutsScene(); }, book: PAPER, replies: layoutReplies() },
  { id: "tabs-rename", title: "The Options tab double-clicked: its name a field with the words selected; Enter renames it, Escape puts it back", url: "?view=desk", get tree() { return layoutsScene(); }, book: PAPER, replies: layoutReplies(), dblclick: '[data-eid="toolbar.layouts.2"]' },
  {
    id: "tabs-new",
    title: "`+` pressed: no menu; layouts/add {} opens Layout 4 at the strip's end, selected, on one chart on the focused chart's symbol and interval",
    url: "?view=desk",
    get tree() { return layoutsScene(); },
    book: PAPER,
    replies: layoutReplies(),
    focus: true,
    press: ["New layout"],
  },
  {
    id: "tabs-menu",
    title: "The selected tab's menu: Rename, Duplicate, the five Sync switches (the active layout's alone) and Remove…",
    url: "?view=desk",
    get tree() { return layoutsScene(); },
    book: PAPER,
    replies: layoutReplies(),
    click: { at: ".lt-tab[data-active] .lt-name", button: "right" },
  },
  { id: "tabs-overflow", title: "Twelve layouts in a 780px window: the tabs scroll inside their tablist with an edge fading, the ninth (selected) kept in view", url: "?view=desk", get tree() { return layoutsMany(12, 9); }, book: PAPER, replies: layoutReplies(), width: 780 },
  {
    id: "tabs-drag",
    title: "A layout tab dragged: Futures lifted left between Stock trading and Options, a ghost at the pointer and the 2px accent line at the slot; the release posts layouts/order once",
    url: "?view=desk",
    get tree() { return layoutsScene(); },
    book: PAPER,
    replies: layoutReplies(),
    drag: ['[data-eid="toolbar.layouts.3"]', [-121, 0]],
  },
  { id: "frame-interval", title: "The chart head's interval menu: minutes, hours, days, 5 minutes current", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, press: ["Change interval"] },
  { id: "frame-style", title: "The chart head's bar style menu, Candles current", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, press: ["Bar's style"] },
  { id: "frame-indicators", title: "The chart head's Indicators opens the catalog", url: "?view=desk", get tree() { return indicatorsScene(); }, book: PAPER, press: ["Indicators"] },
  {
    id: "frame-tf-post",
    title: "The interval menu's 15m posts set_timeframe on the focused chart",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    press: ["Change interval", "15 minutes"],
  },
  { id: "frame-letter", title: "A letter typed on a pane opens the toolbar's symbol search holding it", url: "?view=desk", get tree() { return searchScene({ "get/search?search=A": SEARCH_AA }); }, book: PAPER, click: { at: [400, 400] }, key: "a" },
  { id: "interval-typed", title: "1 then 5 typed on a pane: the Change interval box holding 15, 15 minutes under it", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, click: { at: [400, 400] }, key: ["1", "5"] },
  {
    id: "interval-typed-post",
    title: "1, 5 and Enter typed on a pane post set_timeframe 15m",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    click: { at: [400, 400] },
    key: ["1", "5", "Enter"],
  },
  { id: "interval-comma", title: "A comma typed on a pane: the box holding the current 5, selected", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, click: { at: [400, 400] }, key: "," },
  { id: "interval-custom", title: "The interval menu's Add custom interval…: the dialog, minutes, no count yet", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, press: ["Change interval", "Add custom interval…"] },
  {
    id: "interval-kept",
    title: "The interval menu with a kept 7 minutes and 2 hours in their sections, 15 minutes and 1 hour starred and on the chart head",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    settings: { "taji.intervals": { custom: ["7m", "2h"], favourites: ["15m", "1h"] } },
    press: ["Change interval"],
    hover: '[data-eid="w.1.interval"]',
  },
  { id: "frame-trade-menu", title: "The book chip's popover: each paper account, then Connections", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, press: ["Paper book"] },
  withBook({
    id: "frame-connecting",
    title: "Right after an unlock, every row connecting: the Trade face and the book pane's account say Connecting…, the account menu's Connections dot reconnecting",
    url: "?view=desk",
    get tree() { return waitingDesk("paper", connecting); },
    settings: TRADING_OPEN,
    press: ["Account"],
  }),
  withBook({
    id: "frame-locked",
    title: "After a restart on Live, the vault locked and its sheet closed: the Trade face and the book pane's account say Vault locked · unlock",
    url: "?view=desk",
    get tree() { return waitingDesk("live", (row) => (row.brokerage === "sim" ? row : locked(row)), { state: "locked", locks_at: null, ttl_hours: 12, device: SLOT }); },
    settings: TRADING_OPEN,
    press: ["Close"],
  }),
  { id: "frame-axis-foot", title: "The axis foot's A pressed: Auto off, A unlit, L beside it, the foot shown while the axis is hovered", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, hover: '[data-eid="pane.axis"]', press: ["Auto scale"] },
);

// Alerts
const ALERTS = `desk/${DESK}/watches`;
const ACTIVE_LINE = '[data-eid="pane.alert"][data-state="active"] .notch';
const PAUSED_LINE = '[data-eid="pane.alert"][data-state="paused"] .notch';
/** The SPY layout with three alerts on SPY across its last 60 bars: active, paused (named) and triggered; the stopped two drawn with Only active alerts off. */
function alertScene(activeOnly = true): Tree {
  const tree = axisScene({ settings: { title_source: "ticker", alert_active_only: activeOnly } });
  const rows = (tree[`desk/${DESK}/chart/1/series`] as { rows: Row[] }).rows.slice(-60);
  const [hi, lo] = [Math.max(...rows.map((row) => row.h)), Math.min(...rows.map((row) => row.l))];
  const at = (k: number) => Number((lo + (hi - lo) * k).toFixed(2));
  return {
    ...tree,
    [ALERTS]: [
      alertRow("al1", "SPY", "crosses", at(0.85), { trigger: "every", spot: rows.at(-1)!.c }),
      alertRow("al2", "SPY", "below", at(0.25), { state: "paused", name: "Pullback", spot: rows.at(-1)!.c }),
      alertRow("al3", "SPY", "crosses_up", at(0.55), { state: "triggered", fires: [{ at_utc: NOW - 3_600, price: at(0.55), read: true }], spot: rows.at(-1)!.c }),
    ],
  };
}
/** A price a fraction of the way up the last 60 bars' range: the pending line's typed Value, and where it is dragged to. */
function pendingAt(k: number): number {
  const rows = (axisScene({})[`desk/${DESK}/chart/1/series`] as { rows: Row[] }).rows.slice(-60);
  const [hi, lo] = [Math.max(...rows.map((row) => row.h)), Math.min(...rows.map((row) => row.l))];
  return Number((lo + (hi - lo) * k).toFixed(2));
}
// The pointer lands on whole pixels, so the dragged price is the tick the pixel snaps to: 673.01 for 673.
const pendingTo = () => Math.round(pendingAt(0.7));
/** The Value typed into the dialog, off the last price so the line stands alone; the drag then holds the line left of the dialog. */
const PENDING_VALUE = { selector: '[data-eid="alert.price"]', text: pendingAt(0.25).toFixed(2) };
const pendingDrag: Pick<Scene, "enter" | "drag" | "drop"> = { enter: PENDING_VALUE, drag: [{ x: 200, price: pendingAt(0.25) }, { x: 200, price: pendingTo() }], drop: true };
/** `alertScene`'s active alert fired once more, a frame after the page has drawn. */
function alertFired(): Scene["frames"] {
  const rows = alertScene()[ALERTS] as Watch[];
  const fire = { at_utc: NOW - 60, price: rows[0]!.price, read: false };
  return [{ event: "changed", path: ALERTS, set: { [ALERTS]: rows.map((row) => (row.id === "al1" ? { ...row, fires: [fire], fired: fire } : row)) } }];
}

SCENES.push(
  ...(
    [
      ["alert-create", "The chart head's Alert: the Create alert dialog on SPY at its last price, Crossing, Every time, Open-ended", []],
      ["alert-condition", "The Create alert dialog's condition menu: Crossing, Crossing Up and Crossing Down, then Show more's ten", ["Condition"]],
      ["alert-session", "The Create alert dialog's Session menu: Regular trading hours, Extended trading hours and 24 hours, the chart's checked", ["Session"]],
      ["alert-trigger", "The Create alert dialog's Trigger menu: Once only and Every time, each with its line", ["Trigger"]],
      ["alert-expiration", "The Create alert dialog's Expiration menu: Open-ended, End of day, 1 week, 1 month, Custom date", ["Expiration"]],
      ["alert-message", "The Create alert dialog's Edit message: no name, the default message", ["Message"]],
      ["alert-notifications", "The Create alert dialog's Notifications: the desk note always, toast checked, 24/7", ["Notifications"]],
    ] as [string, string, string[]][]
  ).map(([id, title, press]) => ({ id, title, url: "?view=desk", get tree() { return alertScene(); }, book: PAPER, press: ["Alert", ...press] })),
  {
    id: "alert-channel",
    title: "Entering Channel picked: the second value under the first, the message the channel's",
    url: "?view=desk",
    get tree() { return alertScene(); },
    book: PAPER,
    press: ["Alert", "Condition"],
    after: ["Entering Channel"],
  },
  { id: "alert-edit", title: "The active alert's line double-clicked: Edit alert on SPY, the bin at its foot, Save", url: "?view=desk", get tree() { return alertScene(); }, book: PAPER, dblclick: ACTIVE_LINE },
  { id: "alert-delete", title: "Edit alert's bin: Remove this alert?", url: "?view=desk", get tree() { return alertScene(); }, book: PAPER, dblclick: ACTIVE_LINE, click: { at: '[data-eid="alert.bin"]' } },
  {
    id: "alert-lines",
    title: "SPY's alerts with Only active alerts off: the active line in the alert colour, the paused and triggered grey, the active one hovered to its tag and tooltip",
    url: "?view=desk",
    get tree() { return alertScene(false); },
    book: PAPER,
    hover: ACTIVE_LINE,
  },
  { id: "alert-lines-active", title: "SPY's alerts at the default Only active alerts: the active line alone", url: "?view=desk", get tree() { return alertScene(); }, book: PAPER },
  { id: "alert-toast", title: "The active alert fires: the toast in the chart's corner, Alert on SPY, its message, Edit alert and the time", url: "?view=desk", get tree() { return alertScene(); }, book: PAPER, frames: alertFired() },
  {
    id: "alert-created",
    title: "Create on the chart head's Alert dialog posts the alert as an agent's `watches/add` would",
    url: "?view=desk",
    get tree() { return alertScene(); },
    book: PAPER,
    press: ["Alert"],
    after: ["Create"],
  },
  { id: "alert-pending", title: "The chart head's Alert, a Value typed: the dialog open and a dashed pending line on the chart at it, its tag on the axis", url: "?view=desk", get tree() { return alertScene(); }, book: PAPER, press: ["Alert"], enter: PENDING_VALUE },
  {
    id: "alert-pending-dragged",
    title: "The pending line dragged up and released: the dialog's Value follows it, the dialog still open",
    url: "?view=desk",
    get tree() { return alertScene(); },
    book: PAPER,
    press: ["Alert"],
    ...pendingDrag,
  },
  {
    id: "alert-pending-created",
    title: "The pending line dragged, then Create: the alert posts the dragged price",
    url: "?view=desk",
    get tree() { return alertScene(); },
    book: PAPER,
    press: ["Alert"],
    ...pendingDrag,
  },
  {
    id: "alert-dialog-moved",
    title: "The Create alert dialog's head dragged left and down: the dialog moved off the plot's middle, the pending line behind it in the clear, Create still posts",
    url: "?view=desk",
    get tree() { return alertScene(); },
    book: PAPER,
    press: ["Alert"],
    enter: PENDING_VALUE,
    drag: ['[data-eid="alert.head"]', [-260, 60]],
    drop: true,
  },
  {
    id: "alert-dialog-moved-created",
    title: "The dialog dragged aside, then Create: the alert posts the typed price",
    url: "?view=desk",
    get tree() { return alertScene(); },
    book: PAPER,
    press: ["Alert"],
    enter: PENDING_VALUE,
    drag: ['[data-eid="alert.head"]', [-260, 60]],
    drop: true,
  },
  {
    id: "alert-pending-escape",
    title: "A click on the chart leaves the dialog open; Escape then closes it and takes the pending line with it",
    url: "?view=desk",
    get tree() { return alertScene(); },
    book: PAPER,
    press: ["Alert"],
    enter: PENDING_VALUE,
    click: { at: [400, 650] },
    key: "Escape",
  },
  {
    id: "alert-pending-channel",
    title: "Entering Channel picked: two pending lines, the upper above the lower",
    url: "?view=desk",
    get tree() { return alertScene(); },
    book: PAPER,
    press: ["Alert", "Condition"],
    after: ["Entering Channel"],
  },
  { id: "alert-line-menu", title: "The active alert's line right-clicked: Stop, Edit…, Delete, a divider, Alert lines checked, Change alerts color…", url: "?view=desk", get tree() { return alertScene(); }, book: PAPER, click: { at: ACTIVE_LINE, button: "right" } },
  ...(
    [
      ["alert-line-menu-stop", "Stop on the active line's menu posts watches/pause for it", "Stop"],
      ["alert-line-menu-delete", "Remove on the active line's menu posts watches/remove for it", "Remove"],
      ["alert-line-menu-lines", "Alert lines on the line's menu posts the chart's alert_lines off", "Alert lines"],
    ] as [string, string, string][]
  ).map(([id, title, row]): Scene => ({ id, title, url: "?view=desk", get tree() { return alertScene(); }, book: PAPER, click: { at: ACTIVE_LINE, button: "right" }, after: [row] })),
  { id: "alert-line-menu-edit", title: "Edit… on the active line's menu opens the Edit alert dialog on it", url: "?view=desk", get tree() { return alertScene(); }, book: PAPER, click: { at: ACTIVE_LINE, button: "right" }, after: ["Edit…"] },
  { id: "alert-line-menu-color", title: "Change alerts color… on the line's menu opens chart Settings on Alerts", url: "?view=desk", get tree() { return alertScene(); }, book: PAPER, click: { at: ACTIVE_LINE, button: "right" }, after: ["Change alerts color…"] },
  {
    id: "alert-line-menu-restart",
    title: "Restart on a paused line's menu posts watches/edit for it",
    url: "?view=desk",
    get tree() { return alertScene(false); },
    book: PAPER,
    click: { at: PAUSED_LINE, button: "right" },
    after: ["Restart"],
  },
  {
    id: "alert-line-menu-stopped",
    title: "A paused alert's line right-clicked: Restart first",
    url: "?view=desk",
    get tree() { return alertScene(false); },
    book: PAPER,
    click: { at: PAUSED_LINE, button: "right" },
  },
  { id: "alert-context", title: "The plot right-clicked: Add alert on SPY at the clicked price…", url: "?view=desk", get tree() { return alertScene(); }, book: PAPER, click: { at: [400, 300], button: "right" } },
  { id: "alert-keyed", title: "⌥A on the chart opens the Create alert dialog at the crosshair's price", url: "?view=desk", get tree() { return alertScene(); }, book: PAPER, click: { at: [400, 300] }, key: "Alt+a" },
  { id: "alert-settings", title: "Chart Settings on Alerts: Alert lines and their colour, Only active alerts, Alert volume, Automatically hide toasts", url: "?view=desk", get tree() { return alertScene(); }, book: PAPER, press: ["Settings", "Alerts"] },
);

/** The Alerts panel's desk: alerts in every state, A to Z by symbol unlike their creation order, and a log of fires on
 *  two days, the newest unread. QQQ's every-time alert has fired 120 times today, so the badges read the 99+. */
function alertsPanel(): Tree {
  const fire = (ago: number, price: number, read: boolean) => ({ at_utc: NOW - ago, price, read });
  const qqq = Array.from({ length: 120 }, (_, k) => fire(9_000 - k * 60, 480.5, false));
  const day = 86_400;
  return {
    ...alertScene(),
    [ALERTS]: [
      alertRow("ap01", "AAPL", "crosses", 231.5, { added_utc: NOW - 9 * day, fires: [fire(1_200, 231.5, false)], trigger: "every" }),
      alertRow("ap02", "AMD", "crosses", 160.25, { added_utc: NOW - 30 * day, state: "expired", expires_utc: NOW - 2 * day }),
      alertRow("ap03", "AMZN", "above", 190, { added_utc: NOW - 4 * day, state: "paused" }),
      alertRow("ap04", "META", "crosses_up", 600, { added_utc: NOW - 12 * day, state: "triggered", fires: [fire(day + 4_000, 600, true)] }),
      alertRow("ap05", "MSFT", "below", 410, { added_utc: NOW - 2 * day }),
      alertRow("ap06", "NFLX", "crosses", 71.08, { added_utc: NOW - 6 * day, state: "triggered", fires: [fire(600, 71.08, false)] }),
      alertRow("ap07", "NVDA", "crosses_down", 120, { added_utc: NOW - 3 * day, message: "Trim NVDA under 120" }),
      alertRow("ap08", "QQQ", "crosses", 480.5, { added_utc: NOW - 20 * day, trigger: "every", fires: [fire(day + 9_000, 480.5, true), ...qqq] }),
      alertRow("ap09", "SPY", "crosses", 452.1, { added_utc: NOW - day }),
      alertRow("ap10", "TSLA", "entering_channel", 240, { upper: 260, added_utc: NOW - 15 * day, state: "expired", expires_utc: NOW - day, name: "Range break" }),
    ],
  };
}
const PANEL_ROW = (id: string) => `[data-eid="alertspanel.row"][data-id="${id}"]`;
const panelAt = (id: string, title: string, more: Partial<Scene> = {}): Scene => withPanes({ id, title, url: "?view=desk", get tree() { return alertsPanel(); }, book: PAPER, ...more }, ["alerts"]);
/** One alert whose message is as long as a person's paragraph, 600 characters. */
function alertLong(): Tree {
  const tree = alertScene();
  const message = "SPY is back at the level that held on Monday and on Tuesday, so look at the volume before you do anything. ".repeat(6).slice(0, 599) + ".";
  return { ...tree, [ALERTS]: (tree[ALERTS] as Watch[]).slice(0, 1).map((row) => ({ ...row, message })) };
}

SCENES.push(
  { id: "phone-alert-main", title: "The Create alert dialog on the phone: whole on the screen, its buttons in reach", url: "?view=desk", get tree() { return alertScene(); }, book: PAPER, width: 390, height: 844, touch: true, phone: { booted: true }, press: ["Not now", "Alert"] },
  withPanes(
    { id: "phone-alert-edit", title: "Edit alert on the phone of an alert whose message is 600 characters: Save in reach", url: "?view=desk", get tree() { return alertLong(); }, book: PAPER, width: 375, height: 667, touch: true, phone: { booted: true }, press: ["Not now", "Alerts"], click: { at: '[data-eid="alertspanel.row"]', button: "right" }, after: ["Edit…"] },
    ["alerts"],
  ),
);

SCENES.push(
  panelAt("alertspanel-list", "The Alerts pane: Alerts | Log with 99+ unread, + Search Sort More, ten alerts A to Z by symbol, each its state"),
  panelAt("alertspanel-hover", "An alert row hovered: its Pause, Edit and Remove, and the tooltip", { hover: PANEL_ROW("ap05") }),
  panelAt("alertspanel-search", "Search opened: the field under the buttons, focused, and the count row", { press: ["Search"] }),
  panelAt("alertspanel-searched", "Search for a word no alert holds: the No alerts found", { press: ["Search"], enter: { selector: '[data-eid="alertspanel.find.input"]', text: "zzz" } }),
  panelAt("alertspanel-sort", "Sort's menu: the ten orders, the current one inverted", { press: ["Sorted by date created (newest first)"] }),
  panelAt("alertspanel-more", "More's menu: the three bulk acts, Show alerts with counts, Filter alerts, Customize list", { press: ["More"] }),
  panelAt("alertspanel-rowmenu", "An active alert right-clicked: Pause, Edit…, Clone, Remove, then the three bulk acts", { click: { at: PANEL_ROW("ap05"), button: "right" } }),
  panelAt("alertspanel-log", "The Log tab: Clear log, Mark all as read, Options; fires by day, the unread ones tinted", { press: ["Log"] }),
  panelAt("alertspanel-options", "The Log's Options: Filter events, Customize list", { press: ["Log", "Options"] }),
  panelAt("alertspanel-empty", "No alerts: the words and Create alert", { tree: { ...alertScene(), [ALERTS]: [] } }),
  panelAt("alertspanel-log-empty", "No fires: the No alerts triggered yet", { tree: { ...alertScene(), [ALERTS]: [] }, press: ["Log"] }),
  panelAt("alertspanel-marked", "Mark all as read posts what the agent's watch_read posts", { press: ["Log", "Mark all as read"] }),
  panelAt("alertspanel-settings", "More's Alerts settings… opens Chart Settings on its Alerts tab", { press: ["More", "Alerts settings…"] }),
  panelAt("alertspanel-paused", "Pause all from More posts one pause per active alert", { press: ["More", "Pause all"] }),
);

/** An alert on a product's column and one on a stored table's value, as the agent sets them, on synthetic `fake.levels` and a ranked table. */
const reachAlerts = (): Tree => ({
  ...alertScene(),
  [ALERTS]: [
    alertRow("ra1", "index:SPX", "crosses", { product: { name: "fake.levels", column: "call_wall", label: "Call wall" } }, { of: "price", interval: "5m", trigger: "every" }),
    alertRow("ra2", "AAPL", "below", 3, { of: { tool: { table: "t1", column: "rank", label: "Momentum · Rank" } }, trigger: "once" }),
  ],
});
SCENES.push(
  panelAt("reach-alert", "Edit alert on a product's column: Source Price, the bound the fixed row Call wall, the Interval row under it", {
    tree: reachAlerts(),
    click: { at: PANEL_ROW("ra1"), button: "right" },
    after: ["Edit…"],
  }),
  panelAt("reach-alert-tool", "Edit alert on a stored table's value: Source the fixed row Momentum · Rank, Less Than 3.00, no Interval row", {
    tree: reachAlerts(),
    click: { at: PANEL_ROW("ra2"), button: "right" },
    after: ["Edit…"],
  }),
);

// The feed dialing, and the frame's chart and bottom bar
SCENES.push(
  {
    id: "feed-dialing",
    title: "The feed dialing: the account menu's Connections dot in the reconnecting colour",
    url: "?view=desk",
    get tree() { return { ...axisScene(TICKER), "data/liveness": { state: "dialing", last_tick_utc: null, upstreams: [] } }; },
    book: PAPER,
    press: ["Account"],
  },
  {
    id: "strip-off",
    title: "The Drawings panel switched off (taji.strip): no strip on the focused chart, the plot to the pane's edge",
    url: "?view=desk",
    get tree() { return axisScene(TICKER); },
    book: PAPER,
    settings: { "taji.strip": false },
  },
  { id: "spy-timezone", title: "The bottom bar's Timezone menu: UTC, then the zones west to east, the display zone checked", url: "?view=desk", get tree() { return axisScene(TICKER); }, book: PAPER, press: ["Timezone"] },
  { id: "frame-two", title: "Two charts: Maximize chart past the clock at the bottom bar's right", url: "?view=desk", get tree() { return syncScene(); }, book: PAPER },
  {
    id: "maximize-on",
    title: "Maximize chart pressed: the focused chart takes the canvas, the toolbar and strip stay, the button reads Restore chart",
    url: "?view=desk",
    get tree() { return syncScene(); },
    book: PAPER,
    press: ["Maximize chart"],
  },
);

// The book pane over the paper book.

/** The paper desk's book filled out: AAPL long (the chart's) and MSFT short; TSLA and the AAPL stop working; filled, cancelled and rejected orders; an NVDA round trip. */
/** `tree` with the paper account's positions' marks at `liveness` by symbol, as the kernel states each row's. */
function withLiveness(tree: Tree, liveness: Record<string, "live" | "delayed" | "stale">): Tree {
  const path = `trading/${PAPER}/account`;
  const account = tree[path] as { positions: { symbol: string }[] };
  return { ...tree, [path]: { ...account, positions: account.positions.map((row) => ({ ...row, liveness: liveness[row.symbol] ?? "live" })) } };
}

function tradingScene(): Tree {
  const tree = deskScene("paper", 0);
  const trading = `trading/${PAPER}`;
  const account = tree[`${trading}/account`] as { positions: unknown[]; day: object; money: object };
  const [stop] = tree[`${trading}/orders`] as Record<string, unknown>[];
  const [bought] = tree[`${trading}/fills`] as { at: number; id: string }[];
  const id = (n: number) => `0199a1b2-0000-7000-8000-0000000007${String(n).padStart(2, "0")}`;
  const at = (minutes: number) => ({ at_utc: bought!.at + minutes * 60 });
  const tsla = ours(id(1), { Order: { ...equity("TSLA", "Buy", "10", { Limit: "240.00" }).Order, exits: [{ qty: "10", take: "260.00", stop: { price: "230.00" } }] } }, "Acked", "240.00", at(40));
  const working = [stop!, tsla];
  const done = [
    ours(bought!.id, equity("AAPL", "Buy", "100", "Market"), "Filled", null, { filled_qty: "100", at_utc: bought!.at }),
    ours(id(2), equity("MSFT", "Sell", "20", "Market"), "Filled", null, { filled_qty: "20", ...at(5) }),
    ours(id(3), equity("NVDA", "Buy", "10", { Limit: "120.00" }), "Filled", null, { filled_qty: "10", ...at(10) }),
    ours(id(4), equity("NVDA", "Sell", "10", { Limit: "121.40" }), "Filled", null, { filled_qty: "10", ...at(20) }),
    ours(id(5), equity("SPY", "Buy", "5", { Limit: "500.00" }), "Canceled", null, at(25)),
    ours(id(6), equity("AMD", "Buy", "3", "Market"), "Rejected", null, at(30)),
  ];
  const fill = (n: number, symbol: string, side: string, qty: string, price: string, minutes: number, realized: string | null) => ({
    id: id(n),
    instrument: { Equity: { symbol } },
    leg: null,
    side,
    qty,
    price,
    at: bought!.at + minutes * 60,
    order_id: `v-71${n}`,
    execution_id: `e-71${n}`,
    fee: null,
    realized,
    source: "BrokerWire",
  });
  return {
    ...tree,
    [`${trading}/account`]: {
      ...account,
      positions: [...account.positions, { symbol: "MSFT", net: "-20", basis: "410.00", venue_held: false, mark: "405.50", unrealized: "90.00", pct: "1.10", ticks: "450", pnl_per_point: "-20", tick: "0.01", desk_id: null }],
      day: { ...account.day, fills: 5, realized: "14.00", unrealized: "402.00", pnl: "416.00" },
    },
    [`${trading}/orders`]: { rows: [...working.reverse(), ...done.reverse()], rows_total: 8 },
    [`${trading}/orders?working=1`]: working,
    [`${trading}/fills`]: [
      ...(tree[`${trading}/fills`] as unknown[]),
      fill(2, "MSFT", "Sell", "20", "410.00", 5, null),
      fill(3, "NVDA", "Buy", "10", "120.00", 10, null),
      fill(4, "NVDA", "Sell", "10", "121.40", 20, "14.00"),
    ],
  };
}

/** `tradingScene` with each order's venue answers dated (a TSLA modification) and a QQQ round trip lost, so the Balance history, Activity log and Analytics have wins and losses. */
function tradingHistoryScene(): Tree {
  const tree = tradingScene();
  const trading = `trading/${PAPER}`;
  const { rows } = tree[`${trading}/orders`] as { rows: Record<string, unknown>[] };
  const [bought] = tree[`${trading}/fills`] as { at: number }[];
  const id = (n: number) => `0199a1b2-0000-7000-8000-0000000007${String(n).padStart(2, "0")}`;
  const t = (minutes: number) => bought!.at + minutes * 60;
  const dated = (row: Record<string, unknown>) => {
    const at = row.at_utc as number;
    const state = row.state as string;
    return {
      ...row,
      acked_utc: state === "Rejected" ? null : at + 1,
      replaced_utc: row.intent_id === id(1) ? [at + 300] : [],
      ended_utc: state === "Canceled" ? at + 240 : state === "Filled" ? at + 1 : state === "Rejected" ? at : null,
    };
  };
  const qqq = (n: number, side: string, minutes: number) =>
    dated(ours(id(n), equity("QQQ", side, "10", "Market"), "Filled", null, { filled_qty: "10", at_utc: t(minutes) }));
  const fill = (n: number, side: string, price: string, minutes: number, realized: string | null) => ({
    id: id(n),
    instrument: { Equity: { symbol: "QQQ" } },
    leg: null,
    side,
    qty: "10",
    price,
    at: t(minutes) + 1,
    order_id: `v-71${n}`,
    execution_id: `e-71${n}`,
    fee: null,
    realized,
    source: "BrokerWire",
  });
  // Every close here closes all it sells, on equities: the kernel's `closed` and `multiplier`.
  const closing = (f: { qty: string; realized: string | null }) => ({ ...f, closed: f.realized === null ? null : f.qty, multiplier: f.realized === null ? null : "1" });
  return {
    ...tree,
    [`${trading}/orders`]: { rows: [qqq(8, "Sell", 50), qqq(7, "Buy", 45), ...rows.map(dated)], rows_total: 10 },
    [`${trading}/fills`]: [
      ...(tree[`${trading}/fills`] as { qty: string; realized: string | null }[]),
      fill(7, "Buy", "480.00", 45, null),
      fill(8, "Sell", "476.20", 50, "-38.00"),
    ].map(closing),
  };
}

/** The sim row alone, its book empty: the empty words. */
function emptyTradingScene(): Tree {
  const tree = deskScene("paper", 0);
  const link = tree.link as LinkNode;
  return { ...tree, ...emptyBook(PAPER), link: { ...link, accounts: link.accounts.filter((row) => row.id === PAPER) } };
}

SCENES.push(
  withBook({
    id: "trading-marks",
    title: "Positions off non-live marks: AAPL's delayed (D), MSFT's stale (!) beside each last price and P&L, the summed Unrealized PnL stale; the chart pill's P&L wears AAPL's D",
    url: "?view=desk",
    get tree() { return withLiveness(tradingScene(), { AAPL: "delayed", MSFT: "stale" }); },
    book: PAPER,
    settings: TRADING_OPEN,
  }),
  withBook({ id: "trading-positions", title: "The book pane on Positions: AAPL long, the chart's symbol, its chip lit; MSFT short", url: "?view=desk", get tree() { return tradingScene(); }, book: PAPER, settings: TRADING_OPEN }),
  withBook({ id: "trading-orders", title: "The book pane on Orders, All: two working with Modify and Cancel, then filled, cancelled and rejected", url: "?view=desk", get tree() { return tradingScene(); }, book: PAPER, settings: tradingOpen("orders") }),
  withBook({ id: "trading-orders-working", title: "Orders' Working filter: the TSLA limit with its exits and the AAPL stop", url: "?view=desk", get tree() { return tradingScene(); }, book: PAPER, settings: tradingOpen("orders"), press: ["Working 2"] }),
  withBook({ id: "trading-history", title: "The book pane on Order history: the terminal orders, filled with their fill price", url: "?view=desk", get tree() { return tradingScene(); }, book: PAPER, settings: tradingOpen("history") }),
  withBook({ id: "trading-trades", title: "The book pane on Trade history: NVDA's round trip paired, the open AAPL and MSFT entries", url: "?view=desk", get tree() { return tradingScene(); }, book: PAPER, settings: tradingOpen("trades") }),
  withBook({ id: "trading-balance", title: "The book pane on Balance history: the NVDA and QQQ closes, each with its realized P&L and the Action sentence", url: "?view=desk", get tree() { return tradingHistoryScene(); }, book: PAPER, settings: tradingOpen("balance") }),
  withBook({ id: "trading-activity", title: "The book pane on Activity log: each order's call, ack, modification, cancel and execution, newest first", url: "?view=desk", get tree() { return tradingHistoryScene(); }, book: PAPER, settings: tradingOpen("activity") }),
  withBook({ id: "trading-analytics", title: "The book pane on Analytics, maximized: 50% profitable over two closes, the cumulative P&L and its drawdown", url: "?view=desk", get tree() { return tradingHistoryScene(); }, book: PAPER, settings: tradingOpen("analytics") }),
  withBook({ id: "trading-balance-empty", title: "Balance history over an empty book: the There is no trading data here yet", url: "?view=desk", get tree() { return emptyTradingScene(); }, book: PAPER, settings: tradingOpen("balance") }),
  withBook({ id: "trading-empty", title: "The book pane on Orders over an empty book: the There is no trading data here yet", url: "?view=desk", get tree() { return emptyTradingScene(); }, book: PAPER, settings: tradingOpen("orders") }),
  withBook({ id: "trading-sorted", title: "Positions sorted by Unrealized PnL, its head clicked twice: descending, the arrow down", url: "?view=desk", get tree() { return tradingScene(); }, book: PAPER, settings: TRADING_OPEN, press: ["Unrealized PnL", "Unrealized PnL"] }),
  withBook({ id: "trading-scope-menu", title: "The book pane's ⋯: Trading settings…, Connections…", url: "?view=desk", get tree() { return tradingScene(); }, book: PAPER, settings: TRADING_OPEN, press: ["Book settings"] }),
  withBook({ id: "trading-position-menu", title: "AAPL's row right-clicked: Close position, Reverse position, Create new order… with its key, Trading settings…", url: "?view=desk", get tree() { return tradingScene(); }, book: PAPER, settings: TRADING_OPEN, click: { at: [700, 693], button: "right" } }),
  withBook({ id: "trading-close-confirm", title: "AAPL's ✕: the Close position dialog", url: "?view=desk", get tree() { return tradingScene(); }, book: PAPER, settings: TRADING_OPEN, press: ["Close AAPL"] }),
  withBook({
    id: "trading-reverse",
    title: "AAPL reversed from its menu, confirmed: the reverse verb posted, the row short 100",
    url: "?view=desk",
    get tree() { return tradingScene(); },
    book: PAPER,
    settings: TRADING_OPEN,
    click: { at: [700, 693], button: "right" },
    after: ["Reverse position", "Reverse position"],
  }),
  withBook({ id: "trading-cancel-confirm", title: "The TSLA limit's ✕: the Cancel order dialog, Keep order and Cancel order", url: "?view=desk", get tree() { return tradingScene(); }, book: PAPER, settings: tradingOpen("orders"), press: ["Cancel TSLA"] }),
  withBook({
    id: "trading-modify",
    title: "The TSLA limit's Modify: a draft staged replacing it, the ticket opens on it",
    url: "?view=desk",
    get tree() { return tradingScene(); },
    book: PAPER,
    settings: tradingOpen("orders"),
    press: ["Modify TSLA"],
  }),
);

/** The Agent's frames as the kernel streams them, trimmed from a real Claude Code session (`panel_walk.py`). */
const AGENT_SESSION = "00000000-0000-4000-8000-000000000030";
const acp = (update: object): [string, unknown] => ["update", { sessionId: AGENT_SESSION, update }];
const chunk = (kind: "agent_thought_chunk" | "agent_message_chunk", text: string) => acp({ sessionUpdate: kind, content: { type: "text", text } });
const call = (id: string, name: string, status: "pending" | "in_progress" | "completed") =>
  acp({ sessionUpdate: status === "completed" ? "tool_call_update" : "tool_call", toolCallId: id, title: name, status, _meta: { claudeCode: { toolName: name } } });
const THINKING: [string, unknown][] = [chunk("agent_thought_chunk", "The user wants the trend on the active chart. "), chunk("agent_thought_chunk", "I'll read the chart's view and bars first.")];
const READ: [string, unknown][] = [...THINKING, call("t1", "mcp__taji__read", "pending"), call("t1", "mcp__taji__read", "completed"), call("t2", "mcp__taji__read", "pending"), call("t2", "mcp__taji__read", "completed")];
const ANSWER =
  "**Trend: up.** SPY on 1D has made higher highs and higher lows since early September, and it closed above its 20-day average every session this month.\n\n| Signal | Reading |\n|---|---|\n| Last close | 776.50 |\n| 20-day average | 770.00 |\n| Swing high | 780.00 |\n\nWatch 780.00: a daily close above it extends the move.";
const AGENTS = [
  { id: "claude", name: "Claude Code", installed: true, why: null, last: true },
  { id: "codex", name: "Codex", installed: true, why: null, last: false },
  { id: "antigravity", name: "Antigravity", installed: true, why: null, last: false },
  { id: "grok", name: "Grok Build", installed: true, why: null, last: false },
];
/** Claude Code's options as claude-agent-acp 0.99.0 serves them (three of its models), less bypass. */
const CLAUDE_CONFIG = [
  {
    id: "mode",
    name: "Mode",
    category: "mode",
    type: "select",
    currentValue: "auto",
    options: [
      { value: "default", name: "Manual", description: "Always ask before making changes" },
      { value: "acceptEdits", name: "Accept edits", description: "Automatically accept all file edits" },
      { value: "plan", name: "Plan", description: "Create a plan before making changes" },
      { value: "auto", name: "Auto", description: "Claude handles permission decisions" },
    ],
  },
  {
    id: "model",
    name: "Model",
    category: "model",
    type: "select",
    currentValue: "opus",
    options: [
      { value: "opus", name: "Opus 5.5", description: "For complex work and everyday tasks" },
      { value: "fable", name: "Fable 5.1", description: "For your toughest challenges" },
      { value: "sonnet", name: "Sonnet 5.5", description: "Most efficient for simpler tasks" },
    ],
  },
  {
    id: "effort",
    name: "Effort",
    category: "thought_level",
    type: "select",
    currentValue: "medium",
    options: ["Default", "Low", "Medium", "High", "Xhigh", "Max"].map((name) => ({ value: name.toLowerCase(), name })),
  },
  { id: "fast", name: "Fast mode", description: "Faster responses on supported models", category: "model_config", type: "boolean", currentValue: false },
  { id: "ultracode", name: "Ultracode", description: "Dynamic workflows on every task, at any effort level", category: "model_config", type: "boolean", currentValue: false },
];
/** Codex's as codex-acp 2.5.0 serves them, less full access. */
const CODEX_CONFIG = [
  {
    id: "mode",
    name: "Mode",
    category: "mode",
    type: "select",
    currentValue: "agent",
    options: [
      { value: "read-only", name: "Read-only", description: "Requires approval to edit files and access the internet." },
      { value: "workspace-write", name: "Workspace access", description: "Edit workspace files; ask before writing outside the workspace or accessing the network." },
      { value: "agent", name: "Auto review", description: "Only ask for actions detected as potentially unsafe" },
    ],
  },
  { id: "collaboration_mode", name: "Collaboration mode", category: "collaboration_mode", type: "select", currentValue: "default", options: [{ value: "default", name: "Default" }, { value: "plan", name: "Plan", description: "Plan before making changes" }] },
  {
    id: "model",
    name: "Model",
    category: "model",
    type: "select",
    currentValue: "gpt-6-luna",
    options: [
      { value: "gpt-6-luna", name: "6 Luna", description: "Fast and affordable model for easier tasks." },
      { value: "gpt-5.6-terra", name: "5.6 Terra", description: "Older balanced model for straightforward work." },
    ],
  },
  { id: "reasoning_effort", name: "Reasoning effort", category: "thought_level", type: "select", currentValue: "medium", options: ["Low", "Medium", "High", "Xhigh", "Max"].map((name) => ({ value: name.toLowerCase(), name })) },
];
/** Antigravity's as `agy acp` 1.4.11 serves them: no modes. */
const ANTIGRAVITY_CONFIG = [
  { id: "model", name: "Model", category: "model", type: "select", currentValue: "gemini-4-argon", options: [{ value: "gemini-4-argon", name: "Gemini 4 Argon" }, { value: "gemini-3.8-flash", name: "Gemini 3.8 Flash" }] },
  { id: "thought_level", name: "Thinking Level", category: "thought_level", type: "select", currentValue: "medium", options: ["Low", "Medium", "High"].map((name) => ({ value: name.toLowerCase(), name })) },
];
/** Grok's as `grok agent stdio` 1.0.77 serves them: no modes. */
const GROK_CONFIG = [
  { id: "model", name: "Model", category: "model", type: "select", currentValue: "grok-4.7", options: [{ value: "grok-4.7", name: "Grok 4.7" }] },
  { id: "reasoning_effort", name: "Reasoning effort", category: "thought_level", type: "select", currentValue: "high", options: ["Xhigh", "High", "Medium", "Low"].map((name) => ({ value: name.toLowerCase(), name })) },
];
/** `config` with each option in `values` set to its value. */
const configured = (config: typeof CLAUDE_CONFIG, values: Record<string, unknown>) => config.map((one) => (one.id in values ? { ...one, currentValue: values[one.id] } : one));
/** A chat's start answer as the kernel serves it. */
const started = (agent: "claude" | "codex" | "antigravity" | "grok", values: Record<string, unknown> = {}) => ({
  status: 200,
  body: {
    session: AGENT_SESSION,
    agent,
    edit: agent === "antigravity" ? "Antigravity cannot fork a chat, so a question cannot be edited." : agent === "grok" ? "Grok cannot fork a chat, so a question cannot be edited." : null,
    images: agent !== "antigravity",
    config: configured(({ claude: CLAUDE_CONFIG, codex: CODEX_CONFIG, antigravity: ANTIGRAVITY_CONFIG, grok: GROK_CONFIG } as Record<string, typeof CLAUDE_CONFIG>)[agent], values),
  },
});
/** A card as the kernel frames it: the call merged with its last update, the kernel's own options. */
const card = (request: string, id: string, name: string, rawInput: object, options: object[], acts?: object): [string, unknown] => [
  "permission",
  { request, toolCall: { toolCallId: id, title: name, rawInput, _meta: { claudeCode: { toolName: name } } }, options, acts: acts ?? null },
];
const ONCE = { optionId: "allow-once", name: "Yes", kind: "allow_once" };
const PLAN = "## Plan: SPY's swing levels\n\n1. Write `levels.py`: read SPY's 1D bars through Taji's `read get/bars`.\n2. Mark each swing high and low over the last 60 sessions.\n3. Print the three nearest levels above and below the last close.\n\nNothing is written until you approve.";
/** ExitPlanMode's choices as the kernel passed them on in the walk: the adapter's, in its order, less bypass. */
const EXIT_PLAN = [
  { optionId: "exit-plan-default", name: "Yes, manually approve edits", kind: "allow_once" },
  { optionId: "exit-plan-clear-auto", name: "Yes, clear context (18% used) and use auto mode", kind: "allow_always" },
  { optionId: "exit-plan-auto", name: "Yes, and use auto mode", kind: "allow_always" },
  { optionId: "reject", name: "No, keep planning", kind: "reject_once" },
];
const CODEX_PLAN = [
  { optionId: "implement_plan", name: "Yes, implement this plan", kind: "allow_once" },
  { optionId: "revise_plan", name: "No, and tell Codex what to do differently", kind: "reject_once" },
];
const REJECT = { optionId: "reject", name: "No", kind: "reject_once" };
/** Claude Code's own always for a Taji tool (claude-agent-acp 0.99.0 `buildFallbackPermissionOptions`), its rule named only in the words. */
const TREE_ALWAYS = { optionId: "allow-with-updates", name: "Yes, and don't ask again for mcp__taji__read commands", kind: "allow_always" };
/** A subagent's frames as the kernel sends them on its parent (claude-agent-acp 0.99.0): the kernel's `at` stamp on each update. */
const spawn = (child: string, at: number, fields: object): [string, unknown] => ["update", { sessionId: AGENT_SESSION, at, update: { sessionUpdate: "subagent_update", sessionId: child, title: "general-purpose", capabilities: { cancel: {} }, ...fields } }];
const sent = (from: string, to: string, text: string): [string, unknown] => [
  "update",
  { sessionId: AGENT_SESSION, update: { sessionUpdate: "session_message", messageId: "toolu_01", senderSessionId: from, recipientSessionId: to, content: [{ type: "text", text }] } },
];
const QUESTION = { selector: '[data-eid="agent"] textarea', text: "What's the trend on this chart?" };
/** The head's chat switcher, named by the chat it shows: the asked question's. */
const SWITCH = `Chat ${QUESTION.text}`;
/** An AskUserQuestion as claude-agent-acp frames it to the kernel (`elicitation.js` `askUserQuestionsToCreateRequest`), the kernel's `request` added. */
const ask = (request: string, id: string, questions: { header: string; question: string; multi?: boolean; options: (string | { label: string; description: string })[] }[]): [string, unknown][] => [
  acp({ sessionUpdate: "tool_call", toolCallId: id, title: "AskUserQuestion", status: "in_progress", _meta: { claudeCode: { toolName: "AskUserQuestion" } } }),
  [
    "question",
    {
      sessionId: AGENT_SESSION,
      mode: "form",
      request,
      message: questions[0]!.question,
      toolCallId: id,
      requestedSchema: {
        type: "object",
        properties: Object.fromEntries(
          questions.flatMap((one, n) => {
            const choices = one.options.map((option) => (typeof option === "string" ? { const: option, title: option } : { const: option.label, title: option.label, description: option.description }));
            return [
              [`question_${n}`, { title: one.header, description: one.question, ...(one.multi ? { type: "array", items: { anyOf: choices } } : { type: "string", oneOf: choices }) }],
              [`question_${n}_custom`, { type: "string", title: "Other" }],
            ];
          }),
        ),
      },
    },
  ],
];
/** The SPY chart left, the `agent` pane right. */
const agentBeside = (): LayoutNode => ({
  layout: { kind: "tree", value: { root: { split: { id: 3, dir: "row", at: 14, a: { stack: { panes: [1], active: 1 } }, b: { stack: { panes: [2], active: 2 } } } }, focused: 1 } },
  popup: null,
  chart_pane_id: 1,
  sync: { symbol: false, interval: false, crosshair: false },
  panes: [
    { paneId: 1, kind: "chart", symbol: "SPY", timeframe: "D" },
    { paneId: 2, kind: "agent" },
  ],
});
/** A Claude Code chat open on Opus 5.5, the options its session serves. */
const modelled = () => ({
  url: "?view=desk",
  tree: { ...axisScene(TICKER), "agent/adapters": AGENTS },
  book: PAPER,
  settings: { "taji.agent": "float", "taji.agent.adapter": "claude" },
  answers: { "agent/start": started("claude") },
});
/** The conversation on the phone, in its sheet (`packages/kit/ui/Sheet.tsx`): a chat asked and answered, opened by the orb
 *  at rest; `land` a phone on its side, which has no orb, the sheet open from the start. */
const phoneAgent = (id: string, title: string, more: Partial<Scene> = {}, land = false): Scene => ({
  id,
  title,
  ...modelled(),
  get tree() { return {
    ...axisScene(TICKER),
    "agent/adapters": AGENTS,
    [`agent/chats/${DESK}`]: [
      { session: AGENT_SESSION, agent: "claude", title: QUESTION.text, at: new Date((NOW - 120) * 1000).toISOString() },
      { session: "00000000-0000-4000-8000-000000000016", agent: "claude", title: "Where are SPY's key levels?", at: new Date((NOW - 86400) * 1000).toISOString() },
    ],
  }; },
  chats: { [DESK]: { session: AGENT_SESSION, frames: [["prompt", { text: QUESTION.text, mentions: [], images: [] }], ...READ, chunk("agent_message_chunk", ANSWER), ["done", { stopReason: "end_turn" }]] } },
  settings: { "taji.agent": land ? "float" : "", "taji.agent.adapter": "claude" },
  width: land ? 844 : 390,
  height: land ? 390 : 844,
  touch: true,
  phone: { booted: true },
  press: land ? [] : ["Not now", "Ask your agent"],
  ...more,
});
SCENES.push(
  phoneAgent("phone-agent", "The orb tapped: the conversation at half over the chart, the grabber, the chat's title, New chat and Close in its head, the bar hidden under it"),
  phoneAgent("phone-agent-full", "The conversation's grabber dragged up: the sheet at full height", { drag: ['[data-eid="ph.sheet.grabber"]', [0, -300]], drop: true }),
  phoneAgent("phone-agent-switch", "The chat's title tapped: the desk's chats under it inside the sheet, New chat first", { click: { at: '[data-eid="agent.switch"]' } }),
  phoneAgent("phone-agent-land", "The phone on its side with the conversation open: one height, no grabber, the head one row", {}, true),
  phoneAgent("phone-agent-offline", "The conversation with the device unreachable: its card, Can't reach your device · last heard, what keeps working, a message waits here", { unreachable: true, press: ["Not now"], click: { at: '[data-eid="ph.orb"]' } }),
);
/** The phone's ticket (`src/trade/Ticket.tsx` in the kit `PhoneSheet`): a Buy 100 AAPL limit 185.00 staged on Alpaca paper, or
 *  its Sell, which opens the sheet at half. */
const phoneTicket = (id: string, title: string, more: Partial<Scene> = {}, side: "Buy" | "Sell" = "Buy"): Scene => {
  const tree = aaplTicket("limit", false);
  const [draft, ticket] = [tree[`trading/${PAPER}/draft`] as DraftNode, tree[`trading/${PAPER}/ticket`] as TicketNode];
  return {
    id,
    title,
    url: "?view=desk",
    get tree() { return side === "Buy"
        ? tree
        : { ...tree, [`trading/${PAPER}/draft`]: { ...draft, side }, [`trading/${PAPER}/ticket`]: { ...ticket, header: "AAPL · Sell limit", send: "Send — Sell 100 AAPL limit 185.00" } }; },
    book: PAPER,
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
    ...more,
  };
};
/** An account's node with its trading halted. */
const halted = (account: unknown) => ({ ...(account as object), halt: true, halt_reason: "journal unavailable: No space left on device" });
const haltedTicket = (id: string, title: string, more: Partial<Scene> = {}): Scene => {
  const scene = phoneTicket(id, title, more);
  const path = `trading/${PAPER}/account`;
  return { ...scene, tree: { ...scene.tree, [path]: halted(scene.tree[path]) } };
};
const COMMIT = '[data-eid="tk.review.commit"]';
const PLACED = "0199a1b2-0000-7000-8000-0000000005a1";
/** `phoneTicket`'s review committed and placed: the order's row working at 185.00 on its `orders`; `after` pressed on its answer. */
const phoneAnswer = (id: string, title: string, after?: string[]): Scene => {
  const scene = phoneTicket(id, title, { press: ["Review"], click: { at: COMMIT }, after, answers: { [`trading/${PAPER}/draft/place`]: { status: 202, body: { node: `trading/${PAPER}`, intent_id: PLACED } } } });
  const orders = scene.tree[`trading/${PAPER}/orders`] as Record<string, unknown>[];
  const row = {
    ...orders[0]!,
    intent_id: PLACED,
    intent: { kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Buy", qty: "100", entry: { Limit: "185.00" }, tif: "Day" } } },
    at_utc: NOW,
    line_state: "WORKING",
    limit_now: "185.00",
    stop_now: null,
    price_now: "185.00",
    resting_qty: "100",
  };
  return { ...scene, tree: { ...scene.tree, [`trading/${PAPER}/orders`]: [...orders, row] } };
};
/** `scene` moved onto the live row, renamed "Main" so its name says no stage: the stage live, every trading node and
 *  answer of the paper row's under the live row's id. */
const onLive = (scene: Scene): Scene => {
  const moved = <T,>(nodes: Record<string, T>) => Object.fromEntries(Object.entries(nodes).map(([path, node]) => [path.replace(PAPER, LIVE), node]));
  const link = scene.tree.link as LinkNode;
  return {
    ...scene,
    tree: { ...emptyBook(PAPER), ...moved(scene.tree), ui: { ...root.ui, stage: "live" }, link: { ...link, accounts: [...link.accounts, { ...LIVE_ROW, alias: "Main" }] } },
    book: LIVE,
    ...(scene.answers && { answers: moved(scene.answers) }),
  };
};
SCENES.push(
  phoneTicket("phone-ticket", "A staged draft on the phone: the ticket in the sheet at half, Buy AAPL in its head, Review at its foot"),
  phoneTicket("phone-ticket-kb", "The ticket's quantity focused: the sheet at full height, its foot on the keyboard", { type: { selector: '[data-eid="tk.qty"]', text: "100" } }),
  haltedTicket("phone-ticket-halted", "The ticket with trading halted: why, Resume trading…, and Review disabled at its foot"),
  haltedTicket("phone-ticket-resume", "Resume trading… tapped on the ticket: its confirm in a sheet over the ticket's, Resume trading over Cancel", { click: { at: '[data-eid="tk.halted.resume"]' } }),
  phoneTicket("phone-review", "Review tapped: Review order, Buy 100 AAPL @ 185.00 LMT at Alpaca paper, its estimated cost, the commit Buy 100 AAPL over Edit", { press: ["Review"] }),
  phoneTicket("phone-review-sell", "A sell's review: Estimated proceeds, the commit Sell 100 AAPL in the sell's ink", { press: ["Review"] }, "Sell"),
  phoneTicket("phone-review-offline", "The review with the device unreachable: the refusal line over the commit, the commit disabled", { press: ["Review"], unreachable: true }),
  phoneTicket("phone-stale-review", "The review with the last beat 16 s ago, the socket still open: the estimated cost grey, the stale line over the disabled commit", { press: ["Review"], silent: 16 }),
  phoneTicket("phone-answer-unknown", "The commit's answer lost: Order status unknown. Check Positions., the order and its account, Done", {
    press: ["Review"],
    click: { at: COMMIT },
    answers: { [`trading/${PAPER}/draft/place`]: { status: 500, body: null } },
  }),
  phoneAnswer("phone-answer-working", "The commit placed a limit that works: Working, Buy 100 AAPL @ 185.00 at Alpaca paper, Cancel order, View positions, Done"),
  onLive(phoneTicket("phone-review-live", "Review on a live row renamed Main: Live after Review order, the commit's line Main Live ····00009", { press: ["Review"] })),
  onLive(phoneAnswer("phone-answer-live", "The commit placed on a live row renamed Main: Live after Order, Working at Main ····00009")),
  phoneAnswer("phone-answer-cancel", "Cancel order tapped on the answer: the same sheet's Cancel order, AAPL / Buy Limit 100 @ 185.00, Cancel order over Keep order", ["Cancel order"]),
  phoneTicket("phone-stepup-review", "A send past five minutes of the last Face ID (401 passkey): Confirm it's you docked over the review, which reads Sending…", {
    press: ["Review"],
    click: { at: COMMIT },
    answers: { [`trading/${PAPER}/draft/place`]: STEP_UP },
  }),
  {
    id: "phone-reverse",
    title: "AAPL's ⋯, then Reverse position: the confirm as the sheet's review, Reverse position over Cancel",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
    press: ["Not now", "Positions", "AAPL actions", "Reverse position"],
  },
);
/** A Codex turn's tools as codex-acp v2.5.0 frames them to Taji: a shell run's output in `_meta.terminal_output_delta`
 *  (`AcpToolCallRenderer.ts:119-121`), a patch a diff per hunk (`FileChangeReporter.ts:103-142`), a Taji tool's result in
 *  `rawOutput` (`McpToolReporter.ts:46-48`). */
const CODEX_TOOLS: [string, unknown][] = [
  acp({ sessionUpdate: "tool_call", toolCallId: "c1", kind: "execute", title: "ls -la", status: "in_progress", content: [{ type: "terminal", terminalId: "c1" }], _meta: { terminal_info: { cwd: "/desk", terminal_id: "c1" } } }),
  acp({
    sessionUpdate: "tool_call_update",
    toolCallId: "c1",
    _meta: { terminal_output_delta: { terminal_id: "c1", data: ["total 48", "drwxr-xr-x  8 me  staff   256 Nov  4 09:12 .", "drwxr-xr-x  5 me  staff   160 Nov  4 09:02 ..", "-rw-r--r--  1 me  staff  1204 Nov  4 09:12 levels.py", "-rw-r--r--  1 me  staff   880 Nov  4 09:10 trend.py", "-rw-r--r--  1 me  staff  2311 Nov  4 09:08 notes.md", "-rw-r--r--  1 me  staff   412 Nov  4 09:05 spy.csv", "-rw-r--r--  1 me  staff   390 Nov  4 09:05 qqq.csv", "-rw-r--r--  1 me  staff   377 Nov  4 09:05 iwm.csv", "-rw-r--r--  1 me  staff   402 Nov  4 09:05 dia.csv", "-rw-r--r--  1 me  staff    96 Nov  4 09:03 README", ""].join("\n") } },
  }),
  acp({ sessionUpdate: "tool_call_update", toolCallId: "c1", status: "completed", _meta: { terminal_exit: { terminal_id: "c1", exit_code: 0, signal: null } } }),
  acp({
    sessionUpdate: "tool_call",
    toolCallId: "p1",
    kind: "edit",
    title: "Editing files",
    status: "in_progress",
    content: [
      { type: "diff", path: "/desk/levels.py", oldText: "def swing_high(bars):\n    return max(b.high for b in bars[-20:])\n", newText: "def swing_high(bars, n=20):\n    return max(b.high for b in bars[-n:])\n", _meta: { kind: "update" } },
      { type: "diff", path: "/desk/watch.txt", oldText: null, newText: "SPY 780.00\nQQQ 510.00\n", _meta: { kind: "add" } },
    ],
  }),
  acp({ sessionUpdate: "tool_call_update", toolCallId: "p1", status: "completed" }),
  acp({ sessionUpdate: "tool_call", toolCallId: "m1", kind: "execute", title: "mcp.taji.read", status: "in_progress", rawInput: { server: "taji", tool: "read", arguments: { route: "read/desk/d1/chart/1/view" } }, _meta: { is_mcp_tool_call: true } }),
  acp({ sessionUpdate: "tool_call_update", toolCallId: "m1", status: "completed", rawOutput: { result: { content: [{ type: "text", text: '{"symbol":"SPY","timeframe":"1D","last":776.50}' }] }, error: null } }),
];
/** Claude Code's built-ins as claude-agent-acp 0.99.0 frames them with no terminal capability: a Bash run's output a
 *  ```console fence, an Edit a diff. */
const CLAUDE_TOOLS: [string, unknown][] = [
  acp({ sessionUpdate: "tool_call", toolCallId: "b1", kind: "execute", title: "ls", status: "pending", rawInput: { command: "ls", description: "List the desk's files" }, _meta: { claudeCode: { toolName: "Bash" } } }),
  acp({ sessionUpdate: "tool_call_update", toolCallId: "b1", status: "completed", content: [{ type: "content", content: { type: "text", text: "```console\nlevels.py\nnotes.md\nspy.csv\n```" } }], _meta: { claudeCode: { toolName: "Bash" } } }),
  acp({
    sessionUpdate: "tool_call",
    toolCallId: "e1",
    kind: "edit",
    title: "Edit levels.py",
    status: "pending",
    rawInput: { file_path: "/desk/levels.py" },
    content: [{ type: "diff", path: "/desk/levels.py", oldText: "def swing_high(bars):\n    return max(b.high for b in bars[-20:])\n", newText: "def swing_high(bars, n=20):\n    return max(b.high for b in bars[-n:])\n" }],
    _meta: { claudeCode: { toolName: "Edit" } },
  }),
  acp({ sessionUpdate: "tool_call_update", toolCallId: "e1", status: "completed", _meta: { claudeCode: { toolName: "Edit" } } }),
];
const TODOS = ["Read the chart's view and bars", "Find the swing highs and lows", "Draw the levels on the chart"];
/** A small chart the agent returns as an image (an SVG, base64). */
const AGENT_IMAGE = btoa(
  '<svg xmlns="http://www.w3.org/2000/svg" width="320" height="120"><rect width="320" height="120" fill="#0f0f0f"/><polyline fill="none" stroke="#1fc7a0" stroke-width="2" points="0,100 40,90 80,95 120,70 160,75 200,50 240,55 280,30 320,20"/></svg>',
);
/** Claude Code's commands as claude-agent-acp sends them after a session's setup (`acp-agent.js:8229-8262`), trimmed. */
const CLAUDE_COMMANDS = acp({
  sessionUpdate: "available_commands_update",
  availableCommands: [
    { name: "compact", description: "Clear conversation history but keep a summary in context", input: { hint: "<optional custom summarization instructions>" } },
    { name: "context", description: "Visualize current context usage as a colored grid", input: null },
    { name: "cost", description: "Show the total cost and duration of the current session", input: null },
    { name: "init", description: "Initialize a new AGENTS.md file with codebase documentation", input: null },
    { name: "review", description: "Review a pull request", input: null },
    { name: "security-review", description: "Complete a security review of the pending changes on the current branch", input: null },
  ],
});
/** Two chart crops as PNGs, a question's images. */
const CHART_A = "iVBORw0KGgoAAAANSUhEUgAAAPAAAACWCAIAAABvmpKCAAACh0lEQVR42u3dwXGDMBRFUZbZpZt0kMJSRtpMBSnAQySC9P0knzssWWA4IzQ2yMe7tFGHUyCgJaAloCWgBbQEtAS0BLQEtICWgJYG9fPxCbSABlpAS0BLQAtooAU00AJaAloCWi/k+HEDWum9fX8BLaCBFtAS0BLQAhpoAQ20gJaAloDWhZoX+MxKiOPHDWiggQYaaKAFNNACGmgBDTTQQAMNdBFcoAU00EDvBbr/YwK9vOO/h65+KwXigVbjQgINNNBAC2igBTTQAhpooIEGGugy0M1jABpooIEG+h7oJqazHQaCvh/Qm4MeODr+G3TlPH550M1zlPxcZdMr0EADDTTQQAMNNNBAAw000EADDTTQQANdfZBAAw30YNAFxwA00JeHz3lvXA8EXdCxruOcB2KABvouBaCBBhpooIEGGmiggQYaaKCBBjoAdNQ3pEBPBD1w1U2ggQYaaKDDMCVMe4BeA3TC6LjEPB7oips10EADDTTQQAMNNNBAAw000EADnQQ6IaCBBnpc8xa0BPrqfOD+D0xAR4OOeuP6idcC6ArQ/QPPEksIJLQ/6IKzDzTQQAMNNNBAAw000EADDTTQQAMNdD7oyjMJ9DNBV1oB+qUCGmig52OqnH3u8cfxOgWdMDomzOOBBhpooIEGWkADLaCBBhpooIEGWkADLaBngu7fgeO1QVe+cZ1gBWigg9ZFBhpooIEGGmgBDbSABlpAAw000EAD3bVDvxWgBbSABlq7gm7eSYEW0EALaAloAQ20gAZaQAOtnUFLQEtDQQ/cQaoD3QxoAS0BLQEtoIEW0EALaAloCWgBLQEtAS0BLQEtoCWgJaAloCWgBbQEtAS0BLQEtICW8vsFkBMn2wZoBowAAAAASUVORK5CYII=";
const CHART_B = "iVBORw0KGgoAAAANSUhEUgAAAPAAAACWCAIAAABvmpKCAAACz0lEQVR42u3dzXHCMBCAUY7c0k06oLCUkTapINyZYINWq5X0vuHoAWQ/8A/GvnxJC3UxCwS0BLQEtAS0gJaAloCWgJaAFtAS0BLQEtAS0AJaAloCWgJaAlpAS0C/1fX3p3ECCWgBDbRmB52ACWgBLQEtoIEW0EALaKAFtFQF9OOZnx9vTSABLaCB1uygEzDNBfr+fQMFaKAFNNACGmglgf6PwmKg7bACDbSABlpAAw30WUyHCzIBdMIeG9BAAy2gi4F+PPPzA2iggRbQQAtooNUF9CGFNUD7fR5ooIEGujPofqMAehfQ57c+P95MBxrosK/PBNDnXwJooIEGeiHQh0saaKCBBhpooIGOA72J+PVB93sJoIEGOt7xyfkANNBAAz0P6PZRBJ7FBfQioBMW5Bqg2z/YQAMNdHAJm2RAA70N6BdvawfQhxSABhpooIEGugF0wrIAOgN0wn8IgN4FdMJqrtSfYhLu5QU00EADDXQo6MDfxoEGegXQ7bsrQEe+v4FXUpwL9MejmAJ05llcQAPd/QsY6FqgExYk0FFggAYaaKCBBhpooKcHnVDl+xJl/rr+4pyktIsCAw000EBHU+g3CqCBBhrocaArNwXowH95AQ000DHzodTl64EGejzowGOLQAMNNNDzgD4/wcCb9AEdeSgGaKCBLgc64fgm0EADDXQ66IHvAWig9wIdOAqggQY6+BkS7pgDNNBAAw000EADDTTQ3UdR4cLvQC/yoQIaaKCBBhpooJUQ0EBvCrrr2gNoxcseuDk0/AwqoIEuBLp9uwhooJcCHTgfgAYaaAENtIAGGuhU2Y17bEALaKCBBhpooIHWXgEtoMutqYBWIdDtAS2gtRPoUnuuQAtoCWgBDbSABlpAAy2gJaAFNNACGmgJaAEtAS0BLQEtAS2gJaAloCWgJaAFtAS0BLQEtICWgJaAloCWgBbQEtBSsf4AIzon21habHMAAAAASUVORK5CYII=";
/** The Agent open with Claude Code remembered: it starts, and the question is sent; `tree` laid over the desk's. */
/** The shipped playbooks a chart's symbol fills alone (`agent/skills/taji/playbooks/`), as `read/desk/<id>/playbooks` lists them, each param but the filled one left out. */
const SHIPPED_PLAYBOOKS = (
  [
    ["gap-day", "It gapped this morning. What do days like this usually do?"],
    ["index-day-trade", "Where are the levels today, and do they hold?"],
    ["order-flow", "What is the tape and the book doing at this price?"],
    ["premium", "At today's implied volatility, did the stock move more than its options priced?"],
  ] as const
).map(([id, question]) => ({ id, question, params: { symbol: { about: null, default: "equity:SPY", fills: "symbol" } }, origin: "taji", needs: [], readiness: [] }));
const asking = (frames: [string, unknown][], tree: Tree = {}) => ({
  url: "?view=desk",
  tree: { ...axisScene(TICKER), "agent/adapters": AGENTS, ...tree },
  book: PAPER,
  settings: { "taji.agent": "float", "taji.agent.adapter": "claude" },
  answers: { "agent/start": started("claude") },
  enter: QUESTION,
  after: ["Send message"],
  agent: frames,
});

const CODEX_SIGN_IN = "https://auth.openai.com/oauth/authorize?response_type=code&client_id=app&state=s";
/** Codex picked, its start refused for want of a sign-in that opens in the browser, `agent/adapters` holding the run at `run`. */
const signInScene = (id: string, title: string, run: { state: string; url: string | null; why: string | null }) => ({
  id,
  title,
  url: "?view=desk",
  get tree() { return { ...axisScene(TICKER), "agent/adapters": AGENTS.map((one) => (one.id === "codex" ? { ...one, last: true, sign_in: run } : { ...one, last: false })) }; },
  book: PAPER,
  settings: { "taji.agent": "float", "taji.agent.adapter": "codex" },
  answers: {
    "agent/start": { status: 401, body: { error: "login", reason: "Sign in to Codex in your browser from the Agent panel, then start again." } },
    "agent/sign_in": { status: 200, body: { ...run, state: run.state === "asked" ? "opening" : run.state } },
  },
});

SCENES.push(
  {
    id: "agent-picker",
    title: "The AI Agent open for the first time: one sentence, Connect Claude Code, Codex behind Other apps",
    url: "?view=desk",
    get tree() { return { ...axisScene(TICKER), "agent/adapters": AGENTS.map((one) => ({ ...one, last: false })) }; },
    book: PAPER,
    settings: { "taji.agent": "float" },
  },
  {
    id: "agent-brokerage-pick",
    title: "No agent app connected, an empty desk: Link a brokerage pressed, the brokerages Connections lists in a popover over the box",
    url: "?view=desk",
    get tree() { return { ...axisScene(TICKER), agent: AGENT_APPS_FRESH, "agent/adapters": AGENTS }; },
    book: PAPER,
    settings: { "taji.agent": "float" },
    press: ["Link a brokerage"],
  },
  {
    id: "agent-missing",
    title: "The picker with Claude Code not installed: Connect Codex, Claude Code behind Other apps with its reason",
    url: "?view=desk",
    get tree() { return { ...axisScene(TICKER), "agent/adapters": [{ ...AGENTS[0], installed: false, why: "Claude Code is not installed on this device." }, AGENTS[1]] }; },
    book: PAPER,
    settings: { "taji.agent": "float" },
  },
  {
    id: "agent-error",
    title: "Claude Code needs its sign-in: the start refused in the vendor's words, Try again and Pick another agent",
    url: "?view=desk",
    get tree() { return { ...axisScene(TICKER), "agent/adapters": AGENTS }; },
    book: PAPER,
    settings: { "taji.agent": "float", "taji.agent.adapter": "claude" },
    answers: { "agent/start": { status: 401, body: { error: "login", reason: "Sign in to Claude Code in the Terminal window that opened, then start again." } } },
  },
  signInScene("agent-sign-in", "Codex needs its sign-in: Sign in to Codex, its own page in the browser, Open sign-in page", { state: "asked", url: null, why: null }),
  signInScene("agent-sign-in-open", "Codex's sign-in running, its page open in the browser: Finish signing in, Open again", { state: "open", url: CODEX_SIGN_IN, why: null }),
  signInScene("agent-signed-in", "Codex's sign-in landed: Signed in to Codex, Codex is connected, Start Codex", { state: "landed", url: CODEX_SIGN_IN, why: null }),
  (({ tree, answers }) => phoneAgent("phone-agent-sign-in", "The orb tapped with Codex not signed in: Sign in to Codex in the sheet, Open sign-in page", { tree, answers, settings: { "taji.agent": "", "taji.agent.adapter": "codex" } }))(
    signInScene("", "", { state: "asked", url: null, why: null }),
  ),
  {
    id: "agent-mode",
    title: "A chat started in Auto, the mode picker open by the composer: Claude Code's Manual, Accept edits, Plan and Auto",
    ...modelled(),
    press: ["Mode"],
  },
  {
    id: "agent-model",
    title: "The model picker open over the composer: three models with their captions, Effort, the Fast mode and Ultracode switches",
    ...modelled(),
    press: ["Model"],
  },
  {
    id: "agent-model-pick",
    title: "Sonnet 5.5 picked, High effort and Fast mode on: each set sent at once, the trigger reading Sonnet 5.5 High ↯, kept for the next start",
    ...modelled(),
    press: ["Model", "Sonnet 5.5", "High", "Fast mode"],
  },
  {
    id: "agent-float",
    title: "The Agent floating: Taji glass at 420×560 centred over the chart card above the composer, the chart at full width",
    ...modelled(),
    settings: { ...modelled().settings, "taji.agent": "float" },
  },
  {
    id: "agent-float-sized",
    title: "The floating Agent resized to 560×720 by its corner, the size kept",
    ...modelled(),
    settings: { ...modelled().settings, "taji.agent": "float", "taji.agent.size": { w: 560, h: 720 } },
  },
  lazy(
    {
      id: "chat-float",
      title: "The conversation floating at its first place, centred on the chart card with its foot a gap above the composer's rest, mid-answer: its head's chat switcher, Place as pane, Pop out and ✕",
      popout: true,
      settings: { "taji.agent": "float", "taji.agent.adapter": "claude" },
    },
    ["url", "tree", "book", "answers", "enter", "after", "agent"],
    () => asking([...READ, chunk("agent_message_chunk", ANSWER.slice(0, 120))]),
  ),
  lazy(
    {
      id: "chat-pane",
      title: "The conversation placed as a pane right of the SPY chart, mid-answer: no head of its own, its chat switcher, Float and Pop out in the pane's head",
      get tree() { return { ...axisScene(TICKER), "agent/adapters": AGENTS, [`desk/${DESK}/layout`]: agentBeside() }; },
      popout: true,
    },
    ["url", "book", "settings", "answers", "enter", "after", "agent"],
    () => asking([...READ, chunk("agent_message_chunk", ANSWER.slice(0, 120))]),
  ),
  lazy(
    {
      id: "chat-pane-page",
      title: "Connections open over a desk whose Agent pane holds the conversation: it floats over the page at its first place, mid-answer",
      url: "?view=connections",
      get tree() { return { ...axisScene(TICKER), ...CONNECTIONS, "agent/adapters": AGENTS, [`desk/${DESK}/layout`]: agentBeside() }; },
      popout: true,
    },
    ["book", "settings", "answers", "enter", "after", "agent"],
    () => asking([...READ, chunk("agent_message_chunk", ANSWER.slice(0, 120))]),
  ),
  {
    id: "chat-pane-out",
    title: "The Agent pane right of the SPY chart while the conversation is in its own window: The conversation is in its own window, and Bring back",
    url: "?view=desk",
    get tree() { return { ...axisScene(TICKER), "agent/adapters": AGENTS, [`desk/${DESK}/layout`]: agentBeside() }; },
    book: PAPER,
    popout: true,
    settings: { "taji.agent": "window", "taji.agent.adapter": "claude" },
  },
  lazy(
    {
      id: "chat-page",
      title: "The conversation floating over Connections at its first place, mid-answer: a page leaves it where it floats",
      url: "?view=connections",
      get tree() { return { ...axisScene(TICKER), ...CONNECTIONS, "agent/adapters": AGENTS }; },
      settings: { "taji.agent": "float", "taji.agent.adapter": "claude" },
    },
    ["book", "answers", "enter", "after", "agent"],
    () => asking([...READ, chunk("agent_message_chunk", ANSWER.slice(0, 120))]),
  ),
  lazy({ id: "agent-thinking", title: "The question sent: its bubble, the agent thinking, Stop in the composer" }, ["url", "tree", "book", "settings", "answers", "enter", "after", "agent"], () => asking(THINKING)),
  lazy(
    {
      id: "agent-streaming",
      title: "The answer streaming in: Thought folded, the two Taji reads done, the message part-way, Stop",
    },
    ["url", "tree", "book", "settings", "answers", "enter", "after", "agent"],
    () => asking([...READ, chunk("agent_message_chunk", ANSWER.slice(0, 120))]),
  ),
  lazy({ id: "agent-tool", title: "The turn done: Thought, a row per Taji tool with its tick, the answer's markdown and table" }, ["url", "tree", "book", "settings", "answers", "enter", "after", "agent"], () => asking([...READ, chunk("agent_message_chunk", ANSWER), ["done", { stopReason: "end_turn" }]])),
  lazy(
    {
      id: "agent-card",
      title: "A drawing asked for: the drawing's `call` row waiting on its card, the input, Allow and Reject, no always",
    },
    ["url", "tree", "book", "settings", "answers", "enter", "after", "agent"],
    () => asking([
      ...THINKING,
      call("t3", "mcp__taji__call", "pending"),
      card("1", "t3", "mcp__taji__call", { route: "verb/desk/d1/chart/1/add_annotation", body: { primitive: { kind: "horizontal", payload: { anchor: { kind: "price_only", price: 780.00 } } }, style: { width: "medium", line_style: "solid" } } }, [ONCE, REJECT]),
    ]),
  ),
  (() => {
    const acted = (seq: number, call: string, title: string, node: string) => ({
      ...{ seq, at_utc: NOW - 60 + seq, kind: "acted", title, who: "agent", call, desk: DESK, node, undo: null, client: null },
      agent: { session: AGENT_SESSION, agent: "claude", name: "Claude Code" },
      ...{ account: null, approval: null, instrument: null, order: null, price: null, qty: null, side: null, source: null, stop: null, venue: null, was: null, words: null },
    });
    const done = (id: string, route: string, body: object, answer: object): [string, unknown][] => [
      acp({ sessionUpdate: "tool_call", toolCallId: id, title: "mcp__taji__call", status: "pending", rawInput: { route, body }, _meta: { claudeCode: { toolName: "mcp__taji__call" } } }),
      acp({ sessionUpdate: "tool_call_update", toolCallId: id, status: "completed", content: [{ type: "content", content: { type: "text", text: JSON.stringify(answer) } }], _meta: { claudeCode: { toolName: "mcp__taji__call" } } }),
    ];
    const scene = asking([
      ...THINKING,
      ...done("t3", `verb/desk/${DESK}/layout/add_pane`, { kind: "chain", symbol: "AAPL" }, { node: `desk/${DESK}/layout`, pane_ids: [7] }),
      ...done("t4", `verb/desk/${DESK}/chart/1/set_symbol`, { symbol: "equity:NVDA" }, { node: `desk/${DESK}/chart/1/view`, seq: 12 }),
      ...done("t5", `verb/desk/${DESK}/layout/popup`, { kind: "alerts" }, { node: `desk/${DESK}/layout`, pane_ids: [8] }),
      chunk("agent_message_chunk", "I opened AAPL's option chain beside the chart and switched the chart to NVDA."),
      ["done", { stopReason: "end_turn" }],
    ]);
    return {
      id: "chat-cards",
      title: "A reply that opened an AAPL option chain and switched the chart to NVDA, its tool calls folded: under 3 tool calls a card per act, its kind, symbol and Show; the alerts popup, which no acted event names, has none",
      ...scene,
      get tree() { return {
        ...scene.tree,
        events: { seq: 2, rows: [acted(1, "t3", "add pane", `desk/${DESK}/layout`), acted(2, "t4", "set symbol", `desk/${DESK}/chart/1/view`)] },
        // The chain a tab behind the chart, so its body reads nothing.
        [`desk/${DESK}/layout`]: {
          layout: { kind: "tree", value: { root: { stack: { panes: [1, 7], active: 1 } }, focused: 1 } },
          popup: null,
          chart_pane_id: 1,
          sync: { symbol: false, interval: false, crosshair: false },
          panes: [
            { paneId: 1, kind: "chart", symbol: "equity:NVDA", timeframe: "D" },
            { paneId: 7, kind: "chain" },
          ],
        } satisfies LayoutNode,
      }; },
    };
  })(),
  lazy(
    {
      id: "agent-read",
      title: "A read asked for: the `read` card offering Claude Code's Always allow, and the rule it keeps",
    },
    ["url", "tree", "book", "settings", "answers", "enter", "after", "agent"],
    () => asking([
      ...THINKING,
      call("t1", "mcp__taji__read", "pending"),
      card("1", "t1", "mcp__taji__read", { route: "read/desk/d1/chart/1/view" }, [ONCE, TREE_ALWAYS, REJECT]),
    ]),
  ),
  lazy(
    {
      id: "agent-order",
      title: "An order door's place naming no account, live: the kernel answered the chat's prompt itself, so the call waits with no Allow or Reject, and Taji's own card docks under the head: Live, Place order, Buy 100 MSFT at 410.00 limit · $41,000.00 · no stop, An order that names no account waits for your approval.",
    },
    ["url", "tree", "book", "settings", "answers", "enter", "after", "agent"],
    () => asking([...THINKING, call("t4", "mcp__taji__order", "pending")], {
      link: linked({ accounts: [clone(ROWS[0]!), PAPER_ROW, LIVE_ROW] }),
      approvals: [
        parked(
          "01a1d1b3-aa55-76d7-a9a4-0000000000d1",
          "orders/equity/place",
          { live: true },
          null,
          "MSFT · BUY · LIMIT 410.00 · 100 shares · DAY",
          null,
          { session: AGENT_SESSION, agent: "claude", name: "Claude Code" },
          "An order that names no account waits for your approval.",
          MSFT_STAKES,
        ),
      ],
    }),
  ),
  lazy(
    {
      id: "agent-order-sends",
      title: "An order naming the live account, its approvals off: the chat's own prompt is the only gate, drawn as the stakes card in the call, Live, Place order, Buy 100 MSFT at 410.00 limit · $41,000.00 · no stop, the input folded under Details, Decline and Place order",
    },
    ["url", "tree", "book", "settings", "answers", "enter", "after", "agent"],
    () => asking(
      [
        ...THINKING,
        call("t4", "mcp__taji__order", "pending"),
        card(
          "1",
          "t4",
          "mcp__taji__order",
          { route: "verb/trading/orders/equity/place", body: { account: LIVE, kind: { Order: { instrument: { Equity: { symbol: "MSFT" } }, side: "Buy", qty: "100", entry: { Limit: "410" }, tif: "Day" } } } },
          [ONCE, REJECT],
          {
            account: LIVE,
            on: [["route", "verb/trading/orders/equity/place"]],
            order: { ...CARD_ORDER, account: LIVE, live: true, legs: [{ side: "buy", qty: "100", symbol: "MSFT", effect: null, type: "limit", limit: "410", stop: null, trail: null, offset: null, notional: null }], tif: "day" },
            stakes: MSFT_STAKES,
            waits: null,
          },
        ),
      ],
      { link: linked({ accounts: [clone(ROWS[0]!), PAPER_ROW, { ...LIVE_ROW, approvals: false }] }) },
    ),
  ),
  lazy(
    {
      id: "agent-order-paper",
      title: "A staged draft placed on a paper row: the card says Sell 10 AAPL · Stop limit · stop 189.00 · limit 190.00 · GTC, its exit's take and stop, to the paper row's face, Paper, no real money",
    },
    ["url", "tree", "book", "settings", "answers", "enter", "after", "agent"],
    () => asking(
      [
        ...THINKING,
        call("t4", "mcp__taji__order", "pending"),
        card("1", "t4", "mcp__taji__order", { route: `verb/trading/${PAPER_ROW.id}/draft/place`, body: { rev: "0193f1c2-7a00-7000-8000-000000000001" } }, [ONCE, REJECT], {
          on: [["route", `verb/trading/${PAPER_ROW.id}/draft/place`]],
          order: {
            ...CARD_ORDER,
            account: PAPER_ROW.id,
            live: false,
            legs: [{ side: "sell", qty: "10", symbol: "AAPL", effect: null, type: "stop_limit", limit: "190", stop: "189", trail: null, offset: null, notional: null }],
            exits: [{ qty: "10", take: "180", stop: "195", limit: null }],
            tif: "gtc",
          },
        }),
      ],
      { link: linked({ accounts: [clone(ROWS[0]!), PAPER_ROW, LIVE_ROW] }) },
    ),
  ),
  lazy(
    {
      id: "agent-order-unresolved",
      title: "A draft place at a rev no draft holds: the card says Place and the kernel's words, the draft changed, nothing placed; the account's face, Paper",
    },
    ["url", "tree", "book", "settings", "answers", "enter", "after", "agent"],
    () => asking(
      [
        ...THINKING,
        call("t4", "mcp__taji__order", "pending"),
        card("1", "t4", "mcp__taji__order", { route: `verb/trading/${PAPER_ROW.id}/draft/place`, body: { rev: "r9" } }, [ONCE, REJECT], {
          on: [["route", `verb/trading/${PAPER_ROW.id}/draft/place`]],
          order: { ...CARD_ORDER, account: PAPER_ROW.id, live: false, said: "the draft changed since it was read; nothing placed" },
        }),
      ],
      { link: linked({ accounts: [clone(ROWS[0]!), PAPER_ROW, LIVE_ROW] }) },
    ),
  ),
  lazy(
    {
      id: "agent-order-replace",
      title: "A staged draft that replaces a working order, live: the card says Replace · Buy 100 MSFT · Limit @ 407.00 · DAY and the order it replaces, Buy 100 MSFT · Limit @ 409.00; Live, real money",
    },
    ["url", "tree", "book", "settings", "answers", "enter", "after", "agent"],
    () => asking(
      [
        ...THINKING,
        call("t4", "mcp__taji__order", "pending"),
        card("1", "t4", "mcp__taji__order", { route: `verb/trading/${LIVE}/draft/place`, body: { rev: "0193f1c2-7a00-7000-8000-000000000002", live: true } }, [ONCE, REJECT], {
          on: [["route", `verb/trading/${LIVE}/draft/place`]],
          order: {
            ...CARD_ORDER,
            act: "replace",
            account: LIVE,
            live: true,
            legs: [{ side: "buy", qty: "100", symbol: "MSFT", effect: null, type: "limit", limit: "407", stop: null, trail: null, offset: null, notional: null }],
            tif: "day",
            replaces: [{ side: "buy", qty: "100", symbol: "MSFT", effect: null, type: "limit", limit: "409", stop: null, trail: null, offset: null, notional: null }],
          },
        }),
      ],
      { link: linked({ accounts: [clone(ROWS[0]!), PAPER_ROW, LIVE_ROW] }) },
    ),
  ),
  lazy(
    {
      id: "agent-order-exits",
      title: "A cancel of a bracket whose entry filled, live: the card says the entry filled and names the two exits the venue holds, Sell 100 MSFT · Limit @ 430.00 and Stop @ 400.00; Live, real money",
    },
    ["url", "tree", "book", "settings", "answers", "enter", "after", "agent"],
    () => asking(
      [
        ...THINKING,
        call("t4", "mcp__taji__order", "pending"),
        card("1", "t4", "mcp__taji__order", { route: `verb/trading/${LIVE}/orders/0193f1c2-7a00-7000-8000-000000000003/cancel`, body: {} }, [ONCE, REJECT], {
          on: [["route", `verb/trading/${LIVE}/orders/0193f1c2-7a00-7000-8000-000000000003/cancel`]],
          order: {
            ...CARD_ORDER,
            act: "cancel",
            account: LIVE,
            live: true,
            legs: [
              { side: "sell", qty: "100", symbol: "MSFT", effect: null, type: "limit", limit: "430", stop: null, trail: null, offset: null, notional: null },
              { side: "sell", qty: "100", symbol: "MSFT", effect: null, type: "stop", limit: null, stop: "400", trail: null, offset: null, notional: null },
            ],
            filled: true,
            tif: "gtc",
          },
        }),
      ],
      { link: linked({ accounts: [clone(ROWS[0]!), PAPER_ROW, LIVE_ROW] }) },
    ),
  ),
  lazy(
    {
      id: "agent-order-close",
      title: "A close on a paper row: the card says Close · Buy 30 SPY · Market and that it first withdraws every working order and exit on SPY, 2 working now; Paper, no real money",
    },
    ["url", "tree", "book", "settings", "answers", "enter", "after", "agent"],
    () => asking(
      [
        ...THINKING,
        call("t4", "mcp__taji__order", "pending"),
        card("1", "t4", "mcp__taji__order", { route: `verb/trading/${PAPER_ROW.id}/positions/SPY/close`, body: {} }, [ONCE, REJECT], {
          on: [["route", `verb/trading/${PAPER_ROW.id}/positions/SPY/close`]],
          order: { ...CARD_ORDER, act: "close", account: PAPER_ROW.id, live: false, legs: [{ side: "buy", qty: "30", symbol: "SPY", effect: null, type: "market", limit: null, stop: null, trail: null, offset: null, notional: null }], withdraws: 2 },
        }),
      ],
      { link: linked({ accounts: [clone(ROWS[0]!), PAPER_ROW, LIVE_ROW] }) },
    ),
  ),
  lazy(
    {
      id: "agent-question",
      title: "The agent asks: one question answered (Answered), one open with a single and a multi select, Other typed, Send and Dismiss",
    },
    ["url", "tree", "book", "settings", "answers", "enter", "after", "agent"],
    () => asking([
      ...THINKING,
      ...ask("1", "q1", [{ header: "Symbol", question: "Which symbol should I look at?", options: ["SPY", "QQQ"] }]),
      ["answered", { request: "1", action: "accept" }],
      call("q1", "AskUserQuestion", "completed"),
      ...ask("2", "q2", [
        { header: "Timeframe", question: "Which timeframe?", options: ["1D", "1W", "1M"] },
        { header: "Signals", question: "Which signals should I read?", multi: true, options: ["Trend", "Volume", "Levels"] },
      ]),
    ]),
  ),
  lazy(
    {
      id: "agent-question-described",
      title: "The agent asks with a header and options that each carry a description: the stacked option cards, Other, Send and Dismiss",
    },
    ["url", "tree", "book", "settings", "answers", "enter", "after", "agent"],
    () => asking([
      ...THINKING,
      ...ask("1", "q1", [
        {
          header: "Chart setup",
          question: "You already keep a layout named 'Swing' on this desk. How should I set up the chart?",
          options: [
            { label: "New layout", description: "I make a layout named 'Momentum' and add the indicators to it." },
            { label: "Reuse 'Swing'", description: "I add the indicators to your 'Swing' layout and leave its drawings." },
            { label: "I'll set it up", description: "You arrange the chart; tell me when it is ready and I'll read it." },
          ],
        },
      ]),
    ]),
  ),
  lazy(
    {
      id: "agent-card-key",
      title: "The read card answered by ⌘⌥Y from the composer: Always allow, the row running on",
      key: "Meta+Alt+KeyY",
    },
    ["url", "tree", "book", "settings", "answers", "enter", "after", "agent"],
    () => asking([
      ...THINKING,
      call("t1", "mcp__taji__read", "pending"),
      card("1", "t1", "mcp__taji__read", { route: "read/desk/d1/chart/1/view" }, [ONCE, TREE_ALWAYS, REJECT]),
    ]),
  ),
  lazy(
    {
      id: "agent-tools-running",
      title: "A turn mid-work: the Taji reads done, a sentence, then two tools running with their spinners",
    },
    ["url", "tree", "book", "settings", "answers", "enter", "after", "agent"],
    () => asking([
      ...READ,
      chunk("agent_message_chunk", "Now the layout's indicators, to check the trend's strength."),
      call("t5", "mcp__taji__read", "in_progress"),
      call("t6", "mcp__taji__call", "in_progress"),
    ]),
  ),
  lazy(
    {
      id: "agent-tool-states",
      title: "Tool states after Stop: a read done, a drawing rejected on its card, a read canceled mid-run, Stopped.",
    },
    ["url", "tree", "book", "settings", "answers", "enter", "after", "agent"],
    () => asking([
      ...THINKING,
      call("t1", "mcp__taji__read", "pending"),
      call("t1", "mcp__taji__read", "completed"),
      call("t3", "mcp__taji__call", "pending"),
      card("1", "t3", "mcp__taji__call", { route: "verb/desk/d1/chart/1/add_annotation" }, [ONCE, REJECT]),
      ["answered", { request: "1", option: "reject" }],
      call("t2", "mcp__taji__read", "in_progress"),
      ["done", { stopReason: "cancelled" }],
    ]),
  ),
  lazy(
    {
      id: "agent-playbooks",
      title: "Claude Code started on a new chat: the playbook questions on the chart's symbol over the box, no generic starters",
      enter: undefined,
      after: undefined,
    },
    ["url", "tree", "book", "settings", "answers", "agent"],
    () => asking([], { [`desk/${DESK}/playbooks`]: SHIPPED_PLAYBOOKS }),
  ),
  lazy(
    {
      id: "agent-usage",
      title: "The turn done and its usage reported: the context ring beside Send, pressed open on its share, tokens and cost",
      after: ["Send message", "Context 21% used"],
    },
    ["url", "tree", "book", "settings", "answers", "enter", "agent"],
    () => asking([...READ, chunk("agent_message_chunk", ANSWER), acp({ sessionUpdate: "usage_update", used: 41000, size: 200000, cost: { amount: 0.08, currency: "USD" } }), ["done", { stopReason: "end_turn" }]]),
  ),
  lazy(
    {
      id: "agent-retry",
      title: "A turn that failed: the agent's words, then Retry under them to ask the same question again",
    },
    ["url", "tree", "book", "settings", "answers", "enter", "after", "agent"],
    () => asking([...THINKING, ["error", { error: "Claude Code's usage limit was reached. It resets at 5pm." }]]),
  ),
  lazy(
    {
      id: "agent-history",
      title: "The title's chat history open: New chat, this chat marked, an older chat of the desk under it",
      get tree() { return {
      ...axisScene(TICKER),
      "agent/adapters": AGENTS,
      [`agent/chats/${DESK}`]: [
        { session: AGENT_SESSION, agent: "claude", title: QUESTION.text, at: new Date((NOW - 120) * 1000).toISOString() },
        { session: "00000000-0000-4000-8000-000000000016", agent: "claude", title: "Where are SPY's key levels?", at: new Date((NOW - 86400) * 1000).toISOString() },
      ],
    }; },
      after: ["Send message", SWITCH],
    },
    ["url", "book", "settings", "answers", "enter", "agent"],
    () => asking([...READ, chunk("agent_message_chunk", ANSWER), ["done", { stopReason: "end_turn" }]]),
  ),
  lazy(
    {
      id: "agent-ended",
      title: "The session gone: the turn's note, the composer saying This chat has ended. Ask to reopen it",
    },
    ["url", "tree", "book", "settings", "answers", "enter", "after", "agent"],
    () => asking([...THINKING, ["closed", {}]]),
  ),
  lazy(
    {
      id: "agent-tool-output",
      title: "Codex's tools with what they returned: a shell run's output folded to Show all, a patch's diffs, a Taji tool's text in its Result",
      settings: { "taji.agent": "float", "taji.agent.adapter": "codex" },
      answers: { "agent/start": started("codex") },
    },
    ["url", "tree", "book", "enter", "after", "agent"],
    () => asking(CODEX_TOOLS),
  ),
  lazy(
    {
      id: "agent-notice",
      title: "An agent's notice between its thoughts and its answer: quiet, its mark in the guard hue for a warning",
    },
    ["url", "tree", "book", "settings", "answers", "enter", "after", "agent"],
    () => asking([
      ...THINKING,
      acp({ sessionUpdate: "notice", severity: "warning", title: "Auto mode unavailable", description: "This chat asks before each tool until your plan allows Auto." }),
      acp({ sessionUpdate: "notice", severity: "info", title: "Context compacted" }),
      chunk("agent_message_chunk", ANSWER),
      ["done", { stopReason: "end_turn" }],
    ]),
  ),
  lazy(
    {
      id: "agent-image",
      title: "An image in the agent's reply, under its words",
    },
    ["url", "tree", "book", "settings", "answers", "enter", "after", "agent"],
    () => asking([chunk("agent_message_chunk", "Here is the chart I drew:"), acp({ sessionUpdate: "agent_message_chunk", content: { type: "image", mimeType: "image/svg+xml", data: AGENT_IMAGE } }), ["done", { stopReason: "end_turn" }]]),
  ),
  lazy(
    {
      id: "agent-claude-tools",
      title: "Claude Code's own tools in Manual: its plan updated in place, a Bash run's output, an Edit's diff, and a Bash card waiting on its command",
      settings: { "taji.agent": "float", "taji.agent.adapter": "claude" },
      answers: { "agent/start": started("claude", { mode: "default" }) },
    },
    ["url", "tree", "book", "enter", "after", "agent"],
    () => asking([
      acp({ sessionUpdate: "plan", entries: TODOS.map((content) => ({ content, status: "pending", priority: "medium" })) }),
      acp({ sessionUpdate: "plan", entries: TODOS.map((content, n) => ({ content, status: ["completed", "in_progress", "pending"][n], priority: "medium" })) }),
      ...CLAUDE_TOOLS,
      call("b2", "Bash", "pending"),
      card("1", "b2", "Bash", { command: "python3 levels.py SPY", description: "Print SPY's swing levels" }, [ONCE, REJECT]),
    ]),
  ),
  lazy(
    {
      id: "agent-refusal",
      title: "A refused turn: the reply so far, then the refusal in the user's words",
    },
    ["url", "tree", "book", "settings", "answers", "enter", "after", "agent"],
    () => asking([...THINKING, chunk("agent_message_chunk", "I can't help with"), ["done", { stopReason: "refusal" }]]),
  ),
  lazy(
    {
      id: "agent-plan",
      title: "Claude Code in Plan: ExitPlanMode's card with the plan drawn under its title, Approve Plan and its four choices, no bypass",
      answers: { "agent/start": started("claude", { mode: "plan" }) },
    },
    ["url", "tree", "book", "settings", "enter", "after", "agent"],
    () => asking([
      chunk("agent_thought_chunk", "The user wants a levels script. I'll plan it before writing anything."),
      acp({ sessionUpdate: "tool_call", toolCallId: "p1", title: "Approve Plan", kind: "switch_mode", status: "pending", rawInput: { plan: PLAN }, _meta: { claudeCode: { toolName: "ExitPlanMode" } } }),
      ["permission", { request: "1", toolCall: { toolCallId: "p1", title: "Approve Plan", kind: "switch_mode", rawInput: { plan: PLAN }, _meta: { claudeCode: { toolName: "ExitPlanMode" } } }, options: EXIT_PLAN, acts: null }],
    ]),
  ),
  lazy(
    {
      id: "agent-codex-plan",
      title: "Codex in Plan: its plan as its message, then Implement this plan? with Codex's two choices, the plan not drawn twice",
      settings: { "taji.agent": "float", "taji.agent.adapter": "codex" },
      answers: { "agent/start": started("codex", { collaboration_mode: "plan" }) },
    },
    ["url", "tree", "book", "enter", "after", "agent"],
    () => asking([
      chunk("agent_message_chunk", PLAN),
      ["permission", { request: "1", toolCall: { toolCallId: "r1", title: "Implement this plan?", kind: "switch_mode", rawInput: { plan: PLAN } }, options: CODEX_PLAN, acts: null }],
    ]),
  ),
  {
    id: "agent-slash",
    title: "`/` typed at the composer's start: Claude Code's commands and Taji's /clear, /fast, /model and /plan in one list by name, each name and input hint in one column, its description in the next",
    ...modelled(),
    chats: { [DESK]: { session: AGENT_SESSION, frames: [CLAUDE_COMMANDS] } },
    enter: { selector: QUESTION.selector, text: "/" },
  },
  {
    id: "agent-attach",
    title: "A sent question with its two images as thumbnails over its bubble; in the composer two picked images and the chart's snapshot as chips (the `+` menu's Attach images, then its Attach the chart)",
    ...modelled(),
    chats: {
      [DESK]: {
        session: AGENT_SESSION,
        frames: [["prompt", { text: "Which of these two setups is cleaner?", mentions: [], images: [{ mimeType: "image/png", data: CHART_A }, { mimeType: "image/png", data: CHART_B }] }], chunk("agent_message_chunk", "The first: higher lows into the breakout and no overlap on the retest."), ["done", { stopReason: "end_turn" }]],
      },
    },
    enter: { selector: QUESTION.selector, text: "And this chart?" },
    after: ["Attach", "Attach the chart"],
  },
  {
    id: "agent-queue",
    title: "A turn running: its question, then the one sent while it worked inside the turn, marked Sent while working, two questions queued over the composer, each with its X",
    ...modelled(),
    chats: {
      [DESK]: {
        session: AGENT_SESSION,
        frames: [
          ["prompt", { text: QUESTION.text, mentions: [], images: [] }],
          ...READ,
          ["prompt", { text: "Also mark the swing high on the chart.", mentions: [], images: [], steer: true }],
          chunk("agent_thought_chunk", "The user also wants the swing high marked."),
          ["queue", { queue: [{ id: "q1", text: "Then check QQQ the same way.", mentions: [], images: [] }, { id: "q2", text: "Draw both levels on the chart when you're done, and say which one matters more this week.", mentions: [], images: [] }] }],
        ],
      },
    },
  },
  lazy(
    {
      id: "agent-subagents",
      title: "A turn's three subagents over the kit's task cards: two running with their time and Stop, one done with its result",
    },
    ["url", "tree", "book", "settings", "answers", "enter", "after", "agent"],
    () => asking(
      (() => {
        const now = Date.now();
        return [
          chunk("agent_thought_chunk", "Three symbols, three agents in parallel."),
          spawn("a1", now - 14_000, { description: "Read SPY's 1D trend and its nearest swing levels", state: { state: "running" } }),
          sent(AGENT_SESSION, "a1", "Read SPY's 1D bars through Taji and give the trend and the nearest swing high and low."),
          spawn("a2", now - 13_000, { description: "Read QQQ's 1D trend and its nearest swing levels", state: { state: "running" } }),
          spawn("a3", now - 12_000, { description: "Check IWM's last week of volume against its 20-day average, every session", title: "Explore", state: { state: "running" } }),
          sent("a1", AGENT_SESSION, "Up. Higher highs and lows since September; swing high 780.00, swing low 765.00."),
          spawn("a1", now - 6_000, { state: { state: "idle", stopReason: "end_turn" } }),
        ];
      })(),
    ),
  ),
  lazy(
    {
      id: "agent-grant",
      title: "A Bash card from Claude Code: Allow, Always allow and Reject, and what Always allow keeps for this desk",
    },
    ["url", "tree", "book", "settings", "answers", "enter", "after", "agent"],
    () => asking([
      chunk("agent_thought_chunk", "I'll check the toolchain before writing the script."),
      acp({ sessionUpdate: "tool_call", toolCallId: "b1", kind: "execute", title: "npm --version && echo ready", status: "pending", rawInput: { command: "npm --version && echo ready", description: "Check npm" }, _meta: { claudeCode: { toolName: "Bash" } } }),
      [
        "permission",
        {
          request: "1",
          toolCall: { toolCallId: "b1", title: "npm --version && echo ready", kind: "execute", rawInput: { command: "npm --version && echo ready", description: "Check npm" }, _meta: { claudeCode: { toolName: "Bash" } } },
          options: [ONCE, { optionId: "allow-with-updates", name: "Yes, and don't ask again for npm --version commands", kind: "allow_always" }, REJECT],
          acts: null,
        },
      ],
    ]),
  ),
  {
    id: "agent-done-claude",
    title: "Claude Code's done walk in Manual, replayed from its frames at 360px: question, plan, Bash, diff, todo list, image, queue, slash command",
    ...modelled(),
    settings: { ...modelled().settings, "taji.side.width": 360 },
    answers: { "agent/start": started("claude", { mode: "default" }) },
    recorded: "frames/claude-done.jsonl",
  },
  {
    id: "agent-done-codex",
    title: "Codex's done walk in Read-only, replayed from its frames at 360px: question, plan, shell, diff, todo list, image, queue, slash command",
    ...modelled(),
    settings: { ...modelled().settings, "taji.agent.adapter": "codex", "taji.side.width": 360 },
    answers: { "agent/start": started("codex", { mode: "read-only" }) },
    recorded: "frames/codex-done.jsonl",
  },
  {
    id: "agent-done-antigravity",
    title: "Antigravity's done walk, replayed from its frames at 360px: its question answered mid-turn, /plan (the error is agy's), shell, diff, task.md as its todo list, queue, slash command; images refused",
    ...modelled(),
    settings: { ...modelled().settings, "taji.agent.adapter": "antigravity", "taji.side.width": 360 },
    answers: { "agent/start": started("antigravity") },
    recorded: "frames/antigravity-done.jsonl",
  },
  {
    id: "agent-done-grok",
    title: "Grok's done walk, replayed from its frames at 360px: its question tool failing on a method Taji does not answer, plan mode entered and left pending, the todo list with tree_read after its card, image; the queue's turn rate limited",
    ...modelled(),
    settings: { ...modelled().settings, "taji.agent.adapter": "grok", "taji.side.width": 360 },
    answers: { "agent/start": started("grok") },
    recorded: "frames/grok-done.jsonl",
  },
  lazy(
    {
      id: "agent-grok",
      title: "A Grok chat at 360px as grok 1.0.77 frames it: `read` through its use_tool, its own shell run with no card, then a `commit` card naming the account and the answer, Allow and Reject only, Grok's always taken off",
      settings: { "taji.agent": "float", "taji.agent.adapter": "grok", "taji.side.width": 360 },
      answers: { "agent/start": started("grok") },
    },
    ["url", "tree", "book", "enter", "after", "agent"],
    () => asking([
      chunk("agent_thought_chunk", "I'll read the active chart, list the desk folder, then approve the account for routing."),
      acp({ sessionUpdate: "tool_call", toolCallId: "g1", title: "use_tool", rawInput: { tool_name: "taji__read", tool_input: { route: "read/desk/d1/chart/1/view" } }, _meta: { "x.ai/tool": { name: "use_tool", kind: "use_tool" } } }),
      acp({ sessionUpdate: "tool_call_update", toolCallId: "g1", kind: "other", title: "taji__read", rawInput: { variant: "UseTool", tool_name: "taji__read", tool_input: { route: "read/desk/d1/chart/1/view" } }, _meta: { "x.ai/tool": { name: "use_tool", kind: "use_tool" } } }),
      acp({ sessionUpdate: "tool_call_update", toolCallId: "g1", status: "completed", rawOutput: { type: "MCP", tool_name: "read", server_name: "taji", output: { OkayOutput: '{"active":"d1","desk":{"chart":{"view":{"symbol":"equity:SPY","timeframe":"D"}}}}' } } }),
      acp({ sessionUpdate: "tool_call", toolCallId: "g2", title: "run_terminal_command", rawInput: { command: "ls", description: "List the desk folder" }, _meta: { "x.ai/tool": { name: "run_terminal_command", kind: "execute" } } }),
      acp({ sessionUpdate: "tool_call_update", toolCallId: "g2", kind: "execute", title: "Execute `ls`", content: [{ type: "content", content: { type: "text", text: "List the desk folder" } }], rawInput: { variant: "Bash", command: "ls", description: "List the desk folder" } }),
      acp({ sessionUpdate: "tool_call_update", toolCallId: "g2", status: "completed", content: [{ type: "content", content: { type: "text", text: "levels.py\nnotes.md\n" } }], rawOutput: { type: "Bash", output: [], output_for_prompt: "exit: 0\nlevels.py\nnotes.md\n", exit_code: 0, command: "ls" } }),
      acp({ sessionUpdate: "tool_call", toolCallId: "g3", title: "use_tool", rawInput: { tool_name: "taji__commit", tool_input: { route: `verb/link/accounts/${LIVE}/approve`, body: { approved: true } } }, _meta: { "x.ai/tool": { name: "use_tool", kind: "use_tool" } } }),
      [
        "permission",
        {
          request: "1",
          toolCall: { toolCallId: "g3", kind: "other", title: "taji__commit", rawInput: { variant: "UseTool", tool_name: "taji__commit", tool_input: { route: `verb/link/accounts/${LIVE}/approve`, body: { approved: true } } }, _meta: { "x.ai/tool": { name: "use_tool", kind: "use_tool" } } },
          options: [{ optionId: "allow-once", name: "allow once", kind: "allow_once" }, { optionId: "reject-once", name: "reject once", kind: "reject_once" }],
          acts: { account: LIVE, on: [["approved", "true"]] },
        },
      ],
    ], { link: linked({ accounts: [clone(ROWS[0]!), PAPER_ROW, LIVE_ROW] }) }),
  ),
  {
    id: "agent-window",
    title: "The Agent in its own window at 440×760 on Claude Code's done walk: Dock and Close in its head, the chart's attach off",
    ...modelled(),
    url: "?view=agent",
    width: 440,
    height: 760,
    answers: { "agent/start": started("claude", { mode: "default" }) },
    recorded: "frames/claude-done.jsonl",
  },
);

// Voice (`ui/src/agent/VoiceLayer.tsx`) over the scripted session: the call bar above the composer, the picker, Settings' Voice mode.
const preset = (id: string, name: string, tone: string | null = null) => ({ id, name, tone });
const OPENAI_VOICE = {
  id: "openai",
  name: "OpenAI",
  fields: ["key"],
  state: "linked",
  error: null,
  voices: [
    preset("marin", "Marin", "Recommended by OpenAI"),
    preset("cedar", "Cedar", "Recommended by OpenAI"),
    ...["alloy", "ash", "ballad", "coral", "echo", "sage", "shimmer", "verse"].map((id) => preset(id, id[0]!.toUpperCase() + id.slice(1))),
  ],
};
const GEMINI_VOICE = {
  ...OPENAI_VOICE,
  id: "gemini",
  name: "Gemini",
  state: "unlinked",
  voices: (
    [
      ["Kore", "Firm"],
      ["Charon", "Informative"],
      ["Sulafat", "Warm"],
      ["Iapetus", "Clear"],
      ["Erinome", "Clear"],
      ["Schedar", "Even"],
      ["Vindemiatrix", "Gentle"],
      ["Achird", "Friendly"],
      ["Puck", "Upbeat"],
    ] as const
  ).map(([name, tone]) => preset(name, name, tone)),
};
const MICROPHONES = [
  { id: "mic-built-in", label: "MacBook Pro Microphone" },
  { id: "mic-usb", label: "USB Microphone" },
];
const VOICE_KEYS = { "voice.speed": 1, "voice.volume": 100 };
const VOICE_KEPT = { ...VOICE_KEYS, "voice.openai.voice": "marin" };
const READY: VoiceSay = ["ready", { provider: "openai", name: "OpenAI", voice: "marin" }];
const VOICE_ON = { click: { at: '[data-eid="agent.voice"]' } };
const spoken = (text: string): [string, unknown] => ["prompt", { text, mentions: [{ uri: "taji://voice", name: "Voice" }], images: [] }];
const SPOKEN_TURN: [string, unknown][] = [spoken(QUESTION.text), chunk("agent_message_chunk", ANSWER), ["done", { stopReason: "end_turn" }]];
const REPLY = "SPY is up 0.8% on the day and holding above its 20-day average. Volume is light, so the move has little conviction behind it.";
/** The reply's caption with 4 s of its audio in and 1.8 s played: lit to mid-sentence. */
const SPEAKING: VoiceSay[] = [READY, ["caption", "voice", "v1", REPLY, true], ["audio", "v1", 4000], ["played", "v1", 1800], ["level", 0.02, 0.09], ["speaking", true]];
/** A Claude Code chat on `frames`, listed on the desk, with OpenAI's voice row and the `kept` settings, and the voice session `voice` scripts. */
const voicing = (voice: VoiceSay[], frames: [string, unknown][] = [], row: Partial<typeof OPENAI_VOICE> = {}, kept: Record<string, unknown> = VOICE_KEPT) => {
  const base = modelled();
  return {
    ...base,
    tree: { ...base.tree, [`agent/chats/${DESK}`]: [{ session: AGENT_SESSION, agent: "claude", title: null, at: null, pinned: false }], voice: [{ ...OPENAI_VOICE, ...row }] },
    settings: { ...base.settings, ...kept },
    chats: { [DESK]: { session: AGENT_SESSION, frames } },
    voice,
  };
};
/** Settings with `voice`'s rows, the `kept` settings and two microphones. */
const voiceSettings = (voice: (typeof OPENAI_VOICE)[], kept: Record<string, unknown>) => ({
  url: "?view=settings",
  tree: { ...CONNECTIONS, voice },
  settings: kept,
  microphones: MICROPHONES,
  height: 1900,
});

/** The call turned on in the phone's conversation sheet (the orb at rest opens it), where the kit's 44px rules reach. */
const SPEAKS = voicing(SPEAKING, SPOKEN_TURN);
const ON_PHONE = {
  ...SPEAKS,
  settings: { ...SPEAKS.settings, "taji.agent": "" },
  width: 390,
  height: 844,
  touch: true,
  phone: { booted: true },
  press: ["Not now", "Ask your agent"],
  ...VOICE_ON,
} satisfies Partial<Scene>;
// Levels are RMS before the layer's gain of 6: 0.1 is a voice, 0.02 the room. The icon's bars scale by them.
SCENES.push(
  {
    id: "voice-settings",
    title: "Settings › Voice mode, one provider linked: Voice Marin with Change, Provider OpenAI with Manage, Speed Faster, Microphone on USB Microphone, Volume 80%",
    ...voiceSettings([OPENAI_VOICE, GEMINI_VOICE], { ...VOICE_KEPT, "voice.speed": 1.25, "voice.volume": 80, "voice.microphone": MICROPHONES[1] }),
  },
  {
    id: "voice-settings-unset",
    title: "Settings › Voice mode with no voice kept: Voice reads Marin, OpenAI's default, with Change; Speed Normal, Microphone on System default, Volume 100%",
    ...voiceSettings([OPENAI_VOICE, GEMINI_VOICE], VOICE_KEYS),
  },
  {
    id: "voice-settings-none",
    title: "Settings › Voice mode with no provider linked: the one Provider row saying so, with Link listing OpenAI and Gemini",
    ...voiceSettings([{ ...OPENAI_VOICE, state: "unlinked" }, GEMINI_VOICE], VOICE_KEYS),
  },
  {
    id: "voice-settings-manage",
    title: "Settings › Voice mode with Provider's Manage open beside its select: Unlink OpenAI…, Link Gemini",
    ...voiceSettings([OPENAI_VOICE, GEMINI_VOICE], VOICE_KEPT),
    click: { at: '[data-eid="voice.set.provider.manage"]' },
  },
  {
    id: "voice-settings-two",
    title: "Settings › Voice mode with OpenAI and Gemini both linked and Provider on Gemini: Voice Kore, Gemini's default; Provider's list open, Off, OpenAI, Gemini picked",
    ...voiceSettings([OPENAI_VOICE, { ...GEMINI_VOICE, state: "linked" }], { ...VOICE_KEPT, "voice.provider": "gemini" }),
    click: { at: '[data-eid="voice.set.provider.pick"]' },
  },
  {
    id: "voice-picker-first",
    title: "Voice turned on with no voice kept: the picker Choose Taji's voice over AI-generated · OpenAI, the orb between the arrows, Marin and its tone (voice 1 of 10), the previous chevron disabled, Use Marin focused",
    ...voicing([READY], [], {}, VOICE_KEYS),
    ...VOICE_ON,
  },
  {
    id: "voice-picker-change",
    title: "The picker from Settings' Change, Gemini linked with Iapetus kept: AI-generated · Gemini, Iapetus and its tone Clear (voice 4 of 9), both chevrons live",
    ...voiceSettings([{ ...OPENAI_VOICE, state: "unlinked" }, { ...GEMINI_VOICE, state: "linked" }], { ...VOICE_KEYS, "voice.gemini.voice": "Iapetus" }),
    press: ["Change"],
  },
  {
    id: "voice-connecting",
    title: "The call bar opening above the composer: a spinner and Connecting…, no timer",
    ...voicing([], SPOKEN_TURN),
    ...VOICE_ON,
  },
  {
    id: "voice-listening",
    title: "The call bar ready and quiet: Taji's chip, the timer from ready, Mute mic, Mute voice, the speed pill at 1x, Minimize and End; the reply area Listening. Ask anything.",
    ...voicing([READY], SPOKEN_TURN),
    ...VOICE_ON,
  },
  {
    id: "voice-hearing",
    title: "You speaking: the chip You with its mic, your line as heard so far in the reply area",
    ...voicing([READY, ["level", 0.1, 0], ["caption", "you", "u1", "What's the trend on", false]], SPOKEN_TURN),
    ...VOICE_ON,
  },
  {
    id: "voice-speaking",
    title: "The voice answering: Taji's chip with its meter, the reply's first sentence as the lead and the second as the body, lit to mid-sentence (1.8 s played of 4 s)",
    ...voicing(SPEAKING, SPOKEN_TURN),
    ...VOICE_ON,
  },
  {
    id: "voice-working",
    title: "After a hand-off with no reply line: Working and its three dots while the conversation works on the spoken request",
    ...voicing([READY, ["working", true]], [spoken(QUESTION.text), ...THINKING]),
    ...VOICE_ON,
  },
  {
    id: "voice-muted",
    title: "Both muted by their keys (⌥M, ⌥⇧M): Mute mic red, Mute voice inverted, every word of the reply lit",
    ...voicing(SPEAKING, SPOKEN_TURN),
    ...VOICE_ON,
    key: ["Alt+KeyM", "Alt+Shift+KeyM"],
  },
  {
    id: "voice-speed",
    title: "The speed pill's popover Voice speed open: the three stops Settings offers, 1.25x picked and read out",
    ...voicing(SPEAKING, SPOKEN_TURN, {}, { ...VOICE_KEPT, "voice.speed": 1.25 }),
    ...VOICE_ON,
    after: ["Voice speed 1.25x"],
  },
  {
    id: "voice-minimized",
    title: "The bar minimized mid-reply: the reply area collapsed, the chip, timer and acts kept",
    ...voicing(SPEAKING, SPOKEN_TURN),
    ...VOICE_ON,
    after: ["Minimize"],
  },
  {
    id: "voice-reconnecting",
    title: "A drop mid-reply: the reply frozen where it was cut, Reconnecting… with its spinner 150 ms after",
    ...voicing([READY, ["caption", "voice", "v1", REPLY, true], ["audio", "v1", 4000], ["played", "v1", 1800], ["cut"], ["status", "reconnecting", true]], SPOKEN_TURN),
    ...VOICE_ON,
  },
  {
    id: "voice-approval",
    title: "An order asked for by voice: the chat's own card with Allow and Reject, the only approve control, the call bar above the composer",
    ...voicing(
      [READY],
      [
        spoken("Buy one share of SPY at market"),
        ...THINKING,
        call("t4", "mcp__taji__order", "pending"),
        card(
          "1",
          "t4",
          "mcp__taji__order",
          { route: `verb/trading/${PAPER}/account/market`, body: { symbol: "SPY", side: "buy", qty: "1", live: false } },
          [ONCE, REJECT],
          { account: PAPER, stage: "Paper", on: [["symbol", "SPY"], ["side", "buy"], ["qty", "1"]] },
        ),
      ],
    ),
    ...VOICE_ON,
  },
  {
    id: "voice-dock",
    // On a desktop the window's composer is mounted whatever the conversation does: the phone's closed sheet is where none is.
    title: "The call turned on in the phone's conversation sheet, then the sheet closed: the dock pill 16px from the window's bottom right, the orb Back to the conversation, Mute mic and End",
    ...ON_PHONE,
    after: ["Close"],
  },
  {
    id: "voice-ended",
    title: "The provider ended the call: no bar, the notice's sentence, Turn voice on and Dismiss; the toggle unpressed",
    ...voicing([READY, ["ended", { reason: "provider", say: "OpenAI ended the conversation." }]], SPOKEN_TURN),
    ...VOICE_ON,
  },
  {
    id: "voice-unlinked",
    title: "Voice turned on with no provider linked: the kernel's sentence in the box, Open Connections and Dismiss; the toggle unpressed",
    ...voicing([["ended", { reason: "not_linked", say: "Link a voice provider in Settings." }]], [], { state: "unlinked" }),
    ...VOICE_ON,
  },
  {
    id: "voice-transcript",
    title: "A call ended by voice: no notice, the Voice transcript card in the composer's box (time · duration, your first line), its dialog open listing each line with Copy transcript",
    ...voicing(
      [
        READY,
        ["caption", "you", "u1", QUESTION.text, true],
        ["caption", "voice", "v1", REPLY, true],
        ["audio", "v1", 7200],
        ["played", "v1", 7200],
        ["caption", "you", "u2", "That's all, thanks.", true],
        ["caption", "voice", "v2", "Talk soon.", true],
        ["audio", "v2", 900],
        ["played", "v2", 900],
        ["ended", { reason: "hung_up", say: "Call ended." }],
      ],
      SPOKEN_TURN,
    ),
    ...VOICE_ON,
    after: ["Open"],
  },
  {
    id: "voice-phone",
    title: "The call bar in the phone's conversation sheet at full height: its acts 44px targets, the reply lit mid-sentence",
    ...ON_PHONE,
    drag: ['[data-eid="ph.sheet.grabber"]', [0, -300]],
    drop: true,
  },
);

// The Calendars column and News, their empty state while nothing linked serves the reads
const UNSERVED = Object.fromEntries(
  ["news", "earnings", "corporate_actions"].map((product) => [`get/${product}`, { status: 501, body: { error: "not_served", product, class: "equity", skipped: [], reason: "" } }]),
);
/** `get/news` rows as the kernel serves them for `symbol`, newest first: what the news card, page and article draw. */
const servedNews = (symbol: string) => ({
  rows: (
    [
      [35, "Coral Logistics adds two container routes through the Panama Canal", "Harbor Ledger", "Ines Varga"],
      [140, "Meadowfield Foods lifts its cocoa hedge as harvest estimates shrink", "Fieldnote Wire", "Tobias Renner"],
      [1380, "Quillpoint and Tinder Robotics sign a warehouse strategy pact", "Harbor Ledger", "Kenji Albrecht"],
      [2210, "Silverline Mining restarts its northern pit after a three-month flood repair", "Ore & Rail", "Dana Pruitt"],
    ] as const
  ).map(([minutes, headline, source, author], i) => ({
    id: String(i + 1),
    symbols: [symbol],
    knowable_utc: NOW - minutes * 60,
    published_utc: NOW - minutes * 60,
    headline,
    source,
    author,
    body: "The company outlined the plan in a filing on Tuesday, saying the work would begin next quarter.\n\nManagement said the project would be funded from cash on hand.",
  })),
});
/** The reads a scene with served news leaves unserved. */
const NEWS_SERVED_UNREAD = { "get/earnings": UNSERVED["get/earnings"]!, "get/corporate_actions": UNSERVED["get/corporate_actions"]! };
/** A `get/earnings` ask as the window words it: one symbol over `[from, to]`. */
const earningsKey = (symbol: string, from: string, to: string) => `get/earnings?symbols=equity:${symbol}&from=${from}&to=${to}`;
/** The Calendars' shown week, as its market reads ask it. */
const WEEK = "from=2026-09-28&to=2026-10-05";
const MARKET_EARNINGS = `get/earnings?class=equity&${WEEK}`;
/** `date` moved `days` on. */
const dayPlus = (date: string, days: number) => new Date(Date.parse(`${date}T00:00:00Z`) + days * 86_400_000).toISOString().slice(0, 10);
/** The shown week's `get/economic` ask from the Sunday before (the kernel's New York days), US alone (the tab's default) or every country. */
const economicKey = (all = false) => `get/economic?from=2026-09-27&to=2026-10-05${all ? "" : "&countries=US"}`;
/** `HH:MM` ET on `date` (EDT) as UTC seconds. */
const et = (date: string, time: string) => Date.parse(`${date}T${time}:00-04:00`) / 1000;
/** `HH:MM` UTC on `date` as UTC seconds. */
const utc = (date: string, time: string) => Date.parse(`${date}T${time}:00Z`) / 1000;
/** The kernel's `title` of each headline event in the week. */
const ECONOMIC_TITLES: Record<string, string> = {
  "jolts.openings": "JOLTs Job Openings",
  "gdp.qoq": "GDP Growth Rate QoQ",
  "claims.initial": "Initial Jobless Claims",
  "claims.continuing": "Continuing Jobless Claims",
  "trade.balance": "Balance of Trade",
  "nfp.payrolls": "Nonfarm Payrolls",
  "nfp.unemployment": "Unemployment Rate",
  "nfp.earnings": "Average Hourly Earnings MoM",
};
/** The US week of Sep 28 as Yahoo lists it keyless: its names, times and figures (no unit; the figures made up), the
 *  headline events under Taji's titles, others under Yahoo's names. */
const ECONOMIC_KEYLESS = [
  { event: "jolts.openings", release: "jolts", name: "JOLTS Job Openings*", date: "2026-09-29", time_utc: et("2026-09-29", "10:00"), actual: "7.0", prior: "7.1", headline: true },
  { event: "us.consumer_confidence", name: "Consumer Confidence*", title: "Consumer Confidence", date: "2026-09-29", time_utc: et("2026-09-29", "10:00"), actual: "95.0", estimate: "97", prior: "98.0" },
  { event: "us.adp_national_employment", name: "ADP National Employment*", title: "ADP National Employment", date: "2026-09-30", time_utc: et("2026-09-30", "08:15"), actual: "-30", prior: "50" },
  { event: "gdp.qoq", release: "gdp", name: "GDP Final", date: "2026-09-30", time_utc: et("2026-09-30", "08:30"), actual: "3.5", estimate: "3.0", prior: "3.0", headline: true },
  { event: "claims.initial", release: "claims", name: "Initial Jobless Clm*", date: "2026-10-01", time_utc: et("2026-10-01", "08:30"), prior: "200", headline: true },
  { event: "claims.continuing", release: "claims", name: "Cont Jobless Clm*", date: "2026-10-01", time_utc: et("2026-10-01", "08:30"), prior: "1900", headline: true },
  { event: "trade.balance", release: "trade", name: "International Trade $", date: "2026-10-01", time_utc: et("2026-10-01", "08:30"), prior: "-60.0", headline: true },
  { event: "us.ism_manufacturing_pmi", name: "ISM Manufacturing PMI*", title: "ISM Manufacturing PMI", date: "2026-10-01", time_utc: et("2026-10-01", "10:00"), estimate: "50.0", prior: "49.5" },
  { event: "nfp.payrolls", release: "nfp", name: "Non-Farm Payrolls*", date: "2026-10-02", time_utc: et("2026-10-02", "08:30"), prior: "20", headline: true },
  { event: "nfp.unemployment", release: "nfp", name: "Unemployment Rate*", date: "2026-10-02", time_utc: et("2026-10-02", "08:30"), prior: "4.0", headline: true },
  { event: "nfp.earnings", release: "nfp", name: "Average Earnings MM*", date: "2026-10-02", time_utc: et("2026-10-02", "08:30"), prior: "0.4", headline: true },
].map((row) => ({ country: "US", values: "yahoo", title: ECONOMIC_TITLES[row.event], headline: false, ...row }));
/** The same week with FRED linked: the headline rows take FRED's values at their vintages, in FRED's units. */
const FRED_VALUES: Record<string, Record<string, unknown>> = {
  "jolts.openings": { actual: "7000", prior: "7100", prior_revised_from: "7050", unit: "thousands", decimals: 0 },
  "gdp.qoq": { actual: "3.5", prior: "3.0", unit: "percent", decimals: 1 },
  "claims.initial": { prior: "200000", unit: "count", decimals: 0 },
  "claims.continuing": { prior: "1900000", unit: "count", decimals: 0 },
  "trade.balance": { prior: "-60000", unit: "usd_millions", decimals: 0 },
  "nfp.payrolls": { prior: "130", prior_revised_from: "160", unit: "thousands", decimals: 0 },
  "nfp.unemployment": { prior: "4.0", unit: "percent", decimals: 1 },
  "nfp.earnings": { prior: "0.4", unit: "percent", decimals: 1 },
};
const ECONOMIC_WEEK = ECONOMIC_KEYLESS.map((row) =>
  row.headline ? { ...row, actual: undefined, prior: undefined, ...FRED_VALUES[row.event], values: "fred" } : row,
);
/** Yahoo's other countries in the week, as `countries` absent adds them. */
const ECONOMIC_ABROAD = [
  { event: "jp.tankan_large_manufacturers", country: "JP", name: "Tankan Large Manufacturers*", title: "Tankan Large Manufacturers", date: "2026-09-30", time_utc: utc("2026-09-30", "23:50"), estimate: "10", prior: "8" },
  { event: "cn.nbs_manufacturing_pmi", country: "CN", name: "NBS Manufacturing PMI", title: "NBS Manufacturing PMI", date: "2026-09-30", time_utc: utc("2026-09-30", "01:30"), actual: "50.0", prior: "49.5" },
  { event: "de.unemployment_rate_sa", country: "DE", name: "Unemployment Rate SA*", title: "Unemployment Rate SA", date: "2026-09-30", time_utc: utc("2026-09-30", "07:55"), actual: "5.0", prior: "5.0" },
  { event: "gb.gdp_qq", country: "GB", name: "GDP QQ", title: "GDP QQ", date: "2026-09-30", time_utc: utc("2026-09-30", "06:00"), actual: "0.5", prior: "0.6" },
  { event: "eu.hicp_flash_yy", country: "EU", name: "HICP Flash YY*", title: "HICP Flash YY", date: "2026-10-01", time_utc: utc("2026-10-01", "09:00"), estimate: "2.0", prior: "2.1" },
  { event: "au.trade_balance", country: "AU", name: "Trade Balance G&S (A$)", title: "Trade Balance G&S (A$)", date: "2026-10-02", time_utc: utc("2026-10-02", "00:30"), prior: "7000" },
].map((row) => ({ values: "yahoo", headline: false, ...row }));
const calendarScene = (id: string, title: string, more: Partial<Scene> = {}): Scene => ({
  id,
  title,
  url: "?view=desk",
  book: PAPER,
  width: 1720,
  ...more,
  // The Economic tab opens first: a scene serving no week reads it keyless.
  get tree() { return besideChart({ "trading/exits": { rows: [], notices: [] }, ...(more.tree ?? axisScene(TICKER)), ...(Object.keys(more.tree ?? {}).some((key) => key.startsWith("get/economic")) || "get/economic" in (more.unread ?? {}) ? {} : { [economicKey()]: economicAnswer(ECONOMIC_KEYLESS, ["yahoo"]) }) }, ["calendar"]); },
  // The IPO tab's week is read on open: a scene serving none refuses it.
  unread: {
    ...(Object.keys(more.tree ?? {}).some((key) => key.startsWith("get/ipos")) ? {} : { "get/ipos": { status: 501, body: { error: "not_served", product: "ipos", class: "equity", skipped: [], reason: "" } } }),
    ...(more.unread ?? UNSERVED),
  },
});
const NEWS_PAGE = ["More events"];
const SPY_NAME = "SPDR S&P 500 ETF Trust";
/** The market's earnings week, each listed row named by `listings`; NSRGY (OTC) unnamed. */
const MARKET_WEEK = {
  ...axisScene(TICKER),
  [MARKET_EARNINGS]: earningsAnswer([
    { symbol: "NKE", name: "Nike, Inc.", primary: true, date: "2026-09-29", timing: "amc", estimate: 0.25, actual: 0.3 },
    { symbol: "FDX", name: "FedEx Corporation", primary: true, date: "2026-09-29", timing: "amc", estimate: 3.5, actual: 3.6 },
    { symbol: "PEP", name: "PepsiCo, Inc.", primary: true, date: "2026-09-30", timing: "bmo", estimate: 2.2, actual: 2.25 },
    { symbol: "NSRGY", date: "2026-10-01", timing: "bmo", estimate: 1, actual: 1.1 },
    { symbol: "STZ", name: "Constellation Brands, Inc.", primary: true, date: "2026-10-01", timing: "bmo", estimate: 3, actual: 3.1 },
    { symbol: "LEVI", name: "Levi Strauss & Co.", primary: true, date: "2026-10-02", timing: "amc", estimate: 0.3, actual: null },
  ]),
};
SCENES.push(
  calendarScene("calendar-economic", "The Calendars column on Economic with FRED linked: Yahoo's US rows, the headline ones in FRED's values and units, an estimate, the next release's red time pill and Coming soon, a revised prior, payrolls sharing one time", {
    tree: { ...axisScene(TICKER), [economicKey()]: economicAnswer(ECONOMIC_WEEK, ["yahoo", "fred"]) },
  }),
  calendarScene("calendar-economic-keyless", "Economic with no FRED key: Yahoo's US rows and figures as stated, and the strip with Link FRED", {
    tree: { ...axisScene(TICKER), [economicKey()]: economicAnswer(ECONOMIC_KEYLESS, ["yahoo"]) },
  }),
  calendarScene("calendar-economic-countries", "Economic on All countries: Yahoo's rows of every country, each by its flag", {
    tree: {
      ...axisScene(TICKER),
      [economicKey()]: economicAnswer(ECONOMIC_WEEK, ["yahoo", "fred"]),
      [economicKey(true)]: economicAnswer([...ECONOMIC_WEEK, ...ECONOMIC_ABROAD], ["yahoo", "fred"]),
    },
    press: ["All countries"],
  }),
  calendarScene("calendar-economic-error", "Economic refused otherwise: the kernel's reason", {
    unread: { ...UNSERVED, "get/economic": { status: 429, body: { error: "rate_limited", provider: "fred", rest_after: NOW + 60, reason: "fred: rate limited; try again in a minute" } } },
  }),
  calendarScene("calendar-earnings-market", "Calendars on Earnings: the market's week, whatever the chart shows; session, logo, ticker chip, the listed company's name (an OTC one its ticker), EPS against estimate and the kernel's surprise, sideways scroll", {
    tree: MARKET_WEEK,
    unread: { "get/news": UNSERVED["get/news"]!, "get/corporate_actions": UNSERVED["get/corporate_actions"]! },
    press: ["Earnings"],
  }),
  calendarScene("calendar-primary", "Earnings with Primary listing on: the OTC row no listing names is hidden", {
    tree: MARKET_WEEK,
    unread: { "get/news": UNSERVED["get/news"]!, "get/corporate_actions": UNSERVED["get/corporate_actions"]! },
    press: ["Earnings", "Calendar settings", "Primary listing"],
  }),
  calendarScene("calendar-earnings-empty", "Calendars on Earnings with nothing served: the empty state naming Earnings and the providers that serve it", { press: ["Earnings"] }),
  calendarScene("calendar-earnings-selected", "A served Earnings row clicked: picked, and the focused chart set to its symbol", {
    tree: {
      ...axisScene(TICKER),
      [MARKET_EARNINGS]: earningsAnswer([{ symbol: "AAPL", date: "2026-09-30", timing: "amc", estimate: 1.6, actual: null }]),
    },
    unread: { "get/news": UNSERVED["get/news"]!, "get/corporate_actions": UNSERVED["get/corporate_actions"]! },
    press: ["Earnings"],
    click: { at: [1485, 412] },
  }),
  calendarScene("calendar-dividends", "Calendars on Dividends served: amount, ex-dividend and payment dates, yield; No events on an empty day", {
    tree: {
      ...axisScene(TICKER),
      "get/corporate_actions?symbols=equity:SPY&from=2026-09-28&to=2026-10-04": {
        rows: [
          { id: "SPY-1", symbol: "SPY", knowable_utc: NOW - 86_400 * 10, caev: "DVCA", ex_date: "2026-09-30", pay_date: "2026-10-02", amount: "1.5", currency: "USD", name: SPY_NAME, primary: true },
          { id: "SPY-2", symbol: "SPY", knowable_utc: NOW - 86_400 * 10, caev: "DVCA", ex_date: "2026-10-02", pay_date: null, amount: "0.5", currency: "USD", name: SPY_NAME, primary: true },
        ],
      },
      [`get/corporate_actions?class=equity&${WEEK}`]: { rows: [] },
    },
    unread: { "get/news": UNSERVED["get/news"]!, "get/earnings": UNSERVED["get/earnings"]! },
    press: ["Dividends"],
  }),
  calendarScene("calendar-dividends-empty", "Calendars on Dividends with nothing served: the empty state naming Dividends", { press: ["Dividends"] }),
  calendarScene("calendar-dividends-splits", "Dividends beside the market's splits: the chart's SPY dividend, then each split as Split <to>-for-<from>, a reverse one too", {
    tree: {
      ...axisScene(TICKER),
      "get/corporate_actions?symbols=equity:SPY&from=2026-09-28&to=2026-10-04": {
        rows: [{ id: "SPY-1", symbol: "SPY", knowable_utc: NOW - 86_400 * 10, caev: "DVCA", ex_date: "2026-09-30", pay_date: "2026-10-02", amount: "1.5", currency: "USD", name: SPY_NAME, primary: true }],
      },
      [`get/corporate_actions?class=equity&${WEEK}`]: {
        rows: [
          { id: "yahoo:SCAG:split:2026-09-29", symbol: "SCAG", knowable_utc: NOW - 86_400, caev: "SPLR", ex_date: "2026-09-29", effective_date: "2026-09-29", ratio_from: "10", ratio_to: "1", name: "Scage International Limited", primary: true },
          { id: "yahoo:ORLY:split:2026-10-01", symbol: "ORLY", knowable_utc: NOW - 86_400, caev: "SPLF", ex_date: "2026-10-01", effective_date: "2026-10-01", ratio_from: "1", ratio_to: "4", name: "O'Reilly Automotive, Inc.", primary: true },
        ],
      },
    },
    unread: { "get/news": UNSERVED["get/news"]!, "get/earnings": UNSERVED["get/earnings"]! },
    press: ["Dividends"],
  }),
  calendarScene("calendar-ipo", "Calendars on IPO: the week's offerings by listing day: ticker, company, exchange, the offer price else the range, shares, status", {
    tree: {
      ...axisScene(TICKER),
      [`get/ipos?${WEEK}`]: {
        rows: [
          { symbol: "MSGR", knowable_utc: NOW, company: "Example Rangers Corp.", exchange: "NYSE", status: "expected", listing_date: "2026-09-29", price_low: "20", price_high: "22", shares: "20000000", currency: "USD" },
          { symbol: "NANO", knowable_utc: NOW, company: "Example Nano Holdings Inc.", exchange: "NASDAQ", status: "priced", listing_date: "2026-09-30", offer_price: "15", shares: "10000000", currency: "USD" },
          { symbol: "APXC", knowable_utc: NOW, company: "Example Metals Corp.", exchange: "NASDAQ", status: "expected", listing_date: "2026-10-02", currency: "USD" },
        ],
      },
    },
    press: ["IPO"],
  }),
  calendarScene("calendar-settings", "The settings menu: Primary listing, the display zone", { press: ["Calendar settings"] }),
  calendarScene("calendar-picker", "The date picker: the month, the shown week lit, today underlined", { press: ["Pick a date"] }),
  calendarScene("calendar-over-agent", "The Agent kept floating (`taji.agent` `float`) over the canvas, the Calendar pane beside the chart under it", {
    tree: { ...axisScene(TICKER), "agent/adapters": AGENTS },
    settings: { "taji.agent": "float" },
  }),
  {
    id: "news-card",
    title: "The details' news card under SPY's price over served news: News, its age, the headline, More events",
    url: "?view=desk",
    get tree() { return besideChart({ ...axisScene(TICKER), "get/news": servedNews("SPY") }, ["watchlist", "details"]); },
    unread: NEWS_SERVED_UNREAD,
    book: PAPER,
  },
  {
    id: "news-page",
    title: "SPY's news pane opened from Details: time, logos, headline, provider",
    url: "?view=desk",
    get tree() { return besideChart({ ...axisScene(TICKER), "get/news": servedNews("SPY") }, ["watchlist", "details"]); },
    unread: NEWS_SERVED_UNREAD,
    book: PAPER,
    press: NEWS_PAGE,
  },
  {
    id: "news-article",
    title: "A story over the whole window: crumb, provider, title, date and read time, symbol chips, byline, body; previous and next",
    url: "?view=desk",
    get tree() { return besideChart({ ...axisScene(TICKER), "get/news": servedNews("SPY") }, ["watchlist", "details"]); },
    unread: NEWS_SERVED_UNREAD,
    book: PAPER,
    press: [...NEWS_PAGE, "Quillpoint and Tinder Robotics sign a warehouse strategy pact"],
  },
);

/** One `get/screener` row on the kernel's columns (Massive's top movers), on the mover list `list`. */
function moverRow(rank: number, symbol: string, last: string, change: string, change_pct: string, list: string) {
  return { rank, symbol, knowable_utc: NOW, name: null, last, change, change_pct, volume: null, list };
}

// The Stock Screener over a provider's movers, its empty state while nothing linked serves `get/screener`
const SCREENER_UNSERVED = { ...UNSERVED, "get/screener": { status: 501, body: { error: "not_served", product: "screener", class: "equity", skipped: [], reason: "" } } };
const MOVER = (symbol: string) => `[data-eid="screener.row.${symbol}"]`;
/** A provider's movers answered, the rows the window draws. */
const SCREENER_MOVERS = {
  "get/screener": {
    rows: [
      moverRow(1, "TSLA", "400", "12", "3", "gainers"),
      moverRow(2, "AAPL", "250", "5", "2", "gainers"),
      moverRow(1, "NVDA", "180", "-3", "-1.65", "losers"),
    ],
  },
};
/** The Screener pane beside the chart, the chart on `chartCols` of 24 columns. */
const screenerScene = (id: string, title: string, more: Partial<Scene> = {}, chartCols = 16): Scene => ({
  id,
  title,
  url: "?view=desk",
  unread: UNSERVED,
  book: PAPER,
  width: 1720,
  ...more,
  get tree() { return besideChart(more.tree ?? { ...axisScene(TICKER), ...SCREENER_MOVERS }, ["screener"], chartCols); },
});
SCENES.push(
  screenerScene("screener", "The Screener pane beside the chart over a provider's movers: the pills, Table and Custom, a row each by Perf % 3M"),
  screenerScene("screener-unserved", "The Stock Screener with nothing served: the pills and views, the empty state naming the screener and the providers that serve it", {
    tree: axisScene(TICKER),
    unread: SCREENER_UNSERVED,
  }),
  screenerScene("screener-full", "The Screener pane 720px wide or more (the chart on 8 of 24 columns): the column sets as a row of pressed buttons, More holding Cash flow and Per share", {}, 8),
  screenerScene("screener-add-filter", "Add filter: the groups and their counts", { press: ["Add filter"] }),
  screenerScene("screener-add-filter-group", "Add filter on Security info: back, the group's rows", { press: ["Add filter", "Security info"] }),
  screenerScene("screener-filtered", "Price above 200 applied: the pill lit with its value and ✕, the rows narrowed", {
    press: ["Price"],
    enter: { selector: '[aria-label="Price value"]', text: "200" },
    after: ["Apply"],
  }),
  screenerScene("screener-row", "A row clicked sets the focused chart to its symbol", {
    click: { at: MOVER("TSLA") },
  }),
  screenerScene("screener-sets", "The column set menu switched to Profitability", { press: ["Custom", "Profitability"] }),
  screenerScene("screener-sorted", "Sorted by volume, its arrow in the head", { press: ["Vol"] }),
  screenerScene("screener-settings", "Screener settings: General, Table, Charts, Heatmap", { press: ["Screener settings"] }),
  {
    id: "screener-two",
    title: "Two screeners side by side over two book panes, seeded by settings: different filters, sorts and column sets; Positions beside Orders",
    url: "?view=desk",
    unread: UNSERVED,
    book: PAPER,
    width: 1440,
    get tree() { return {
      ...tradingScene(),
      ...SCREENER_MOVERS,
      [`desk/${DESK}/layout`]: {
        layout: {
          kind: "tree",
          value: {
            root: splitOf(
              10,
              "col",
              13,
              splitOf(11, "row", 12, stackOf([1]), stackOf([2])),
              splitOf(12, "row", 12, stackOf([3]), stackOf([4])),
            ),
            focused: 1,
          },
        },
        popup: null,
        chart_pane_id: null,
        sync: { symbol: false, interval: false, crosshair: true },
        panes: [
          { paneId: 1, kind: "screener" },
          { paneId: 2, kind: "screener" },
          { paneId: 3, kind: "book" },
          { paneId: 4, kind: "book" },
        ],
      },
    }; },
    settings: {
      [`taji.screener.${DESK}.1`]: {
        set: "Custom",
        sort: { field: "price", dir: "desc" },
        filters: [
          { field: "price", op: ">", value: 200 },
          { field: "chg", op: ">", value: null },
          { field: "vol", op: ">", value: null },
        ],
        settings: { name: false, logo: true, type: false, currency: true },
      },
      [`taji.screener.${DESK}.2`]: {
        set: "Profitability",
        sort: { field: "symbol", dir: "asc" },
        filters: [
          { field: "price", op: "<", value: 300 },
          { field: "chg", op: "<", value: 0 },
          { field: "vol", op: ">", value: null },
        ],
        settings: { name: false, logo: true, type: false, currency: true },
      },
      [`taji.trading.tab.${DESK}.3`]: "positions",
      [`taji.trading.scope.${DESK}.3`]: "everything",
      [`taji.trading.tab.${DESK}.4`]: "orders",
      [`taji.trading.scope.${DESK}.4`]: "everything",
    },
  },
);

/** AAPL (🔶) over NVDA (🍀, focused) beside a 🔶 watchlist over a 💧 book, a 🔶 ladder and an unlinked one: the 💧 group has no chart here, so its book is idle and follows the focused NVDA. */
function linkGroupsScene(): Tree {
  const tree = chartScene("AAPL", "5m", walk(200, 300, 185, 0.6, 0.01), EQUITY, []);
  const [one, two] = [`desk/${DESK}/chart/1`, `desk/${DESK}/chart/2`];
  const rows = walk(200, 300, 121, 0.5, 0.01);
  const list = defaultList();
  const [equity] = LISTED;
  const last = (tree[`${one}/series`] as { rows: Row[] }).rows.at(-1)!.c;
  const quote = (price: number, symbol = "AAPL") =>
    quoteBody(symbol, "equity", { price: String(price), size: "100" }, { bid: (price - 0.01).toFixed(2), ask: (price + 0.01).toFixed(2), bid_size: "120", ask_size: "40" });
  const layout: LayoutNode = {
    layout: {
      kind: "tree",
      value: {
        root: splitOf(
          10,
          "row",
          10,
          splitOf(11, "col", 12, stackOf([1]), stackOf([2])),
          splitOf(12, "row", 16, splitOf(13, "col", 12, stackOf([3]), stackOf([6])), splitOf(14, "row", 20, stackOf([4]), stackOf([5]))),
        ),
        focused: 2,
      },
    },
    popup: null,
    chart_pane_id: 2,
    sync: { symbol: false, interval: false, crosshair: true },
    panes: [
      { paneId: 1, kind: "chart", symbol: "AAPL", timeframe: "5m", link: "rhomb" },
      { paneId: 2, kind: "chart", symbol: "NVDA", timeframe: "5m", link: "leaf" },
      { paneId: 3, kind: "watchlist", link: "rhomb" },
      { paneId: 4, kind: "ladder", link: "rhomb" },
      { paneId: 5, kind: "ladder" },
      { paneId: 6, kind: "book", link: "drop" },
    ],
  };
  return {
    ...tree,
    [`desk/${DESK}/layout`]: layout,
    [`desk/${DESK}/watchlist`]: { ...list, rows: list.rows.flatMap((row) => (row.symbol === "AAPL" ? [row, quoted(equity!, "MSFT", 400, 2.5)] : [row])) },
    [`${two}/view`]: { ...(tree[`${one}/view`] as object), symbol: "NVDA", price_range: { low: String(Math.min(...rows.map((r) => r.l))), high: String(Math.max(...rows.map((r) => r.h))) } },
    [`${two}/series`]: { ...(tree[`${one}/series`] as object), instrument: wireSpec(EQUITY, "equity:NVDA"), rows, extent: { first_utc: rows[0]!.t, last_utc: rows.at(-1)!.t } },
    [`${two}/objects`]: [],
    "get/trades?symbols=equity:AAPL": { provider: "alpaca", rows: prints("AAPL", last, 0.01, ["@"]) },
    "get/trades?symbols=equity:NVDA": { provider: "alpaca", rows: prints("NVDA", rows.at(-1)!.c, 0.01, ["@"]) },
    "get/quotes?symbols=equity:AAPL": quote(last),
    "get/quotes?symbols=equity:NVDA": quote(rows.at(-1)!.c, "NVDA"),
  };
}

SCENES.push({
  id: "link-groups",
  title: "Link groups: AAPL 🔶 and NVDA 🍀 (focused) beside a 🔶 watchlist and ladder (AAPL), an unlinked ladder (NVDA) and a 💧 book, idle, its key dimmed",
  url: "?view=desk",
  get tree() { return linkGroupsScene(); },
  // Alpaca serves no depth for an equity: each ladder reads its best bid and ask off the quote.
  unread: { ...UNSERVED, "get/depth": { status: 501, body: { error: "not_served", product: "depth", class: "equity", skipped: ["alpaca"], reason: "alpaca: no depth for equity" } } },
  book: PAPER,
  focus: true,
  width: 1720,
});

// The watchlist's Advanced view, Symbol info, and the watchlist file imported.
function advancedTree(): Tree {
  return {
    ...flaggedTree(),
    "get/details?symbols=equity:TSLA": details("TSLA", { name: "Tesla, Inc.", kind: "stock", exchange: "NASDAQ", sector: "Consumer Durables", industry: "Motor Vehicles" }, { market_cap: "1000000000000", pe: "100.0" }),
    "get/details?symbols=equity:NFLX": details("NFLX", { name: "Netflix, Inc.", kind: "stock", exchange: "NASDAQ", sector: "Technology Services", industry: "Internet Software/Services" }, { market_cap: "500000000000", pe: "50.0" }),
  };
}
const advancedScene = (id: string, title: string, more: Partial<Scene> = {}): Scene =>
  withPanes(
    {
      id,
      title,
      url: "?view=desk",
      get tree() { return advancedTree(); },
      unread: UNSERVED,
      book: PAPER,
      width: 1334,
      ...more,
      press: ["Advanced view", ...(more.press ?? [])],
    },
    ["watchlist"],
  );
/** The Advanced view's earnings read of one listed stock, on the scenes' frozen day (2026-09-30): a year back through 30 days on. */
const advancedEarnings = (symbol: string) => earningsKey(symbol, "2025-09-30", "2026-10-30");
SCENES.push(
  advancedScene("advanced-overview", "The Advanced view over the window: Watchlist and its switcher, Overview's Symbols on Price, flags at the rows' edge"),
  advancedScene("advanced-stalled", "The Advanced view before any details read answers: Symbols' table and its head, each row's symbol and quote cells, its name and market cap empty", {
    stall: { "get/details": Infinity },
  }),
  advancedScene("advanced-distribution", "Overview scrolled to Symbol distribution: the symbol types and the stock sectors the details serve", {}),
  advancedScene("advanced-financials", "Overview on Financials: P/E and Yield where details serve them, — elsewhere", { press: ["Financials"] }),
  advancedScene("advanced-risk", "Overview on Risk: no read serves it, the empty state naming Risk", { press: ["Risk"] }),
  advancedScene("advanced-earnings", "Earnings: nothing linked serves it, the empty state naming Earnings and the providers that serve it", { press: ["Earnings"] }),
  advancedScene("advanced-earnings-served", "Earnings served for AAPL: its row under NEXT 30 DAYS with its market cap", {
    tree: {
      ...advancedTree(),
      [advancedEarnings("AAPL")]: earningsAnswer([{ symbol: "AAPL", date: "2026-10-29", timing: "amc", estimate: 1.6, actual: null }]),
      [advancedEarnings("TSLA")]: earningsAnswer([]),
      [advancedEarnings("NFLX")]: earningsAnswer([]),
      [advancedEarnings("SPY")]: earningsAnswer([]),
    },
    unread: { "get/news": UNSERVED["get/news"]!, "get/corporate_actions": UNSERVED["get/corporate_actions"]! },
    press: ["Earnings"],
  }),
  advancedScene("advanced-earnings-parts", "Earnings for every listed stock, a read each: AAPL's and NFLX's rows by date with the kernel's surprise, TSLA refused beside them", {
    tree: {
      ...advancedTree(),
      [advancedEarnings("AAPL")]: earningsAnswer([{ symbol: "AAPL", date: "2026-10-29", timing: "amc", estimate: 1.6, actual: null }]),
      [advancedEarnings("NFLX")]: earningsAnswer([
        { symbol: "NFLX", date: "2026-09-30", timing: "bmo", estimate: 7, actual: 7.2 },
        { symbol: "NFLX", date: "2026-10-20", timing: "amc", estimate: 7, actual: null },
      ]),
      [advancedEarnings("SPY")]: earningsAnswer([]),
    },
    unread: { "get/news": UNSERVED["get/news"]!, "get/corporate_actions": UNSERVED["get/corporate_actions"]! },
    press: ["Earnings"],
  }),
  advancedScene("advanced-dividends", "Dividends: nothing linked serves it, the empty state naming Dividends", { press: ["Dividends"] }),
  advancedScene("advanced-news", "News: nothing linked serves it, the empty state naming News and the providers that serve it", { press: ["News"] }),
  advancedScene("advanced-row", "A symbol row clicked: the focused chart set to AAPL, the view closed", {
    click: { at: '[data-eid="advanced.row"][data-symbol="equity:AAPL"]' },
  }),
  advancedScene("advanced-escape", "Esc closes the view back to the chart", { key: "Escape" }),
  {
    id: "symbol-info",
    title: "The legend's ⋯ › Symbol info… on SPY: who it is, how it trades, today's session bar; unserved fields —",
    url: "?view=desk",
    get tree() { return axisScene(TICKER); },
    unread: UNSERVED,
    book: PAPER,
    hover: '[data-eid="pane.legend.identity"]',
    press: ["More for SPY", "Symbol info…"],
  },
  {
    id: "symbol-info-week",
    title: "Symbol info's All sessions: the week's bars, today's lit and the rest dimmed",
    url: "?view=desk",
    get tree() { return axisScene(TICKER); },
    unread: UNSERVED,
    book: PAPER,
    hover: '[data-eid="pane.legend.identity"]',
    press: ["More for SPY", "Symbol info…", "All sessions"],
  },
  {
    id: "watchlist-import",
    title: "Upload list… with the export: a new list named after the file, made active, its sections and bare tickers",
    url: "?view=desk",
    // Each ticker is what the kernel's listings say it is (`get/search?exact=1`).
    get tree() { return besideChart({
      ...flaggedTree(),
      ...Object.fromEntries(["AAPL", "MSFT", "NVDA"].map((ticker) => [`get/search?search=${ticker}&exact=1`, { rows: [{ symbol: ticker, class: "equity", mic: "XNAS" }] }])),
    }, ["watchlist"]); },
    lists: true,
    unread: UNSERVED,
    book: PAPER,
  },
  {
    id: "watchlist-import-invalid",
    title: "Upload list… with a file of separators alone: the Unreadable file refusal, no list made",
    url: "?view=desk",
    get tree() { return besideChart(flaggedTree(), ["watchlist"]); },
    lists: true,
    unread: UNSERVED,
    book: PAPER,
  },
);

// Indicator templates, the Favorite indicators menu and the favourite drawing tools bar. The chart holds Volume, SMA 20 and VWAP.
const MY_TEMPLATE = {
  "taji.indicators.templates": [
    { name: "taji-capture-tmpl", indicators: [{ definition: indicator("volume").id, params: VOLUME_PARAMS }, { definition: indicator("aroon").id, params: { length: 14 } }] },
  ],
  "taji.indicators.templates.recent": ["taji-capture-tmpl"],
};
const CARET = "Favorite indicators and indicators templates";
const OPEN_TEMPLATES = [CARET, "Templates", "Open template…"];
const templatesScene = (id: string, title: string, more: Partial<Scene> = {}): Scene => ({ id, title, url: "?view=desk", get tree() { return { ...indicatorsScene(), "trading/exits": { rows: [], notices: [] } }; }, unread: UNSERVED, book: PAPER, ...more });
SCENES.push(
  templatesScene("favorites-menu", "The caret's popover on its Indicators tab: the head, the starred scripts A–Z", {
    settings: { "taji.indicators.favorites": ["rsi", "aroon", "ema", "Volume Profile", "supertrend"] },
    press: [CARET],
  }),
  templatesScene("favorites-none", "No starred indicator: the Indicators tab says to star one", { press: [CARET] }),
  templatesScene("templates-menu", "The caret's Templates tab with no template: Save indicator template… and Open template…", { press: [CARET, "Templates"] }),
  templatesScene("templates-menu-recent", "The caret's Templates tab once one is saved: Recently used, the name over its indicators", {
    settings: MY_TEMPLATE,
    press: [CARET, "Templates"],
  }),
  templatesScene("save", "Save indicator template: the empty name, Remember Symbol and Interval, the chart's indicators, Save disabled", {
    press: [CARET, "Templates", "Save indicator template…"],
  }),
  templatesScene("save-filled", "Save indicator template with a name typed: Save enabled", {
    press: [CARET, "Templates", "Save indicator template…"],
    enter: { selector: '[data-eid="templates.save.name"]', text: "taji-capture-tmpl" },
  }),
  templatesScene("templates-empty", "Open template… with none saved: My templates' empty state", { press: OPEN_TEMPLATES }),
  templatesScene("templates-technicals", "The templates dialog on Technicals: Oscillators applies; four disabled as unmeasured, Swing Trading naming Zig Zag", { press: [...OPEN_TEMPLATES, "Technicals"] }),
  templatesScene("templates-financials", "The templates dialog on Financials: every row disabled, naming its first metric", { press: [...OPEN_TEMPLATES, "Financials"] }),
  templatesScene("templates-mine-hover", "My templates with one saved, its row hovered: the trash at its end", {
    settings: MY_TEMPLATE,
    press: OPEN_TEMPLATES,
    move: [700, 321],
  }),
  templatesScene("templates-delete", "A row's trash asks first: Remove this template?", {
    settings: MY_TEMPLATE,
    press: OPEN_TEMPLATES,
    after: ["Remove taji-capture-tmpl"],
  }),
  templatesScene("templates-apply", "A My templates row clicked: the chart's indicators removed, the template's added", {
    settings: MY_TEMPLATE,
    press: OPEN_TEMPLATES,
    click: { at: [700, 321] },
  }),
  templatesScene("drawings-bar", "Two starred drawing tools: the floating favourites bar at the chart's top centre, the strip's star at its foot", {
    settings: { "taji.drawings.favorites": ["trend", "ray"] },
  }),
  templatesScene("drawings-star", "All tools with Ray starred: its filled star", {
    settings: { "taji.drawings.favorites": ["ray"] },
    press: ["All tools"],
  }),
);

/** SPY's income statement as `get/fundamentals?kind=income` answers it: one row a line a period, a cost negative. */
const SERVED_INCOME = {
  rows: (
    [
      ["annual", "2023-12-31", 2023, null, 383, 214],
      ["annual", "2024-12-31", 2024, null, 391, 210],
      ["annual", "2025-12-31", 2025, null, 416, 221],
      ["ttm", "2026-06-30", 2026, null, 428, 226],
    ] as const
  ).flatMap(([period, period_end_date, fiscal_year, fiscal_quarter, revenue, cost]) =>
    (
      [
        ["revenue", revenue],
        ["cost_of_revenue", -cost],
        ["gross_profit", revenue - cost],
        ["operating_income", Math.round((revenue - cost) * 0.66)],
        ["consolidated_net_income_loss", Math.round((revenue - cost) * 0.56)],
      ] as const
    ).map(([line, billions]) => ({ symbol: "SPY", kind: "income", period, period_end_date, fiscal_year, fiscal_quarter, line, value: `${billions}000000000`, unit: "usd" })),
  ),
};

/** SPY's `get/fundamentals` rows of one statement `kind` as the kernel serves them: a row per line per period, `billions`
 *  times the period's scale, its `growth_pct` off the period before it of the same timeframe. */
const servedStatement = (
  kind: string,
  periods: readonly (readonly [period: string, end: string, year: number, quarter: number | null, scale: number])[],
  lines: readonly (readonly [line: string, billions: number])[],
) => ({
  rows: periods.flatMap(([period, period_end_date, fiscal_year, fiscal_quarter], i) =>
    lines.map(([line, billions]) => {
      const at = (j: number) => billions * periods[j]![4];
      const growth = i > 0 && periods[i - 1]![0] === period ? ((at(i) / at(i - 1) - 1) * 100).toFixed(4) : null;
      return { symbol: "SPY", knowable_utc: NOW, kind, period, period_end_date, fiscal_year, fiscal_quarter, line, value: `${Math.round(at(i) * 1e9)}`, unit: "usd", growth_pct: growth };
    }),
  ),
});
const SERVED_BALANCE = servedStatement(
  "balance",
  [
    ["annual", "2023-12-31", 2023, null, 0.94],
    ["annual", "2024-12-31", 2024, null, 1],
    ["annual", "2025-12-31", 2025, null, 1.07],
  ],
  [
    ["total_assets", 365],
    ["total_current_assets", 143],
    ["cash_and_equivalents", 30],
    ["short_term_investments", 32],
    ["accounts_receivable", 29],
    ["other_receivables", 26],
    ["inventories", 6],
    ["other_current_assets", 20],
    ["total_non_current_assets", 222],
    ["long_term_investments", 100],
    ["property_plant_equipment_net", 44],
    ["deferred_tax_assets", 18],
    ["goodwill", 22],
    ["intangible_assets_net", 8],
    ["other_non_current_assets", 30],
    ["total_liabilities", 308],
    ["total_current_liabilities", 176],
    ["debt_current", 10],
    ["current_portion_of_long_term_debt", 6],
    ["short_term_borrowings", 4],
    ["accounts_payable", 62],
    ["income_tax_payable", 3],
    ["accrued_payroll", 5],
    ["deferred_revenue_current", 8],
    ["other_current_liabilities", 88],
    ["total_non_current_liabilities", 132],
    ["long_term_debt_and_capital_lease_obligations", 98],
    ["operating_lease_liabilities", 11],
    ["deferred_tax_liabilities", 4],
    ["other_non_current_liabilities", 30],
    ["total_equity", 57],
    ["shareholders_equity", 55],
    ["retained_earnings", 12],
    ["common_stock", 1],
    ["additional_paid_in_capital", 70],
    ["treasury_stock", -25],
    ["accumulated_other_comprehensive_income", -4],
    ["preferred_stock", 1],
    ["minority_interest", 2],
    ["total_liabilities_and_equity", 365],
    ["total_debt", 108],
    ["net_debt", 78],
  ],
);
const SERVED_CASH_FLOW = servedStatement(
  "cash_flow",
  [
    ["quarterly", "2025-09-30", 2025, 3, 0.92],
    ["quarterly", "2025-12-31", 2025, 4, 1],
    ["quarterly", "2026-03-31", 2026, 1, 1.05],
    ["quarterly", "2026-06-30", 2026, 2, 1.1],
    ["ttm", "2026-06-30", 2026, null, 4.07],
  ],
  [
    ["net_cash_from_operating_activities", 27],
    ["cash_flow_net_income", 22],
    ["depreciation_depletion_and_amortization", 3],
    ["deferred_income_taxes", 1],
    ["change_in_accounts_receivable", -2],
    ["change_in_taxes_payable", 1],
    ["change_in_accounts_payable", 3],
    ["change_in_accrued_expenses", 1],
    ["change_in_inventories", -2],
    ["net_cash_from_investing_activities", -4],
    ["sale_of_property_plant_and_equipment", 1],
    ["purchase_of_business", -1],
    ["purchase_of_property_plant_and_equipment", -3],
    ["other_investing_activities", -1],
    ["net_cash_from_financing_activities", -22],
    ["sale_of_stock", 1],
    ["repurchase_of_stock", -20],
    ["issuance_of_long_term_debt", 1],
    ["dividends_paid", -4],
    ["common_dividends_paid", -4],
    ["free_cash_flow", 24],
  ],
);
/** The `ratios` lines the kernel derives off SPY's statements and daily close, each in its own unit. */
const SERVED_RATIOS = {
  rows: (
    [
      ["market_cap", "usd", "560000000000"],
      ["shares_outstanding", "shares", "917000000"],
      ["pe", "ratio", "24.31"],
      ["price_to_sales", "ratio", "1.31"],
      ["price_to_free_cash_flow", "ratio", "11.20"],
      ["pb", "ratio", "2.50"],
      ["enterprise_value", "usd", "640000000000"],
      ["return_on_equity", "percent", "24.40"],
      ["return_on_assets", "percent", "11.70"],
      ["gross_margin", "percent", "43.50"],
      ["operating_margin", "percent", "29.20"],
      ["net_margin", "percent", "22.10"],
      ["current_ratio", "ratio", "1.80"],
      ["debt_to_equity", "ratio", "0.84"],
    ] as const
  ).map(([line, unit, value]) => ({ symbol: "SPY", knowable_utc: NOW, kind: "ratios", period: unit === "percent" ? "ttm" : "snapshot", period_end_date: null, fiscal_year: null, fiscal_quarter: null, line, value, unit, growth_pct: null })),
};

const INCOME_LINES = ["revenue", "cost_of_revenue", "gross_profit", "operating_income", "income_before_income_taxes", "income_taxes", "consolidated_net_income_loss"] as const;

/** A symbol's annual `kind=income` rows in the kernel's shape: per fiscal year its end and each line's value
 *  and provider, in `INCOME_LINES` order. */
function statedIncome(symbol: string, unit: string, years: readonly (readonly [string, number, readonly (readonly [string, string])[]])[]) {
  return {
    rows: years.flatMap(([period_end_date, fiscal_year, cells]) =>
      cells.map(([value, provider], i) => ({ symbol, kind: "income", period: "annual", period_end_date, fiscal_year, fiscal_quarter: null, line: INCOME_LINES[i], value, unit, provider })),
    ),
  };
}

const XOM_INCOME = (
  [
    ["2022-12-31", 2022, ["400000", "-300000", "100000", "60000", "70000", "-20000", "50000"]],
    ["2023-12-31", 2023, ["350000", "-260000", "90000", "50000", "55000", "-15000", "40000"]],
    ["2024-12-31", 2024, ["340000", "-255000", "85000", "42000", "48000", "-13000", "35000"]],
    ["2025-12-31", 2025, ["330000", "-250000", "80000", "38000", "42000", "-12000", "30000"]],
  ] as const
).map(([end, year, millions]) => [end, year, millions.map((m, i) => [`${m}000000`, i >= 1 && i <= 3 ? "yahoo" : "edgar"] as const)] as const);

const TM_INCOME = (
  [
    ["2023-03-31", 2023, ["40000000", "-34000000", "6000000", "3000000", "3500000", "-1000000", "2500000"]],
    ["2024-03-31", 2024, ["45000000", "-38000000", "7000000", "3600000", "4200000", "-1200000", "3000000"]],
    ["2025-03-31", 2025, ["48000000", "-40000000", "8000000", "3800000", "4500000", "-1300000", "3200000"]],
    ["2026-03-31", 2026, ["50000000", "-42000000", "8000000", "4000000", "4600000", "-1400000", "3200000"]],
  ] as const
).map(([end, year, millions]) => [end, year, millions.map((m) => [`${m}000000`, "yahoo"] as const)] as const);

// Financials: the page's empty state (no linked provider serves `get/fundamentals`), the served income statement, and the details' fundamentals
SCENES.push(
  ...(
    [
      ["financials-overview", "Financials on SPY with nothing served: the empty state naming Financials, served by Massive and SEC EDGAR (the kind income)", []],
      ["financials-statements", "Statements with nothing served: the pills, the empty state naming the income statement, served by Massive and SEC EDGAR", ["Statements"]],
      ["financials-balance", "Statements > Balance sheet: the empty state naming the balance sheet, served by Massive and SEC EDGAR", ["Statements", "Balance sheet"]],
      ["financials-cashflow-quarterly", "Statements > Cash flow, Quarterly: the empty state naming the cash flow statement, served by Massive and SEC EDGAR", ["Statements", "Cash flow", "Quarterly"]],
      ["financials-statistics", "Statistics: the empty state naming Statistics, served by Massive and SEC EDGAR (the kind ratios)", ["Statistics"]],
      ["financials-dividends", "Dividends: the empty state naming Dividends", ["Dividends"]],
      ["financials-earnings", "Earnings: the empty state naming Earnings", ["Earnings"]],
      ["financials-segments", "Segments: the empty state naming Segments", ["Segments"]],
    ] as const
  ).map(([id, title, press]): Scene => ({ id, title, url: "?view=desk", get tree() { return besideChart({ ...axisScene(TICKER), "trading/exits": { rows: [], notices: [] } }, ["financials"]); }, book: PAPER, unread: UNSERVED, ...(press.length ? { press: [...press] } : {}) })),
  {
    id: "financials-statements-served",
    title: "Statements on SPY served by the kernel's `get/fundamentals` lines: three fiscal years and TTM, costs negative",
    url: "?view=desk",
    get tree() { return besideChart({ ...axisScene(TICKER), "trading/exits": { rows: [], notices: [] }, "get/fundamentals?symbols=equity:SPY&kind=income": SERVED_INCOME }, ["financials"]); },
    book: PAPER,
    unread: UNSERVED,
    press: ["Statements"],
  },
  {
    id: "financials-overview-served",
    title: "Financials on SPY served by the kernel's `get/fundamentals` lines: Growth and Profitability off the income statement, its performance bars and the revenue-to-profit waterfall",
    url: "?view=desk",
    get tree() { return besideChart({ ...axisScene(TICKER), "trading/exits": { rows: [], notices: [] }, "get/fundamentals?symbols=equity:SPY&kind=income": SERVED_INCOME }, ["financials"]); },
    book: PAPER,
    unread: UNSERVED,
  },
  ...(
    [
      ["financials-overview-stalled", "Financials on SPY while `get/fundamentals` is unanswered: the Overview's section and its two cards, empty", []],
      ["financials-statistics-stalled", "Statistics on SPY while `get/fundamentals` is unanswered: the table's head, Metrics and Current, no rows", ["Statistics"]],
    ] as const
  ).map(([id, title, press]): Scene => ({ id, title, url: "?view=desk", get tree() { return besideChart({ ...axisScene(TICKER), "trading/exits": { rows: [], notices: [] } }, ["financials"]); }, book: PAPER, unread: UNSERVED, stall: { "get/fundamentals": Infinity }, ...(press.length ? { press: [...press] } : {}) })),
  ...(
    [
      ["financials-balance-served", "Statements > Balance sheet on SPY served by the kernel: three fiscal years, every line of the tree the kernel serves under its collapsed depth-0 rows", "balance", SERVED_BALANCE, ["Statements", "Balance sheet"]],
      ["financials-cashflow-served", "Statements > Cash flow, Quarterly on SPY served by the kernel: four quarters and TTM, every served line of the tree under its collapsed depth-0 rows, outflows negative", "cash_flow", SERVED_CASH_FLOW, ["Statements", "Cash flow", "Quarterly"]],
      ["financials-statistics-served", "Statistics on SPY served by the kernel: the ratios in one Current column under Key stats, Valuation, Profitability, Liquidity and Solvency", "ratios", SERVED_RATIOS, ["Statistics"]],
    ] as const
  ).map(
    ([id, title, kind, served, press]): Scene => ({
      id,
      title,
      url: "?view=desk",
      get tree() { return besideChart({ ...axisScene(TICKER), "trading/exits": { rows: [], notices: [] }, [`get/fundamentals?symbols=equity:SPY&kind=${kind}`]: served }, ["financials"]); },
      book: PAPER,
      unread: UNSERVED,
      press: [...press],
    }),
  ),
  ...(
    [
      ["financials-balance-aapl", "Statements > Balance sheet on AAPL, every opener open: the rows in its order, Treasury stock absent (AAPL retires its buybacks)", "balance", AAPL_BALANCE, ["Balance sheet"]],
      ["financials-balance-aapl-quarterly", "Statements > Balance sheet, Quarterly on AAPL, every opener open: five quarters", "balance", AAPL_BALANCE, ["Balance sheet", "Quarterly"]],
      ["financials-cashflow-aapl", "Statements > Cash flow on AAPL, every opener open: outflows negative, Total cash dividends paid over Common dividends paid", "cash_flow", AAPL_CASH_FLOW, ["Cash flow"]],
      ["financials-cashflow-aapl-quarterly", "Statements > Cash flow, Quarterly on AAPL, every opener open: five quarters and TTM, the Yahoo-filled lines' TTM summed over their joined quarters", "cash_flow", AAPL_CASH_FLOW, ["Cash flow", "Quarterly"]],
    ] as const
  ).map(
    ([id, title, kind, served, press]): Scene => ({
      id,
      title,
      url: "?view=desk",
      get tree() { return besideChart({ ...axisScene({ ...TICKER, symbol: "AAPL" }), "trading/exits": { rows: [], notices: [] }, [`get/fundamentals?symbols=equity:AAPL&kind=${kind}`]: served }, ["financials"]); },
      book: PAPER,
      unread: UNSERVED,
      width: 1600,
      height: 1400,
      press: [
        "Statements",
        ...press,
        ...(kind === "balance"
          ? ["Total assets", "Total current assets", "Total non-current assets", "Total liabilities", "Total current liabilities", "Short term debt", "Total non-current liabilities", "Total equity", "Shareholders' equity"]
          : ["Cash flow from operating activities", "Cash flow from investing activities", "Cash flow from financing activities", "Total cash dividends paid"]),
      ],
    }),
  ),
  ...(
    [
      ["financials-statements-joined", "Statements on XOM as the kernel joins them: EDGAR's revenue, pretax income, taxes and net income, Yahoo filling cost of revenue, gross profit and operating income", "XOM", "usd", XOM_INCOME],
      ["financials-statements-jpy", "Statements on TM off Yahoo in its reporting currency: the header names JPY, figures in yen", "TM", "jpy", TM_INCOME],
    ] as const
  ).map(
    ([id, title, symbol, unit, lines]): Scene => ({
      id,
      title,
      url: "?view=desk",
      get tree() { return besideChart({ ...axisScene({ ...TICKER, symbol: `equity:${symbol}` }), "trading/exits": { rows: [], notices: [] }, [`get/fundamentals?symbols=equity:${symbol}&kind=income`]: statedIncome(symbol, unit, lines) }, ["financials"]); },
      book: PAPER,
      unread: UNSERVED,
      press: ["Statements"],
    }),
  ),
  ...(
    [
      ["financials-provider-filled", "Statements, Quarterly on XOM as the kernel joins them: the pointer on Gross profit's TTM, Yahoo's sum of its four filled quarters, its tip naming Yahoo Finance"],
      ["financials-provider-stated", "Statements, Quarterly on XOM: the pointer on Total revenue's TTM, its tip naming SEC EDGAR"],
    ] as const
  ).map(
    ([id, title]): Scene => ({
      id,
      title,
      url: "?view=desk",
      get tree() { return besideChart({ ...axisScene({ ...TICKER, symbol: "equity:XOM" }), "trading/exits": { rows: [], notices: [] }, "get/fundamentals?symbols=equity:XOM&kind=income": XOM_QUARTERLY_INCOME }, ["financials"]); },
      book: PAPER,
      unread: UNSERVED,
      press: ["Statements", "Quarterly"],
    }),
  ),
  { id: "details-sections-menu", title: "The details' sections menu: Financials under Fundamentals, the rest not in Taji yet", url: "?view=desk", get tree() { return besideChart(axisScene(TICKER), ["watchlist", "details"]); }, book: PAPER, unread: UNSERVED, press: ["Metrics"] },
  { id: "details-more-menu", title: "The details' … menu: the section checkboxes, Earnings off, the ones Taji draws enabled", url: "?view=desk", get tree() { return besideChart(axisScene(TICKER), ["watchlist", "details"]); }, book: PAPER, unread: UNSERVED, press: ["Details settings"] },
  // At the pane's narrowest, 232, two over the 230 details.
  {
    id: "details-fundamentals",
    title: "AAPL picked in the Watchlist: the fundamentals sections nothing serves as the empty state",
    url: "?view=desk",
    get tree() { return besideChart(axisScene(TICKER), ["watchlist", "details"], 19); },
    book: PAPER,
    unread: UNSERVED,
    click: { at: WL_ROW("equity:AAPL") },
  },
);

// AAPL's latest short interest as Yahoo's `get/fundamentals?kind=short_interest` serves it: the month's figure with its days to cover, and the one before.
const AAPL_SHORT = {
  "get/fundamentals?symbols=equity:AAPL&kind=short_interest": {
    rows: [
      { symbol: "AAPL", knowable_utc: NOW, kind: "short_interest", period: "snapshot", period_end_date: "2026-09-30", line: "short_interest", value: "100000000", unit: "shares", provider: "yahoo" },
      { symbol: "AAPL", knowable_utc: NOW, kind: "short_interest", period: "snapshot", period_end_date: "2026-10-15", line: "short_interest", value: "110000000", unit: "shares", provider: "yahoo" },
      { symbol: "AAPL", knowable_utc: NOW, kind: "short_interest", period: "snapshot", period_end_date: "2026-10-15", line: "days_to_cover", value: "2.5", unit: "ratio", provider: "yahoo" },
    ],
  },
};
SCENES.push({
  id: "details-short-interest",
  title: "AAPL's Key stats expanded: Short interest and Days to cover under Shares float, off the latest short_interest row",
  url: "?view=desk",
  get tree() { return besideChart({ ...axisScene(TICKER), ...AAPL_SHORT }, ["watchlist", "details"], 19); },
  book: PAPER,
  unread: UNSERVED,
  click: { at: WL_ROW("equity:AAPL") },
  after: ["Show more"],
});

// Symbol notes in the details' place.
const NOTES = `desk/${DESK}/symbol_notes`;
const symbolNote = (id: string, symbol: string | null, text: string, ago: number) => ({ id, symbol, text, created_utc: NOW - ago, edited_utc: NOW - ago });
const NOTED = [
  symbolNote("n1", "SPY", "Gap fill to 668 before the open; size down if it holds.", 600),
  symbolNote("n2", null, "CPI Thursday 8:30 ET: flat into the print.", 3_600),
  symbolNote("n3", "SPY", "Held the 50-day on the retest.\nWatch 672 for the breakout.", 86_400 + 600),
  symbolNote("n4", "AAPL", "Earnings Oct 29 after the close.", 9 * 86_400),
];
const notesScene = (id: string, title: string, notes: unknown[], more: Partial<Scene> = {}): Scene =>
  withPanes(
    {
      id,
      title,
      url: "?view=desk",
      get tree() { return { ...axisScene(TICKER), [NOTES]: notes }; },
      unread: UNSERVED,
      book: PAPER,
      ...more,
      press: ["Add note", ...(more.press ?? [])],
    },
    ["watchlist", "details"],
  );
const FIELD = '[data-eid="symbol-notes.field"]';
SCENES.push(
  notesScene("notes-empty", "The details' pencil: SPY notes, Write your first note, the composer with Add disabled", []),
  notesScene("notes-composer", "The composer typed into: Add enabled", [], {}),
  notesScene("notes-add", "Add posts the note on SPY", [], {
    enter: { selector: FIELD, text: "Gap fill to 668 before the open" },
    after: ["Add"],
  }),
  notesScene("notes-filled", "SPY's two notes, newest edit first: Today and Yesterday with their times, no rule between", NOTED),
  notesScene("notes-edit", "Edit: the note's text in the composer, Save in Add's place, the card dimmed", NOTED, { press: ["Edit"] }),
  notesScene("notes-remove", "The trash removes the note at once: no confirm", NOTED, { press: ["Remove"] }),
  notesScene("notes-switch", "Mid-edit on SPY, AAPL's row menu › Add note for AAPL: AAPL's pane with an empty composer and Add, not SPY's draft", NOTED, {
    press: ["Edit"],
    click: { at: WL_ROW("equity:AAPL"), button: "right" },
    after: ["Add note for AAPL"],
  }),
  notesScene("notes-all-empty", "All notes with none: the empty line", [], { press: ["All notes"] }),
  notesScene("notes-all", "All notes grouped: SPY, AAPL, then Non-symbol related notes last", NOTED, { press: ["All notes"] }),
  notesScene("notes-all-group", "A group clicked: Non-symbol related notes, its one note", NOTED, { press: ["All notes", "Non-symbol related notes"] }),
  {
    id: "notes-legend",
    title: "The legend's ⋯ › Add text note for SPY opens SPY notes",
    url: "?view=desk",
    get tree() { return besideChart({ ...axisScene(TICKER), [NOTES]: NOTED }, ["watchlist", "details"]); },
    unread: UNSERVED,
    book: PAPER,
    hover: '[data-eid="pane.legend.identity"]',
    press: ["More for SPY", "Add text note for SPY"],
  },
  {
    id: "notes-key",
    title: "⌥N on the chart opens SPY notes",
    url: "?view=desk",
    get tree() { return besideChart({ ...axisScene(TICKER), [NOTES]: NOTED }, ["watchlist", "details"]); },
    unread: UNSERVED,
    book: PAPER,
    click: { at: [500, 400] },
    key: "Alt+KeyN",
  },
);

// Event badges: earnings, dividends, splits and the latest news on the price pane's floor, off fixture answers;
// `events-none` serves none, so no badge draws.
const weekend = (t: number) => [0, 6].includes(new Date(t * 1000).getUTCDay());
const earningsRow = (symbol: string, date: string, estimate: number | null, actual: number | null, revenue: Pick<Quarter, "revenueEstimate" | "revenueActual"> = {}): Quarter => ({ symbol, date, timing: "amc", estimate, actual, ...revenue });
/** A `get/corporate_actions` row on the kernel's columns: ISO 15022 `caev`, Massive's `split_from`/`split_to` as `ratio_from`/`ratio_to`. */
const actionRow = (symbol: string, caev: string, ex_date: string, more: object) => ({ id: `${symbol}-${caev}-${ex_date}`, symbol, knowable_utc: NOW - 86_400 * 30, caev, ex_date, currency: "USD", ...more });
const dividendRow = (symbol: string, ex_date: string, pay_date: string, amount: number) => actionRow(symbol, "DVCA", ex_date, { pay_date, amount: String(amount) });
/** A `get/news` row on the kernel's columns, published `ago` seconds before now. */
const newsRow = (id: string, symbols: string[], headline: string, source: string, ago: number) => ({ id, symbols, knowable_utc: NOW - ago, published_utc: NOW - ago, headline, source });
function eventsScene(symbol: string, timeframe: "D" | "W", served: boolean): Tree {
  const rows =
    timeframe === "D"
      ? walk(250, 86_400, 262, 22, 0.01, weekend)
      : walk(260, 7 * 86_400, 118, 60, 0.01).map((bar) => ({ ...bar, t: bar.t + 4 * 86_400 }));
  const tree = boundScene((bars) => [volumeBound(bars)], chartScene(symbol, timeframe, rows.map((bar) => ({ ...bar, v: bar.v * 20_000 })), EQUITY, []));
  if (!served) return tree;
  const aapl = symbol === "AAPL";
  return {
    ...tree,
    [earningsKey(symbol, new Date(rows[0]!.t * 1000).toISOString().slice(0, 10), dayPlus("2026-09-30", 120))]: earningsAnswer(
      aapl
        ? [earningsRow("AAPL", "2025-10-30", 1.5, 1.6), earningsRow("AAPL", "2026-01-29", 2.5, 2.6, { revenueEstimate: { value: 130_000_000_000, by: "massive" }, revenueActual: { value: 135_000_000_000, by: "massive" } }), earningsRow("AAPL", "2026-04-30", 1.6, 1.65), earningsRow("AAPL", "2026-07-30", 1.7, 1.65), earningsRow("AAPL", "2026-10-08", 1.6, null)]
        : [
            earningsRow("NVDA", "2024-05-22", 5.5, 6),
            earningsRow("NVDA", "2024-08-28", 0.6, 0.65),
            earningsRow("NVDA", "2024-11-20", 0.7, 0.75),
            earningsRow("NVDA", "2025-02-26", 0.8, 0.85),
            earningsRow("NVDA", "2025-05-28", 0.7, 0.8),
            earningsRow("NVDA", "2025-08-27", 1, 1.05),
            earningsRow("NVDA", "2025-11-19", 1.2, 1.25),
            earningsRow("NVDA", "2026-02-25", 1.5, 1.6),
            earningsRow("NVDA", "2026-05-27", 1.7, 1.8),
            earningsRow("NVDA", "2026-08-26", 2, 2.1),
            earningsRow("NVDA", "2026-11-18", 2.5, null, { revenueEstimate: { value: 100_000_000_000, by: "yahoo" } }),
          ],
    ),
    "get/corporate_actions": {
      rows: aapl
        ? [dividendRow("AAPL", "2025-11-10", "2025-11-13", 0.25), dividendRow("AAPL", "2026-02-09", "2026-02-12", 0.25), dividendRow("AAPL", "2026-05-11", "2026-05-14", 0.3), dividendRow("AAPL", "2026-08-10", "2026-08-13", 0.3)]
        : [
            dividendRow("NVDA", "2024-03-05", "2024-03-27", 0.05),
            actionRow("NVDA", "SPLF", "2024-06-10", { ratio_from: "1", ratio_to: "4" }),
            dividendRow("NVDA", "2024-06-11", "2024-06-28", 0.02),
            ...["2024-09-12", "2024-12-05", "2025-03-12", "2025-06-11", "2025-09-11", "2025-12-04", "2026-03-11", "2026-06-10", "2026-09-10"].map((ex) => dividendRow("NVDA", ex, ex, 0.02)),
          ],
    },
    "get/news": {
      rows: [
        newsRow(
          "1",
          [symbol],
          "Example headline",
          "Example Wire",
          600,
        ),
      ],
    },
  };
}
/** An 8-K filed on an earnings day and another on a quiet one, off `get/filings?forms=8-K`, SEC filings on. */
function filingsOnEarnings(): Tree {
  const tree = eventsScene("AAPL", "D", true);
  const view = `desk/${DESK}/chart/1/view`;
  const was = tree[view] as { settings?: object };
  const eight = (n: number, filed: string, title: string, items: string[]) => filing(n, filed, "8-K", title, { items, cik: "0001000001", company: "Apple Inc.", symbols: ["AAPL"] });
  return {
    ...tree,
    [view]: { ...was, settings: { ...was.settings, events_filings: true } },
    "get/filings?symbols=equity:AAPL&forms=8-K": { rows: [eight(7, "2026-04-30", "Results of operations and financial condition", ["2.02", "9.01"]), eight(3, "2026-04-09", "Departure of directors or certain officers", ["5.02"])] },
  };
}
const eventScene = (id: string, title: string, symbol: string, timeframe: "D" | "W", more: Partial<Scene> = {}): Scene => ({
  id,
  title,
  url: "?view=desk",
  get tree() { return eventsScene(symbol, timeframe, true); },
  book: PAPER,
  ...more,
});
SCENES.push(
  eventScene("events-aapl-1d", "AAPL 1D: earnings (beat, one miss), dividends, the upcoming earnings past the last bar on its dashed line, the latest news", "AAPL", "D"),
  eventScene("events-nvda-1w", "NVDA 1W: the split and the dividend stacked on the week of 10 Jun '24, the earnings one bar left", "NVDA", "W"),
  eventScene("events-hover", "A dividend badge hovered: lit, its dashed line up the pane", "AAPL", "D", { hover: '[data-eid="pane.event"][data-kind="dividend"]' }),
  eventScene("events-card-earnings", "A past earnings badge clicked: Earnings & Revenue, EPS and revenue each reported, estimated and its surprise", "AAPL", "D", { press: ["Earnings beat, Thu 30 Apr '26"] }),
  eventScene("events-card-upcoming", "The upcoming earnings clicked: its estimated date, EPS and revenue estimates, Earnings call disabled", "NVDA", "W", { press: ["Earnings upcoming, Wed 18 Nov '26"] }),
  eventScene("events-card-dividend", "A dividend badge clicked: ex-dividend date, amount, payment date", "AAPL", "D", { press: ["Dividend, Mon 11 May '26"] }),
  eventScene("events-card-split", "The split badge clicked: Split: 4/1", "NVDA", "W", { press: ["Split, Mon 10 Jun '24"] }),
  eventScene("events-card-news", "The latest news badge clicked: Latest updates, its newest story", "NVDA", "W", { press: ["Latest updates"] }),
  eventScene("events-settings", "Settings › Events: Dividends, Splits, Earnings, Earnings breaks nested off and disabled, Latest news on, Session breaks", "NVDA", "W", { press: ["Settings", "Events"] }),
  eventScene("events-settings-breaks", "Settings › Events: Earnings breaks disabled under Earnings, a click on it leaving it unticked (title: Earnings breaks aren't drawn yet)", "NVDA", "W", {
    press: ["Settings", "Events"],
    click: { at: 'role=checkbox[name="Earnings breaks" s]' },
  }),
  eventScene("events-settings-breaks-ok", "A click on the disabled Earnings breaks, then Ok: no set_view posted", "NVDA", "W", {
    press: ["Settings", "Events"],
    click: { at: 'role=checkbox[name="Earnings breaks" s]' },
    after: ["Ok"],
  }),
  { id: "events-none", title: "AAPL 1D with no provider serving events: no badges", url: "?view=desk", get tree() { return eventsScene("AAPL", "D", false); }, book: PAPER },
  ...(["", "earnings", "filing"] as const).map((hovered): Scene => ({
    id: hovered ? `events-filing-on-earnings-${hovered}` : "events-filing-on-earnings",
    title: `AAPL 1D, SEC filings on: the 2.02 8-K filed on the earnings day of 30 Apr '26 and a 5.02 8-K on 9 Apr${hovered ? `, the ${hovered} badge hovered: lit, its dashed line` : ": the E on the floor, the 8-K badge beside it, both showing"}`,
    url: "?view=desk",
    get tree() { return filingsOnEarnings(); },
    book: PAPER,
    ...(hovered ? { hover: hovered === "earnings" ? "[aria-label=\"Earnings beat, Thu 30 Apr '26\"]" : "[aria-label^=\"8-K, \"][aria-label$=\"Thu 30 Apr '26\"]" } : {}),
  })),
);

// The hotkey gate: each key a scene presses, and what it does.
SCENES.push(
  {
    id: "hk-session",
    title: "⌥⇧E on SPY 5m in regular hours: the session switched to extended, the bottom bar's ETH",
    url: "?view=desk",
    get tree() { return bottomScene(); },
    book: PAPER,
    click: { at: [400, 400] },
    key: "Alt+Shift+KeyE",
  },
  {
    id: "hk-watch",
    title: "⌥W on MSFT's chart: MSFT added to the active watchlist, its row last",
    url: "?view=desk",
    get tree() { return besideChart(axisScene({ ...TICKER, symbol: "MSFT" }), ["watchlist"]); },
    book: PAPER,
    lists: true,
    click: { at: [400, 400] },
    key: "Alt+KeyW",
  },
  {
    id: "hk-cut",
    title: "Range high selected, then ⌘X: cut, the line gone",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    book: PAPER,
    press: ["Range high"],
    key: "Meta+x",
  },
  {
    id: "hk-escape",
    title: "Range high selected, then Esc: the selection cleared, no handles, no floating bar",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    book: PAPER,
    press: ["Range high"],
    key: "Escape",
  },
  {
    id: "hk-wheel-remove",
    title: "A mouse wheel click on Range high's line removes it",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    book: PAPER,
  },
  {
    id: "hk-multiselect",
    title: "Range high selected, then ⌘-click on the trendline: both selected",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    book: PAPER,
    press: ["Range high"],
  },
  {
    id: "hk-tab",
    title: "F6 on the left chart: focus_pane posted for the right one, which takes the ring",
    url: "?view=desk",
    get tree() { return syncScene(); },
    book: PAPER,
    focus: true,
    click: { at: [400, 400] },
    key: "F6",
  },
  { id: "hk-maximize", title: "⌥↵ on the left chart: it alone takes the canvas", url: "?view=desk", get tree() { return syncScene(); }, book: PAPER, click: { at: [400, 400] }, key: "Alt+Enter" },
  { id: "hk-maximize-click", title: "⌥-click on the left chart: it alone takes the canvas", url: "?view=desk", get tree() { return syncScene(); }, book: PAPER },
  {
    id: "hk-pane-maximize",
    title: "A double-click on RSI's empty pane: RSI maximized",
    url: "?view=desk",
    get tree() { return paneScene(); },
    book: PAPER,
  },
  {
    id: "hk-pane-collapse",
    title: "⌘-double-click on RSI's empty pane: RSI collapsed",
    url: "?view=desk",
    get tree() { return paneScene(); },
    book: PAPER,
  },
  {
    id: "hk-group-drag",
    title: "The staged buy's stop dragged with ⇧ held: the whole group moves, the entry and take profit with it",
    url: "?view=desk",
    tree: TICKET,
    replies: ROUTE(PAPER),
    book: PAPER,
    drag: [{ x: 600, price: 183.5 }, { x: 600, price: 183.79 }],
    drop: true,
  },
  {
    id: "hk-watchlist-space",
    title: "AAPL's row clicked, then Space twice: TSLA, then NFLX charted",
    url: "?view=desk",
    get tree() { return besideChart(axisScene(TICKER), ["watchlist"]); },
    book: PAPER,
    click: { at: WL_ROW("equity:AAPL") },
    key: [" ", " "],
  },
  {
    id: "hk-watchlist-back",
    title: "NFLX's row clicked, then ⇧Space and ↑: TSLA, then AAPL charted",
    url: "?view=desk",
    get tree() { return besideChart(axisScene(TICKER), ["watchlist"]); },
    book: PAPER,
    click: { at: WL_ROW("equity:NFLX") },
    key: ["Shift+Space", "ArrowUp"],
  },
  {
    id: "hk-watchlist-select-up",
    title: "NFLX clicked, ⇧↑ twice, ⌥↵: NFLX, TSLA and AAPL, every one flagged, unflagged together",
    url: "?view=desk",
    get tree() { return besideChart(flaggedTree(), ["watchlist"]); },
    book: PAPER,
    click: { at: WL_ROW("equity:NFLX") },
    key: ["Shift+ArrowUp", "Shift+ArrowUp", "Alt+Enter"],
  },
  {
    id: "hk-watchlist-all",
    title: "AAPL clicked, ⌘A, ⌥↵: every row selected and flagged red, ETH/USD last",
    url: "?view=desk",
    get tree() { return besideChart(flaggedTree(), ["watchlist"]); },
    book: PAPER,
    click: { at: WL_ROW("equity:AAPL") },
    key: ["Meta+a", "Alt+Enter"],
  },
  screenerScene("hk-screener-step", "A provider's movers: TSLA's row clicked, then ↓: the next row charted", {
    click: { at: MOVER("TSLA") },
    key: "ArrowDown",
  }),
  screenerScene("hk-screener-back", "NVDA's row clicked, then ↑ and ⇧Space: AAPL, then TSLA charted", {
    click: { at: MOVER("NVDA") },
    key: ["ArrowUp", "Shift+Space"],
  }),
  screenerScene("hk-screener-filter", "A row clicked, then ⇧F: Add filter open", { click: { at: MOVER("TSLA") }, key: "Shift+F" }),
);

// Hotlists: the Watchlists dialog's Hotlists over Alpaca and IBKR linked; a list
// opens read-only in the widget off a fixture Alpaca movers answer to its `list` ask (22 gainers, the widget keeps the 20), never
// posting to the Desk's watchlist.
const HOT_OPEN = ["Watchlists", "Open list…", "Hotlists"];
const HOT_GAINERS: [string, number, number][] = [
  ["OPEN", 10, 30], ["RGTI", 50, 25], ["QBTS", 35, 20], ["SOUN", 20, 15], ["PLUG", 5, 12],
  ["WULF", 15, 10], ["SOFI", 30, 8], ["CRWV", 130, 7], ["AAL", 13, 6], ["ONDS", 8, 5],
  ["GRAB", 6, 4.5], ["NU", 16, 4], ["IREN", 60, 3.5], ["MARA", 20, 3], ["RIOT", 17.5, 2.5],
  ["HOOD", 140, 2.2], ["NOK", 6, 2], ["PLTR", 180, 1.8], ["INTC", 37, 1.5], ["F", 12, 1.2],
  ["T", 26, 1.1], ["CIFR", 15, 1],
];
// Alpaca answers both lists' asks with its one movers answer, both sides in it: the window takes the list's side.
const HOT_ANSWER = {
  provider: "alpaca",
  rows: [
    ...HOT_GAINERS.map(([symbol, price, pct], i) => moverRow(i + 1, symbol, String(price), ((price * pct) / (100 + pct)).toFixed(2), String(pct), "percent_change_gainers")),
    moverRow(1, "BYND", "2", "-0.6", "-23.1", "percent_change_losers"),
  ],
};
const hotTree = (): Tree => ({
  ...flaggedTree(),
  "data/coverage": { ...coverage, data: coverage.data.map((row) => (row.provider === "ibkr" ? { ...row, linked: true } : row)) },
  "get/screener?class=equity&list=percent_change_gainers&limit=20": HOT_ANSWER,
  "get/screener?class=equity&list=percent_change_losers&limit=20": HOT_ANSWER,
});
const hotScene = (id: string, title: string, more: Partial<Scene>): Scene => withPanes({ id, title, url: "?view=desk", get tree() { return hotTree(); }, book: PAPER, ...more }, ["watchlist"]);
const HOT_GAIN = [...HOT_OPEN, "Percent Change Gainers"];
SCENES.push(
  hotScene("hotlists-dialog", "Open list… › Hotlists: USA's five pills, US Exchanges picked, the USA picker at the row's end, the nine lists", { press: HOT_OPEN }),
  hotScene("hotlists-pills", "Hotlists reopened on OTC, the pill an earlier open left picked (dialog-hotlists-usa.jpg)", { press: HOT_OPEN, settings: { "taji.hotlists.pill": "OTC" } }),
  hotScene("hotlists-country", "The USA picker: Sources in the dialog's place, its regions in two columns, USA current", { press: [...HOT_OPEN, "USA"] }),
  hotScene("hotlists-canada", "Canada picked in Sources: CSE, NEO, TSX and TSXV, CSE picked, the picker naming Canada", { press: [...HOT_OPEN, "USA", "Canada"] }),
  hotScene("hotlists-unranked", "Percent Range Gainers opened: its title and lock in the widget, No linked provider ranks this list (the kernel's 501)", {
    press: [...HOT_OPEN, "Percent Range Gainers"],
    unread: { "get/screener": { status: 501, body: { error: "not_served", product: "screener", class: "equity", skipped: ["alpaca", "ibkr"], reason: "alpaca: ranks no percent_range_gainers on US; ibkr: ranks no percent_range_gainers on US" } } },
  }),
  hotScene("hotlists-open", "Percent Change Gainers opened: US Exchanges, Percent Change Gainers with a lock, the list's columns, Alpaca's first 20 in their rank", { press: HOT_GAIN }),
  hotScene("hotlists-menu", "The hotlist's title menu: Make a copy… enabled, Rename, Add section and Clear list disabled, the hotlist first under Recently used", { press: [...HOT_GAIN, "Watchlists"] }),
  hotScene("hotlists-copy", "Make a copy… of the hotlist: a Desk list of its 20 rows, made active", {
    press: [...HOT_GAIN, "Watchlists", "Make a copy…"],
    key: "Enter",
    lists: true,
  }),
  hotScene("hotlists-back", "Recently used › Watchlist from the hotlist's menu: the Desk's own list again", { press: [...HOT_GAIN, "Watchlists", "Watchlist"] }),
);

// The note card hovered.
SCENES.push(
  notesScene("notes-hover", "A note card hovered: its fill, the pencil and the trash on its meta line", NOTED, {}),
);

// Each desk's own Agent chat, held by the kernel and shown at once on a desk switch; a history row renamed in
// place or deleted after its ask.
const SWING = "01994f5c-8f00-7000-8000-00000000d1b3";
const SWING_CHAT = "00000000-0000-4000-8000-000000000023";
const LEVELS = "Where are SPY's key levels?";
const DAY_FRAMES: [string, unknown][] = [["prompt", { text: QUESTION.text }], ...READ, chunk("agent_message_chunk", ANSWER), ["done", { stopReason: "end_turn" }]];
const SWING_FRAMES: [string, unknown][] = [
  ["prompt", { text: LEVELS }],
  chunk("agent_message_chunk", "**Support** sits at 770.00, the 20-day average; **resistance** at 780.00, the swing high. A daily close outside either sets the next leg."),
  ["done", { stopReason: "end_turn" }],
];
/** The Agent open on the Day desk beside a Swing desk (a copy of it), each with its own chat and history. */
const twoDesks = (title: string, more: Partial<Scene>): Scene => {
  const tree = { ...axisScene(TICKER), "agent/adapters": AGENTS };
  const swing = Object.entries(tree).filter(([key]) => key.startsWith(`desk/${DESK}`));
  const at = (ago: number) => new Date((NOW - ago) * 1000).toISOString();
  return {
    id: "",
    title,
    url: "?view=desk",
    get tree() { return {
      ...tree,
      ...Object.fromEntries(swing.map(([key, value]) => [key.replace(DESK, SWING), value])),
      desks: [
        { ...root.desks[0]!, name: "Day desk" },
        { ...root.desks[0]!, id: SWING, name: "Swing desk", active: false },
      ],
      [`agent/chats/${DESK}`]: [
        { session: AGENT_SESSION, agent: "claude", title: QUESTION.text, at: at(120) },
        { session: "00000000-0000-4000-8000-000000000016", agent: "claude", title: "How volatile is SPY lately?", at: at(86400) },
      ],
      [`agent/chats/${SWING}`]: [{ session: SWING_CHAT, agent: "claude", title: LEVELS, at: at(600) }],
    }; },
    book: PAPER,
    settings: { "taji.agent": "float", "taji.agent.adapter": "claude" },
    chats: { [DESK]: { session: AGENT_SESSION, frames: DAY_FRAMES }, [SWING]: { session: SWING_CHAT, frames: SWING_FRAMES } },
    ...more,
  };
};

SCENES.push(
  {
    ...twoDesks("The Swing desk shown: its own chat on the panel, the Day desk's left running in the kernel", {
      press: ["Swing desk"],
    }),
    id: "agent-desk-switch",
  },
  {
    ...twoDesks("Back on the Day desk: its chat whole again, the answer and its tool rows", {
      press: ["Swing desk", "Day desk"],
    }),
    id: "agent-desk-back",
  },
  {
    ...twoDesks("A history row renamed in place: its title field over the row, the old title selected", { press: [SWITCH, "Rename chat"] }),
    id: "agent-rename",
  },
  {
    ...twoDesks("Enter on a history row's unchanged title: the field closes and nothing is stored", { press: [SWITCH, "Rename chat"], key: "Enter" }),
    id: "agent-rename-unchanged",
  },
  {
    ...twoDesks("A history row renamed: its new title in the list, the kernel's over the agent's", {
      press: [SWITCH, "Rename chat"],
      enter: { selector: '[aria-label="Chat title"]', text: "Opening drive" },
      key: "Enter",
    }),
    id: "agent-renamed",
  },
  (() => {
    const scene = twoDesks("The history's search finding the renamed chat by the title it shows", {
      // The switcher shows the renamed title.
      press: ["Chat Opening drive"],
      enter: { selector: '[aria-label="Search chats"]', text: "drive" },
    });
    return {
      ...scene,
      id: "agent-renamed-search",
      get tree() {
        const tree = scene.tree;
        const [renamed, ...rest] = tree[`agent/chats/${DESK}`] as { title: string }[];
        return { ...tree, [`agent/chats/${DESK}`]: [{ ...renamed!, title: "Opening drive" }, ...rest] };
      },
    };
  })(),
  {
    ...twoDesks("Delete pressed on a history row: the ask, that it deletes the chat from Claude Code too, Delete and Cancel", { press: [SWITCH, "Delete chat"] }),
    id: "agent-delete",
  },
  {
    ...twoDesks("The open chat deleted: gone from the history, a new chat started on the desk", {
      press: [SWITCH, "Delete chat", "Delete"],
    }),
    id: "agent-deleted",
  },
  {
    ...twoDesks("A kept draft per desk: on the Swing desk the foot composer holds the Swing desk's text and its chip, not the Day desk's", {
      // The name button: a press of "Swing desk" finds the fold chevron first, which has the same name.
      click: { at: `[data-eid="side.desk.${SWING}.name"]` },
      settings: {
        "taji.agent": "",
        "taji.agent.adapter": "claude",
        [`taji.agent.draft.${DESK}`]: { text: "Does the opening range hold into the close?", chips: [] },
        [`taji.agent.draft.${SWING}`]: {
          text: "Where would you put the stop under this swing low?",
          chips: [{ uri: `taji://desk/${SWING}/pane/1`, path: `desk/${SWING}/pane/1`, name: "Chart · SPY", text: "Chart SPY 1D" }],
        },
      },
    }),
    id: "prompt-draft-desk",
  },
);

// Moving Up/Down (%) and Add condition
SCENES.push(
  ...(
    [
      ["alert-moving-pct", "Moving Up % picked: 1.00 % in 1 bar, the Interval row under it, Same as chart with 1 day quiet at its right, Trigger Once only, the message SPY, 1D Moving Up 1% in 1 bar", []],
      ["alert-moving-interval", "A move's Interval menu: Same as chart (1 day), then Minutes, Hours and Days, the chart's Days open", ["Interval"]],
      ["alert-moving-trigger", "A move's Trigger menu, each line whole: Once only picked, Once per bar and Once per bar close disabled with their reason, Once per minute", ["Trigger"]],
      ["alert-and", "Add condition pressed under a move: the Interval row under the move, then a second block, and, Price, Crossing at the spot, its remove inside the column; Add condition gone at two", ["Add condition"]],
    ] as [string, string, string[]][]
  ).map(([id, title, press]) => ({ id, title, url: "?view=desk", get tree() { return alertScene(); }, book: PAPER, press: ["Alert", "Condition", "Moving Up %", ...press] })),
);

// A past question edited and asked again on a fork of the chat; `@` puts one of the desk's things into a question.
const FORK = "00000000-0000-4000-8000-000000000013";
const said = (text: string) => chunk("agent_message_chunk", text);
const TWO_ASKED: [string, unknown][] = [
  ["prompt", { text: QUESTION.text }],
  said("**Trend: up.** Higher highs and higher lows since early September."),
  ["done", { stopReason: "end_turn" }],
  ["prompt", { text: "Where are SPY's key levels?" }],
  said("Support at 770.00, the 20-day average; resistance at 780.00, the swing high."),
  ["done", { stopReason: "end_turn" }],
];
const EDITED = "Where would a stop go under the trend?";
const asked2 = (title: string, more: Partial<Scene>): Scene => ({
  id: "",
  title,
  url: "?view=desk",
  get tree() { return { ...axisScene(TICKER), "agent/adapters": AGENTS }; },
  book: PAPER,
  settings: { "taji.agent": "float", "taji.agent.adapter": "claude" },
  chats: { [DESK]: { session: AGENT_SESSION, frames: TWO_ASKED } },
  ...more,
});
const MENTION = { selector: QUESTION.selector, text: "@" };
/** The second question's bubble: its Edit shows while the pointer is on it. */
const SECOND = '[data-role="user"]:has-text("key levels")';
SCENES.push(
  { ...asked2("A past question's Edit pressed: the question open in place over its bubble, Cancel and Send", { hover: SECOND, press: ["Edit"] }), id: "agent-edit" },
  {
    ...asked2("The edited question sent: the panel on the forked chat, the first question and its answer, then the edit and its new answer", {
      hover: SECOND,
      press: ["Edit"],
      enter: { selector: '[aria-label="Edit the question"]', text: EDITED },
      key: "Enter",
      answers: { "agent/edit": { status: 200, body: { session: FORK } } },
      chats: {
        [DESK]: { session: AGENT_SESSION, frames: TWO_ASKED },
        fork: { session: FORK, frames: [...TWO_ASKED.slice(0, 3), ["prompt", { text: EDITED }], said("Under 770.00, the 20-day average the trend has held all month."), ["done", { stopReason: "end_turn" }]] },
      },
    }),
    id: "agent-edit-sent",
  },
  {
    ...asked2("Edit while the agent answers: disabled, its reason in the tooltip", {
      chats: { [DESK]: { session: AGENT_SESSION, frames: [...TWO_ASKED.slice(0, 4), chunk("agent_thought_chunk", "Reading the levels.")] } },
      // The running turn's question, scrolled to the top: the pointer on its Edit.
      move: [1010, 129],
    }),
    id: "agent-edit-busy",
  },
  {
    ...asked2("An adapter other than the one Taji pins: Edit disabled, its reason in the tooltip", {
      answers: { "agent/start": { status: 200, body: { session: AGENT_SESSION, agent: "claude", edit: "Editing a question needs Claude Code's adapter 0.90.0, the one Taji pins; this one is 0.91.0." } } },
      move: [1010, 270],
    }),
    id: "agent-edit-unpinned",
  },
  { ...asked2("@ typed in the composer: the desk's chart, watchlist symbols to mention", { enter: MENTION }), id: "agent-mention" },
  lazy(
    {
      id: "agent-mention-sent",
      title: "SPY's chart picked from @, then a question sent: the chip above its bubble, the chart's view read into it",
      enter: { selector: QUESTION.selector, text: "@SPY" },
      after: undefined,
      key: ["Enter", "T", "r", "e", "n", "d", "?", "Enter"],
    },
    ["url", "tree", "book", "settings", "answers", "agent"],
    () => asking([said("SPY on 1D is in an uptrend over the chart's range."), ["done", { stopReason: "end_turn" }]]),
  ),
);

// The narrow widths.
const narrow = (width: number, title: string, more: Partial<Scene> = {}): Scene => ({ id: `narrow-${width}`, title, url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, width, ...more });
SCENES.push(
  narrow(1310, "1310: the chart head with every tool and its words, the top bar whole, the Trade group at its end"),
  narrow(1100, "1100: the tabs at their floor and the book chip's figures giving way under an ellipsis, the Trade group at the top bar's end"),
  narrow(1010, "1010: the top bar under 760px: the book chip its stage tag, nothing clipped"),
  narrow(900, "900: the date-range buttons one Date Range menu, the legend's OHLC cut short"),
  narrow(320, "320: the page at its narrowest, the book chip's stage tag covering the top bar's end, the bar clipped at the window's edge"),
  withBook({ ...narrow(780, "780, the book pane under the chart: the tabs that do not fit in its ⋯ pill", { tree: tradingScene(), settings: TRADING_OPEN }), id: "narrow-780-trading" }),
  // The top bar's fold (chip.css, hand.css, frame.css `@container bar`), Alpaca paper linked.
  { ...narrow(900, "900: the top bar folded, the book chip its stage tag, every tool in place; the chart head its icons"), id: "toolbar-fold-900" },
  { ...narrow(580, "580, the window's least: under the top bar's floor, the book chip's stage tag at its end over the tools it covers, its words hidden"), id: "toolbar-fold-580" },
  { ...narrow(580, "580, the window's least on live: the book chip's Live tag stays visible, its words hidden", { tree: deskScene("live", 0), book: undefined }), id: "toolbar-fold-580-live" },
  { ...narrow(1300, "1300: the top bar unfolded, the book chip's figures whole, nothing clipped"), id: "toolbar-fold-1300" },
);

// An alert on a drawing, opened from the drawing's bar: its name in the value row, its kind's conditions.
SCENES.push(
  ...(
    [
      ["alert-drawing-trend", "A trendline's bell: Create alert on AAPL with the chart's interval, Price, Crossing, the read-only Trendline field, Add condition, no Interval row, the message Crossing trendline", drawScene("trendline", (at) => ({ a: at(-120, 181.2), b: at(-30, 183.6), extend_left: false, extend_right: false }), "Support"), "Support", []],
      ["alert-drawing-trend-conditions", "A trendline's conditions: Crossing, Crossing Up, Crossing Down, Greater Than, Less Than, no Show more", drawScene("trendline", (at) => ({ a: at(-120, 181.2), b: at(-30, 183.6), extend_left: false, extend_right: false }), "Support"), "Support", ["Condition"]],
      ["alert-drawing-channel", "A parallel channel's conditions: Entering, Exiting, Inside and Outside Channel; the message names its bounds parallel channel", drawScene("drawing", (at) => ({ tool: "parallel_channel", points: [at(-130, 180.8), at(-30, 183.6), at(-80, 184.2)] }), "Climb"), "Climb", ["Condition"]],
      ["alert-drawing-rect", "A rectangle's conditions: Entering, Exiting, Inside and Outside rectangle, Greater Than, Less Than", drawScene("rectangle", (at) => ({ a: at(-70, 183.1), b: at(-40, 184.4) }), "Range"), "Range", ["Condition"]],
    ] as [string, string, Tree, string, string[]][]
  ).map(([id, title, tree, label, press]) => ({ id, title, url: "?view=desk", tree, book: PAPER, press: [label, "Add alert", ...press] })),
  {
    id: "alert-drawing-create",
    title: "A trendline's Create posts the drawing and the chart's interval in place of a price",
    url: "?view=desk",
    get tree() { return drawScene("trendline", (at) => ({ a: at(-120, 181.2), b: at(-30, 183.6), extend_left: false, extend_right: false }), "Support"); },
    book: PAPER,
    press: ["Support", "Add alert", "Create"],
  },
);

// The pre-market frame at a 1440 window with no panel open, so the plot is 1271px.
// SPY's weekday sessions to Oct 8 2026, seen at 04:15 ET on Oct 9 (pre-market).
const BLIND_NOW = Date.UTC(2026, 9, 9, 8, 15) / 1000;
function blindScene(start: number, end: number): Tree {
  const days: number[] = [];
  for (let t = Date.UTC(2026, 9, 8) / 1000; days.length < 280; t -= 86_400) if (![0, 6].includes(new Date(t * 1000).getUTCDay())) days.unshift(t);
  const close = (i: number) => 700 + 40 * (0.6 * Math.sin(i / 9) + 0.3 * Math.sin(i / 3.7) + 0.1 * Math.sin(i * 1.3));
  const on = (p: number) => Math.round(p * 100) / 100;
  const rows = days.map((t, i) => {
    const [o, c] = [on(close(i - 1)), on(close(i))];
    const reach = 3 + 3 * Math.abs(Math.sin(i * 0.9));
    return { t, o, h: on(Math.max(o, c) + reach), l: on(Math.min(o, c) - reach), c, v: 40_000_000 + ((i * 7919) % 30_000) * 1000 };
  });
  const tree = chartScene("SPY", "D", rows, EQUITY, []);
  const view = `desk/${DESK}/chart/1/view`;
  return { ...tree, [view]: { ...(tree[view] as object), visible_range: { start_utc: start, end_utc: end } } };
}
const blind = (id: string, title: string, tree: () => Tree, more: Partial<Scene> = {}): Scene => ({
  id,
  title,
  url: "?view=desk",
  get tree() {
    return tree();
  },
  book: PAPER,
  width: 1440,
  now: BLIND_NOW,
  ...more,
});
SCENES.push(
  // Mar 26 to Oct 8, ~135 bars at 9.3px; the axis labels months alone.
  blind("chart-axis-1d", "1D at the blind's ~135 bars: the time axis reads months alone", () => blindScene(1_774_483_200, 1_791_417_600)),
  // Three wheel ticks from it: Apr 14 to Oct 8 at 10px a bar, still months alone.
  blind("chart-axis-zoom", "1D zoomed by three wheel ticks: still months alone", () => blindScene(1_776_124_800, 1_791_417_600)),
  // Scrolled back so the last bar is off the plot: scroll to realtime only while the pointer is near it.
  blind("chart-jump-live-1d", "1D scrolled back, the pointer near the plot's foot: scroll to realtime shows", () => blindScene(1_767_225_600, 1_782_864_000), { move: [1290, 690] }),
  // The tooltip under the chart head's Indicators, its hotkey a chip.
  blind("chart-tip", "The chart head's Indicators hovered: the tooltip under it, not the native title", () => blindScene(1_774_483_200, 1_791_417_600), { hover: '[data-eid="w.1.indicators"]' }),
);

// Volume, and RSI 14 where named, on the pre-market frame.
function blindStudies(start: number, end: number, withRsi = false): Tree {
  const tree = boundScene((rows) => [volumeBound(rows)], blindScene(start, end));
  if (!withRsi) return tree;
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as { rows: Row[]; indicators: unknown[] };
  return {
    ...tree,
    [`${chart}/view`]: { ...(tree[`${chart}/view`] as object), panes: [STACK_MAIN, stackPane([RSI_ID])] },
    [`${chart}/series`]: { ...bars, indicators: [...bars.indicators, ...looked("rsi@1", { length: 14 }, [{ id: RSI_ID, name: "rsi", pane: "subplot", color: null, kind: "line", v: rsi(bars.rows, 14) }])] },
    [`${chart}/indicators/${RSI_ID}`]: {
      id: RSI_ID,
      node: `${chart}/indicators/${RSI_ID}`,
      definition: { id: indicator("rsi").id, params: { length: 14 }, source: "RSI", pane: "subplot" },
      series: [],
    },
  };
}
// The blind's frame ends Oct 8 while the bars run on: the last visible bar's close, volume and RSI in outlined tags.
const EDGE = [1_774_483_200, 1_790_294_400] as const;
SCENES.push(
  blind("chart-edge-tags", "The last bar off the right: the last visible bar's close, volume and RSI outlined", () => blindStudies(...EDGE, true), {}),
  // RSI's legend hovered on its 14: the Hide, Settings, Remove and More over the values, "Length" above, no crosshair.
  blind("chart-rsi-legend-hover", "RSI's legend hovered on its 14: its acts, the Length tooltip, no crosshair", () => blindStudies(...EDGE, true), { hover: '[data-eid="pane.legend.indicators"] .lg-in span' }),
  // The chart head's gear clicked: no ring on the ✕, the Timezone cut, the rail in Taji's own glyphs.
  blind("chart-settings-pointer", "Settings opened by pointer: no focus ring, the Timezone cut short, Taji's rail glyphs", () => blindStudies(...EDGE), { press: ["Settings"] }),
  // Five ← in a burst move two bars.
  blind("chart-arrow", "Five ← in a burst: two bars", () => blindStudies(1_774_483_200, 1_791_417_600), { click: { at: [692, 410] } }),
);

// The same frame at 04:15 ET with a pre-market trade 0.67
// over the last close, SPY's 772.46 over 771.79.
function blindPre(start: number, end: number, withRsi = false): Tree {
  const tree = blindStudies(start, end, withRsi);
  const close = (tree[`desk/${DESK}/chart/1/series`] as { rows: Row[] }).rows.at(-1)!.c;
  const [bid, price, ask] = [0.65, 0.67, 0.69].map((d) => (close + d).toFixed(2));
  const book = { bid: bid!, ask: ask!, bid_size: "300", ask_size: "200" };
  return { ...tree, "get/quotes?symbols=equity:SPY": quoteBody("SPY", "equity", { price: price!, size: "100" }, book, BLIND_NOW - 120) };
}
const BLIND_FRAME = [1_774_483_200, 1_791_417_600] as const;
SCENES.push(
  // Candles in the tokens on each backend (their pixels sampled); the close's dotted price line under the Pre line;
  // the axis fit with the 10% and 8% margins.
  blind("chart-candles", "Pre-market on WebGPU: candles in --up and --down, the close's dotted price line under Pre's", () => blindPre(...BLIND_FRAME)),
  blind("chart-candles-gl", "The same on WebGL 2: candles in --up and --down", () => blindPre(...BLIND_FRAME), { url: "?view=desk&gl=1" }),
  // The pointer over the plot: the axis + a grey square joined to the crosshair's price tag.
  blind("chart-plus", "The pointer over the plot: the axis + in a grey square joined to the crosshair's price tag", () => blindPre(...BLIND_FRAME), { move: [819, 376] }),
  // The last bar 9 bars off the right, the pointer mid-plot: no scroll to realtime.
  blind("chart-jump-mid", "The last bar off the right, the pointer mid-plot: no scroll to realtime", () => blindPre(...EDGE), { move: [692, 410] }),
  // RSI's pane hovered: its buttons, Maximize a square.
  blind("chart-maximize", "RSI's pane hovered: its buttons, Maximize a square open at its sides", () => blindPre(...EDGE, true), { move: [700, 700] }),
);

// The Notifications view's sound picks, schedule menu and Custom schedule,
// and a fire muted by its schedule in the log.
function notifyScene(): Tree {
  const tree = alertScene();
  const notify = { toast: true, sound: true, sound_secs: 5, schedule: { days: ["mo", "tu", "we", "th", "fr"], from: "09:00", to: "18:00" } };
  return { ...tree, [ALERTS]: (tree[ALERTS] as Watch[]).map((row) => (row.id === "al1" ? { ...row, notify } : row)) };
}
function mutedLog(): Tree {
  const tree = alertsPanel();
  const muted = { at_utc: NOW - 300, price: 452.1, read: false, muted: true };
  return { ...tree, [ALERTS]: (tree[ALERTS] as Watch[]).map((row) => (row.id === "ap09" ? { ...row, trigger: "every", fires: [muted], fired: muted } : row)) };
}
const editNotify = (id: string, title: string, press: string[]): Scene => ({ id, title, url: "?view=desk", get tree() { return notifyScene(); }, book: PAPER, dblclick: ACTIVE_LINE, press: ["Notifications", ...press] });
SCENES.push(
  editNotify("notify-sound", "An alert's Notifications with Play sound on: Taji chime and 5 seconds, a Mo-Fr 09:00–18:00 schedule", []),
  { id: "notify-schedules", title: "Notification schedule's menu: 24/7, Weekdays, Standard working hours with their days and hours, Custom schedule", url: "?view=desk", get tree() { return alertScene(); }, book: PAPER, press: ["Alert", "Notifications", "Notification schedule"] },
  editNotify("notify-custom", "Custom schedule: back and its title, the day chips Mo-Fr picked, from 09:00 to 18:00, Set schedule", ["Notification schedule", "Custom schedule"]),
  panelAt("notify-log-muted", "The Log: SPY's fire outside its schedule, muted by schedule", { tree: mutedLog(), press: ["Log"] }),
);

// Pointer and key states, each in its frame.
SCENES.push(
  // The pointer on the price axis: no crosshair tag and no +; the axis gear 15×13.
  blind("chart-axis-hover", "The pointer on the price axis: no crosshair tag, no +, the small axis gear, Go to's calendar and arrow", () => blindPre(...BLIND_FRAME), { move: [1399, 410] }),
  // The plot clicked, then five ←: the crosshair keeps the pointer's x, its date the bar now under it.
  blind("chart-arrow-cross", "The plot clicked, then five ←: the crosshair stays at the pointer, its date the bar under it", () => blindStudies(1_774_483_200, 1_791_417_600), {
    click: { at: [692, 410] },
    key: Array(5).fill("ArrowLeft"),
  }),
);

// Indicator conditions. The SPY pane's Volume, RSI 14 and MACD 12 26 9, each binding
// naming its series as the kernel's row does, and a dataset column the dialog offers disabled in the kernel's words.
const BREADTH_ID = "0199a1b2-0000-7000-8000-0000000005a9";
function indicatorAlertScene(): Tree {
  const tree = { ...macdScene(), [ALERTS]: [] };
  const chart = `desk/${DESK}/chart/1`;
  const named: Record<string, string[]> = { Volume: ["volume"], RSI: ["rsi"], MACD: ["macd", "signal", "hist"] };
  const rows = Object.fromEntries(
    Object.entries(tree)
      .filter(([key]) => key.startsWith(`${chart}/indicators/`))
      .map(([key, row]) => {
        const one = row as { definition: { source: string } };
        return [key, { ...one, series: named[one.definition.source] ?? [] }];
      }),
  );
  const breadth = {
    id: BREADTH_ID,
    node: `${chart}/indicators/${BREADTH_ID}`,
    definition: { id: "series:breadth", params: { dataset: "series:breadth", column: "adv" }, source: "series:breadth", pane: "overlay" },
    series: ["adv"],
  };
  // The kernel names a values entry by its series: RSI's is `rsi`.
  const bars = tree[`${chart}/series`] as { indicators: { id: string; name: string }[] };
  const kernels = { ...bars, indicators: bars.indicators.map((one) => (one.id === RSI_ID ? { ...one, name: "rsi" } : one)) };
  return { ...tree, ...rows, [`${chart}/series`]: kernels, [`${chart}/indicators/${BREADTH_ID}`]: breadth };
}
const RSI_TITLE = "RSI (14, close)";
const MACD_TITLE = "MACD (close, 12, 26, 9)";
const indicatorAlert = (id: string, title: string, press: string[], more: Partial<Scene> = {}): Scene => ({
  id,
  title,
  url: "?view=desk",
  get tree() { return indicatorAlertScene(); },
  book: PAPER,
  press: ["Alert", ...press],
  ...more,
});
SCENES.push(
  indicatorAlert("alert-ind-source", "Create alert's Source menu: Price, then the chart's Vol, RSI (14, close) and MACD (close, 12, 26, 9); the dataset column disabled, why under it", ["Source"]),
  indicatorAlert("alert-ind-plot", "MACD picked as the Source: its plot select under it, open on MACD, Signal and Histogram; the Interval row Same as chart (1D)", ["Source", MACD_TITLE, "Plot"]),
  indicatorAlert("alert-ind-kind", "RSI as the Source: the value kind menu, Value, Price and each chart indicator", ["Source", RSI_TITLE, "Value kind"]),
  indicatorAlert("alert-ind-bound", "Price against MACD: the value kind MACD (close, 12, 26, 9), its plot select in the value's place, the Interval row; the message SPY, 1D Crossing MACD (close, 12, 26, 9)", ["Value kind", MACD_TITLE]),
  indicatorAlert("alert-ind-created", "RSI Greater Than created: the post names the plot, its legend's words and the chart's interval", ["Source", RSI_TITLE, "Condition", "Greater Than"], {
    after: ["Create"],
  }),
);

// A level against RSI draws in RSI's strip, on its axis, pending and placed.
const PLOT_PENDING = '[data-eid="pane.alert.pending"] .notch';
const PLOT_PLACED = '[data-eid="pane.alert"] .notch';
const RSI_PLOT = { name: "rsi@1", params: { length: 14 }, plot: "rsi", title: RSI_TITLE };
/** `indicatorAlertScene` with one active alert, RSI (14) Greater Than 70. */
function plotAlertScene(): Tree {
  const of = { indicator: RSI_PLOT };
  return { ...indicatorAlertScene(), [ALERTS]: [alertRow("al1", "SPY", "above", 70, { of, interval: "D", message: defaultMessage("SPY", "above", 70, null, { of, interval: "D" }) })] };
}
// A Value typed first: at RSI's last value the line's notch is under RSI's own axis tag. Wider, the centred dialog clears
// the notch.
const plotPending: Partial<Scene> = { width: 1600, enter: { selector: '[data-eid="alert.price"]', text: "65.00" }, drag: [PLOT_PENDING, [0, -15]], drop: true };
SCENES.push(
  indicatorAlert("alert-plot-pending", "RSI as the Source, 65 typed: its pending line in RSI's strip, dragged up and released; the Value field holds the dragged value, the dialog still open", ["Source", RSI_TITLE], plotPending),
  indicatorAlert("alert-plot-pending-created", "The RSI pending line dragged, then Create: one watches/add with the dragged value against RSI, no edit", ["Source", RSI_TITLE], {
    ...plotPending,
  }),
  { id: "alert-plot-placed", title: "RSI Greater Than 70 placed: its line in RSI's strip at 70, hovered: the tag 70.00 on the strip's axis, its tooltip", url: "?view=desk", get tree() { return plotAlertScene(); }, book: PAPER, hover: PLOT_PLACED },
  {
    id: "alert-plot-placed-dragged",
    title: "The placed RSI line dragged down and released: one watches/edit of its price",
    url: "?view=desk",
    get tree() { return plotAlertScene(); },
    book: PAPER,
    drag: [PLOT_PLACED, [0, 30]],
    drop: true,
  },
);

// The axis + tag and what its order paths stage read one price (the staged `price` is the tag's).
SCENES.push({
  id: "chart-axis-plus-key-refit",
  title: "Chart: the pointer resting on the axis +, a live bar's high refits the price scale under it, then ⌥⇧B: the buy limit staged at the price the + tag reads",
  url: "?view=desk",
  get tree() { return deskScene("paper", 0); },
  seat: true,
  book: PAPER,
});

// The 1280 window; shot on Linux, so every
// shortcut reads in words.
const wideScene = (id: string, title: string, tree: () => Tree, more: Partial<Scene> = {}): Scene => blind(id, title, tree, { width: 1280, ...more });
SCENES.push(
  // Right-click low on the plot: the menu's foot on the window's, keys in words.
  wideScene("chart-plot-menu-low", "The plot right-clicked low: its foot on the window's, Ctrl + V and Alt + Shift + B in words, Chart template ›", () => blindStudies(...BLIND_FRAME), {
    click: { at: [700, 420], button: "right" },
  }),
  wideScene("chart-tip-keys", "The chart head's Alert hovered: its tooltip's key chips Alt and A", () => blindStudies(...BLIND_FRAME), { hover: '[data-eid="w.1.alert"]' }),
  // At rest, no pointer on the axis: USD at the price axis's top.
  wideScene("chart-unit-rest", "At rest: no currency label at the price axis's top (the default shows it on the axis's hover)", () => blindPre(...BLIND_FRAME), {}),
  // The plot dragged 200 px left past the last bar: the time axis labels the empty space (Nov) on weekdays.
  wideScene("chart-pan-future", "The plot dragged 200 px left: the time axis runs on past the last bar, Nov in the empty space", () => blindStudies(...BLIND_FRAME), {
    drag: [
      [692, 410],
      [492, 410],
    ],
  }),
);

// Tags at the axis's top draw over the currency label. Price over RSI, the last bar closing at the window's
// high and a SPY limit 3% of the range above it; the axis dragged up lifts both under the label's band.
function topTagsScene(): Tree {
  const tree = blindStudies(...BLIND_FRAME, true);
  const at = `desk/${DESK}/chart/1/series`;
  const bars = tree[at] as { rows: Row[] };
  const rows = bars.rows.slice();
  const [high, low] = [Math.max(...rows.map((r) => r.h)), Math.min(...rows.map((r) => r.l))];
  const top = Math.round((high + 2) * 100) / 100;
  rows[rows.length - 1] = { ...rows.at(-1)!, h: top, c: top };
  const limit = (top + (high - low) * 0.03).toFixed(2);
  const order = {
    intent_id: "0199a1b2-0000-7000-8000-0000000007a1",
    at_utc: BLIND_NOW - 600,
    intent: { kind: { Order: { instrument: { Equity: { symbol: "SPY" } }, side: "Sell", qty: "5", entry: { Limit: limit }, tif: "Gtc" } } },
    state: "Acked",
    line_state: "WORKING",
    filled_qty: "0",
    limit_now: limit,
    stop_now: null,
    price_now: limit,
    resting_qty: "5",
    held: null,
    answer: null,
    why: null,
    account: PAPER,
    live: false,
    route_why: null,
  };
  return { ...tree, [at]: { ...bars, rows }, [`trading/${PAPER}/orders`]: [order] };
}
/** The default list with ETH/USD in AAPL's row, the longest name a row menu carries. */
function longRowTree(): Tree {
  const list = defaultList();
  const rows = list.rows.slice() as { symbol?: string }[];
  const [at, eth] = [rows.findIndex((row) => row.symbol === "AAPL"), rows.findIndex((row) => row.symbol === "ETH/USD")];
  [rows[at], rows[eth]] = [rows[eth]!, rows[at]!];
  return { ...axisScene(TICKER), [`desk/${DESK}/watchlist`]: { ...list, rows } };
}
SCENES.push(
  { id: "chart-wl-rowmenu-long", title: "ETH/USD's row right-clicked: Flag/Unflag ETH/USD and its key whole inside the menu", url: "?view=desk", get tree() { return besideChart(longRowTree(), ["watchlist"]); }, book: PAPER, click: { at: WL_ROW("crypto:ETH/USD"), button: "right" } },
  wideScene("chart-top-tags", "The price axis dragged up: the last price and a sell limit above it at the axis's top, both tags over the currency label", () => topTagsScene(), {
    drag: [
      [1240, 330],
      [1240, 312],
    ],
  }),
  wideScene("chart-top-cross", "The crosshair at the plot's top: its price tag over the currency label", () => blindStudies(...BLIND_FRAME, true), { move: [500, 92] }),
);

// The Alerts list's and log's types, Current time interval and Download log as CSV. An RSI alert on the chart's 1D is the one Technicals.
const RSI_ALERT = { indicator: { name: "rsi", params: { length: 14 }, plot: "rsi", title: "RSI (14, close)" } };
function typedPanel(rsiFired: boolean): Tree {
  const tree = alertsPanel();
  const rows = tree[ALERTS] as Watch[];
  const fires = rsiFired ? [{ at_utc: NOW - 900, price: 71.2, read: false }] : [];
  const rsi = alertRow("ap11", "SPY", "above", 70, { of: RSI_ALERT, interval: "D", added_utc: NOW - 5 * 86_400, fires, message: "RSI (14, close) Greater Than 70.00 on SPY, 1D" });
  return { ...tree, [ALERTS]: [...rows, rsi] };
}
const typedAt = (id: string, title: string, more: Partial<Scene> = {}): Scene => panelAt(id, title, { tree: typedPanel(true), ...more });
const logPicks = (log: Record<string, unknown>, list: Record<string, unknown> = {}) => ({ "taji.alerts": { ...list, log } });
SCENES.push(
  typedAt("alertspanel-more-types", "More's menu: Filter alerts with Current time interval, Show alerts by type Price 10, Technicals 1, Watchlist disabled", { press: ["More"] }),
  typedAt("alertspanel-interval", "Current time interval on: only the RSI alert on the chart's 1D; the price alerts have no interval", { settings: logPicks({}, { interval: true }) }),
  typedAt("alertspanel-options-full", "The Log's Options: Download log as CSV, Filter events with Current time interval, Show events by type, Customize list", { press: ["Log", "Options"] }),
  panelAt("alertspanel-log-type-empty", "Technicals ticked with no technical fire: the No technical alerts triggered, Show me; 1 beside Options", {
    tree: typedPanel(false),
    settings: logPicks({ types: { technicals: true } }),
    press: ["Log"],
  }),
);

// At a 1280 window: ADJ live on Alpaca's
// bars, the tooltip's key chip, no crosshair tag once the pointer meets the axis, Settings' ✕, RSI's ticks.
function adjOn(): Tree {
  const tree = blindStudies(...BLIND_FRAME);
  const view = `desk/${DESK}/chart/1/view`;
  return { ...tree, [view]: { ...(tree[view] as object), adjust_dividends: true } };
}
SCENES.push(
  wideScene("chart-adj-off", "ADJ live on Alpaca's bars, off: the bottom bar's ADJ at full ink, unpressed", () => blindStudies(...BLIND_FRAME), {}),
  wideScene("chart-adj-on", "ADJ clicked: set_view adjust_dividends posted, the button pressed", () => blindStudies(...BLIND_FRAME), {
    press: ["Adjust data for dividends"],
  }),
  wideScene("chart-dividends", "Settings › Symbol with ADJ on: Adjust data for dividends live and ticked, its ? saying whose adjustment", () => adjOn(), { press: ["Settings"] }),
  wideScene("chart-tip-key", "The chart head's Indicators hovered: its key / in a filled chip after a rule", () => blindStudies(...BLIND_FRAME), { hover: '[data-eid="w.1.indicators"]' }),
  wideScene("chart-axis-jump", "The pointer straight from the plot onto the price axis on its row: no crosshair tag, no +; A and L at the foot", () => blindStudies(...BLIND_FRAME), {
    move: [1240, 300],
  }),
  wideScene("chart-rsi-ticks", "RSI 14 in its pane: its 30 and 70 inside the fit under the price axis's margins", () => blindStudies(...BLIND_FRAME, true)),
);

// A saved chart template, as Save keeps it, at a 1280x676 window.
const HOLLOW = { name: "Hollow", view: { style: "hollow_candles", box: null, axis: "right", settings: { background: "#131722", grid_v_style: "solid" } } };
const CHART_TEMPLATES = "taji.chart.templates";
const shortScene = (id: string, title: string, tree: () => Tree, more: Partial<Scene> = {}): Scene => wideScene(id, title, tree, { height: 676, ...more });
SCENES.push(
  shortScene("chart-bottom", "The bottom bar's range tabs, each its words and 6px a side; the drawing strip under the legend", () => blindStudies(...BLIND_FRAME), {}),
  shortScene("chart-pane-main", "Price over RSI, the price pane hovered: its buttons Move pane down and Maximize, no Collapse", () => blindStudies(...BLIND_FRAME, true), { move: [700, 200] }),
  shortScene("chart-template-menu", "The plot menu's Chart template › open: Save as… over the saved Hollow; Add order's plus at its lower right", () => blindStudies(...BLIND_FRAME), {
    settings: { [CHART_TEMPLATES]: [HOLLOW] },
    // The pointer rests on the Chart template row, which keeps its submenu open.
    move: [1000, 564],
    click: { at: [850, 300], button: "right" },
    after: ["Chart template"],
  }),
  shortScene("chart-template-save", "Save as… named and saved: the pane's view kept beside Hollow", () => blindStudies(...BLIND_FRAME), {
    settings: { [CHART_TEMPLATES]: [HOLLOW] },
    click: { at: [700, 300], button: "right" },
    after: ["Chart template", "Save as…"],
    key: "Enter",
  }),
  shortScene("chart-template-apply", "Hollow picked: its view posted in one set_view", () => blindStudies(...BLIND_FRAME), {
    settings: { [CHART_TEMPLATES]: [HOLLOW] },
    click: { at: [700, 300], button: "right" },
    after: ["Chart template", "Hollow"],
  }),
  shortScene("chart-template-refused", "Hollow picked, the kernel refusing: its line under the plot, not swallowed", () => blindStudies(...BLIND_FRAME), {
    settings: { [CHART_TEMPLATES]: [HOLLOW] },
    answers: { [`desk/${DESK}/chart/1/set_view`]: { status: 400, body: { error: "bad_ask", reason: "unknown style hollow" } } },
    click: { at: [700, 300], button: "right" },
    after: ["Chart template", "Hollow"],
  }),
  shortScene("chart-template-delete", "Hollow's trash: the templates kept empty", () => blindStudies(...BLIND_FRAME), {
    settings: { [CHART_TEMPLATES]: [HOLLOW] },
    click: { at: [700, 300], button: "right" },
    after: ["Chart template", "Remove template Hollow"],
  }),
  shortScene("chart-settings-short", "Chart Settings at 676 tall: centred in the window", () => blindStudies(...BLIND_FRAME), { press: ["Settings"] }),
);

// The legend surface: the title row's words, flag and end, Last day change values, the chain-link key, a compared row and
// Symbol info, as the legend surface's states, and their acts.
/** The legend surface's tree with `settings` over its view, Symbol sync on, or QQQ compared. */
function legendTree(o: { settings?: object; sync?: true; compare?: true } = {}): Tree {
  const tree = { ...paneScene([STACK_MAIN, stackPane([RSI_ID])]), ...SPY_QUOTE };
  const chart = `desk/${DESK}/chart/1`;
  const view = tree[`${chart}/view`] as { settings?: object; timeframe: string; symbol: string };
  const rows = (tree[`${chart}/series`] as { rows: Row[] }).rows;
  const layout = tree[`desk/${DESK}/layout`] as LayoutNode;
  // The kernel's day for the pane's symbol, Last day change values' figures: the last close on the one before.
  const [prev, last] = [rows.at(-2)!.c, rows.at(-1)!.c];
  const day = { symbol: view.symbol, last: String(last), as_of: rows.at(-1)!.t, prev_close: String(prev), change: (last - prev).toFixed(2), change_pct: (((last - prev) / prev) * 100).toFixed(4), session: "regular", session_change: null, session_change_pct: null, next: null };
  return {
    ...tree,
    ...((o.settings as { day_change?: boolean } | undefined)?.day_change && { [`quotes/${view.symbol}`]: day }),
    [`${chart}/view`]: { ...view, settings: { ...view.settings, ...o.settings }, ...(o.compare && { compare: ["QQQ"] }) },
    ...(o.sync && { [`desk/${DESK}/layout`]: { ...layout, sync: { ...layout.sync, symbol: true } } }),
    ...(o.compare && { [barsPath("equity:QQQ", view.timeframe, rows[0]!.t, rows.at(-1)!.t)]: compareSeries(rows, "QQQ", 480, 9) }),
  };
}
const TITLE = '[data-eid="pane.legend.identity"]';
SCENES.push(
  ...(
    [
      ["spy-legend-title", "The legend surface with its symbol word hovered: the titles a card, its box lit, the flag and ⋯ after them", legendTree(), { hover: '[data-eid="pane.legend.symbol"]' }],
      ["spy-legend-interval", "The legend surface with its interval word hovered: its box lit", legendTree(), { hover: '[data-eid="pane.legend.interval"]' }],
      ["spy-legend-day", "The legend surface with Status line › Last day change values on: the day's change after the bar's", legendTree({ settings: { day_change: true } }), {}],
      ["spy-legend-sync", "The legend surface with Symbol sync on, its title row hovered: flag, chain-link key, ⋯", legendTree({ sync: true }), { hover: TITLE }],
      ["spy-legend-sync-menu", "The legend surface's chain-link key pressed: Chart syncing, its help and five groups", legendTree({ sync: true }), { hover: TITLE, press: ["Symbol/interval chart syncing"] }],
      ["spy-legend-compare", "The legend surface with QQQ compared: its row's logo, ticker and change in its line's colour", legendTree({ compare: true }), {}],
      ["spy-legend-compare-hover", "The legend surface's QQQ row hovered: its titles a card, Hide and Remove in its change's place", legendTree({ compare: true }), { hover: '[data-eid="pane.compare.row"] .lg-t' }],
      ["spy-legend-info", "The legend surface's ⋯ › Symbol info… on SPY: CUSIP after ISIN, the fund's Home page", legendTree(), { hover: TITLE, press: ["More for SPY", "Symbol info…"], unread: UNSERVED }],
      ["spy-legend-tfbox", "The legend surface's interval word clicked: the Change interval box, the interval selected", legendTree(), { press: ["Change interval, 1D"] }],
      ["spy-legend-search", "The legend surface's symbol word clicked: the symbol search", legendTree(), { press: ["Change symbol, SPY"] }],
      [
        "legend-flag-unlisted",
        "SPY on no list: the title row's flag disabled, hovered for why; nothing posted",
        { ...legendTree(), [`desk/${DESK}/watchlist`]: { ...watchlist, rows: [] } },
        { hover: TITLE, move: [587, 98] },
      ],
      [
        "legend-compare-hide",
        "QQQ's row hovered and its Hide pressed: its line undrawn, its row dimmed, Show in its place",
        legendTree({ compare: true }),
        { hover: '[data-eid="pane.compare.row"] .lg-t', press: ["Hide QQQ"] },
      ],
    ] as [string, string, Tree, Partial<Scene>][]
  ).map(([id, title, tree, more]) => ({ id, title, url: "?view=desk", tree, book: PAPER, ...more })),
  {
    id: "legend-title-interval-other",
    title: "Two charts, each showing its interval: the right one's head interval pressed opens its interval menu on its own 1 day",
    url: "?view=desk",
    get tree() { return { ...syncScene(), "get/search?search=AA": SEARCH_AA }; },
    book: PAPER,
    focus: true,
    press: ["Change interval, D"],
  },
  {
    id: "legend-title-symbol-other",
    title: "Two charts: the right one's symbol word clicked focuses it, then the symbol search opens for it",
    url: "?view=desk",
    get tree() { return syncScene(); },
    book: PAPER,
    focus: true,
    // Its symbol word: both charts read AAPL, so it is found by where it sits.
    click: { at: [826, 102] },
  },
  {
    id: "legend-title-refused",
    title: "Two charts, focus_pane refused 300 ms late: the right chart's head interval pressed opens its interval menu on the optimistic focus; the refusal puts the focus back on the left chart, the menu staying open",
    url: "?view=desk",
    get tree() { return syncScene(); },
    book: PAPER,
    answers: { [`desk/${DESK}/layout/focus_pane`]: { status: 409, body: { error: "declined", reason: "no pane 2" }, after: 300 } },
    press: ["Change interval, D"],
  },
  {
    id: "legend-flag",
    title: "Two charts, AAPL listed: the focused chart's flag pressed flags AAPL red through the watchlist's act",
    url: "?view=desk",
    get tree() { return syncScene(); },
    book: PAPER,
    lists: true,
    press: ["Flag AAPL"],
  },
);

// The list's ends wrap and Delete keeps the list focused, the favourites strip and the dialog's
// star, the dialog, Vol and Ext on, a favourite.
const FAVORITES = "taji.watchlist.favorites";
/** The list the dialog showed: one created list, shown, and one symbol flagged red. */
function oneListTree(): Tree {
  const tree = flaggedTree();
  const list = tree[`desk/${DESK}/watchlist`] as object;
  return { ...tree, [`desk/${DESK}/watchlist`]: { ...list, lists: [{ name: "Watchlist", symbols: 14 }], flags: { TSLA: "red" } } };
}
SCENES.push(
  {
    id: "watchlist-wrap",
    title: "$SPX, the first row, clicked, then ↑: ETH/USD, the last, picked and charted",
    url: "?view=desk",
    get tree() { return besideChart(axisScene(TICKER), ["watchlist"]); },
    book: PAPER,
    click: { at: WL_ROW("index:$SPX") },
    key: "ArrowUp",
  },
  {
    id: "watchlist-delete",
    title: "$SPX clicked, Delete: removed at once, no row selected, the list keeps focus; ↓ picks the first row, $NDX",
    url: "?view=desk",
    // Without SPY: the kernel charts a picked row, so the chart then holds the removed $SPX, no listed row (the mock keeps SPY).
    get tree() { return besideChart({ ...axisScene(TICKER), [`desk/${DESK}/watchlist`]: { ...defaultList(), rows: defaultList().rows.filter((row) => row.symbol !== "SPY") } }, ["watchlist"]); },
    lists: true,
    book: PAPER,
    click: { at: WL_ROW("index:$SPX") },
    key: ["Delete", "ArrowDown"],
  },
  {
    id: "watchlist-favorites",
    title: "Watchlist and Ready starred: the strip under the title, Watchlist's disc lit",
    url: "?view=desk",
    get tree() { return besideChart(flaggedTree(), ["watchlist"]); },
    book: PAPER,
    settings: { [FAVORITES]: { [DESK]: ["Watchlist", "Ready"] } },
  },
  {
    id: "watchlist-favorite-pick",
    title: "Ready's disc in the strip clicked: Ready picked",
    url: "?view=desk",
    get tree() { return besideChart(flaggedTree(), ["watchlist"]); },
    book: PAPER,
    settings: { [FAVORITES]: { [DESK]: ["Watchlist", "Ready"] } },
    press: ["Ready"],
  },
  {
    id: "watchlist-favorite-star",
    title: "The Watchlists dialog's star on Ready: kept as a favourite, the star filled",
    url: "?view=desk",
    get tree() { return besideChart(flaggedTree(), ["watchlist"]); },
    book: PAPER,
    press: ["Watchlists", "Open list…"],
    after: ["Add Ready to favorites"],
  },
  {
    id: "spy-watchlist-dialog",
    title: "⇧W on the list: the Watchlists dialog over one created list, shown, and the Red list",
    url: "?view=desk",
    get tree() { return besideChart(oneListTree(), ["watchlist"]); },
    book: PAPER,
    click: { at: WL_ROW("index:$SPX") },
    key: "Shift+W",
  },
  {
    id: "spy-watchlist-favorite",
    title: "The list starred: its disc lit in the strip under the title",
    url: "?view=desk",
    get tree() { return besideChart(oneListTree(), ["watchlist"]); },
    book: PAPER,
    settings: { [FAVORITES]: { [DESK]: ["Watchlist"] } },
  },
  {
    id: "spy-watchlist-columns",
    title: "Volume and Extended hours on: the heads Symbol, Last, Chg, Chg%, Vol, Ext",
    url: "?view=desk",
    get tree() { return besideChart({ ...axisScene(TICKER), [`desk/${DESK}/watchlist`]: { ...defaultList(), columns: ["last", "change", "change_pct", "volume", "ext"] } }, ["watchlist"]); },
    book: PAPER,
  },
);

// The top bar's and the chart head's hover and pressed boxes (the frame surface's `hover-*` and `press-*`,
// a press held where its button is in the SPY layout).
// The interval has no pressed state: its menu opens on the press, over it.
const TB_AT = { symbol: ["toolbar.symbol", [362, 27]], interval: ["w.1.interval", null], indicators: ["w.1.indicators", [579, 68]], quick: ["toolbar.quick", [812, 27]] } as const;
SCENES.push(
  ...Object.entries(TB_AT).flatMap(([name, [eid, at]]): Scene[] => [
    { id: `spy-hover-${name}`, title: `The SPY layout, the ${eid.startsWith("w.") ? "chart head" : "top bar"}'s ${name} hovered`, url: "?view=desk", get tree() { return axisScene(TICKER); }, book: PAPER, hover: `[data-eid="${eid}"]` },
    ...(at ? [{ id: `spy-press-${name}`, title: `The SPY layout, the ${eid.startsWith("w.") ? "chart head" : "top bar"}'s ${name} held down`, url: "?view=desk", get tree() { return axisScene(TICKER); }, book: PAPER, drag: [[...at], [...at]] } as Scene] : []),
  ]),
);

// The chart canvas, axes and pane leftovers.
/** The blind's SPY over RSI on a red-to-blue gradient ground. */
function gradientStudies(): Tree {
  const tree = blindStudies(...BLIND_FRAME, true);
  const view = `desk/${DESK}/chart/1/view`;
  const was = tree[view] as { settings?: object };
  return { ...tree, [view]: { ...was, settings: { ...was.settings, background_type: "gradient", background_top: "#ff0000", background: "#0000ff" } } };
}
/** The blind's SPY on hollow candles, its last bar opening 3 over the close before and closing 1 over it. */
function hollowLast(): Tree {
  const tree = blindStudies(...BLIND_FRAME);
  const at = `desk/${DESK}/chart/1/series`;
  const bars = tree[at] as { rows: Row[] };
  const rows = bars.rows.slice();
  const before = rows.at(-2)!.c;
  rows[rows.length - 1] = { ...rows.at(-1)!, o: before + 3, h: before + 4, l: before - 1, c: before + 1 };
  const view = `desk/${DESK}/chart/1/view`;
  return { ...tree, [at]: { ...bars, rows }, [view]: { ...(tree[view] as object), style: "hollow_candles" } };
}
/** The MACD stack in the Columns style. */
function columnsMacd(): Tree {
  const tree = macdScene();
  const view = `desk/${DESK}/chart/1/view`;
  return { ...tree, [view]: { ...(tree[view] as object), style: "columns" } };
}
/** The kernel's equity sessions from 1 Oct to 31 Dec '26, Thanksgiving (26 Nov) and Christmas (25 Dec) closed. */
function fallCalendar() {
  const sessions = [];
  for (let t = Date.UTC(2026, 9, 1); t <= Date.UTC(2026, 11, 31); t += 86_400_000) {
    const date = new Date(t).toISOString().slice(0, 10);
    if ([0, 6].includes(new Date(t).getUTCDay()) || date === "2026-11-26" || date === "2026-12-25") continue;
    sessions.push({ date, open_utc: t / 1000 + 48_600, close_utc: t / 1000 + 72_000, ext_open_utc: t / 1000 + 28_800, ext_close_utc: t / 1000 + 86_400, early: false });
  }
  return { calendar: "us-equities", sessions };
}
SCENES.push(
  // The pointer from the plot onto the +, into the seam at its right edge (the plot's, hit as neither), on to the tag, back
  // to the +; the buy limit staged reads the tag's price.
  {
    id: "cp-axis-seam",
    title: "Chart: the pointer through the seam between the axis + and its tag: the tag stays, the + menu's buy limit stages at the tag's price",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    seat: true,
    book: PAPER,
  },
  // The plot dragged 600 px left: Nov and Dec 20 sessions apart, Thanksgiving skipped as the 1D future.
  wideScene("cp-future-1d", "The plot dragged 600 px left: the time axis past the last bar on the calendar's sessions, Thanksgiving and Christmas skipped", () => ({ ...blindStudies(...BLIND_FRAME), "calendar/equity": fallCalendar() }), {
    drag: [
      [1100, 410],
      [500, 410],
    ],
  }),
  {
    id: "cp-future-5m",
    title: "AAPL 5m dragged 500 px left: the time axis runs on through the session's hours past the last bar, then the next day's",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    drag: [
      [1000, 300],
      [500, 300],
    ],
  },
  // Every High, Low and name tag 17 px, a name's top its tag's.
  { id: "cp-tags", title: "Chart: AAPL 5m, the High and Low tags and the symbol's name tag beside the last, each 17 px", url: "?view=desk", get tree() { return withHilo(levelsScene()); }, book: PAPER },
  // A red-to-blue gradient over price and RSI, the price axis hovered: its A and L on the colour under them.
  wideScene("cp-gradient-foot", "A red-to-blue gradient ground over price and RSI, the price axis hovered: the A and L on the gradient's colour at their place, no box", () => gradientStudies(), { hover: '[data-eid="pane.axis"]' }),
  // The last bar closes under its open and over the close before it: on hollow candles its tag and its volume's
  // are up, as its candle and column.
  wideScene("cp-hollow-last", "Hollow candles, the last bar closing under its open but over the day before: its price and volume tags up, as its candle and column", () => hollowLast(), {}),
  { id: "cp-columns-macd", title: "Columns over Volume, RSI and MACD panes: columns and each histogram tile their slot less the gap", url: "?view=desk", get tree() { return columnsMacd(); }, book: PAPER },
  // ⌥⇧E on a 1D chart, where no session switch applies: the pane says why.
  wideScene("cp-session-key", "⌥⇧E on SPY 1D: the pane gives the session pick's reason, only an intraday chart on live bars has a session to pick", () => blindStudies(...BLIND_FRAME), { click: { at: [600, 400] }, key: "Alt+Shift+KeyE" }),
  // The pointer leaves the RSI pane: its buttons fade out over 0.4 s; then Maximize: Restore, Maximize's glyph inverted.
  { id: "cp-pane-fade", title: "RSI's pane maximized: Move pane up and Restore pane, Restore the Maximize glyph inverted", url: "?view=desk", get tree() { return macdScene(); }, book: PAPER, move: [400, 560] },
  // The price axis right-clicked 130 px over the window's foot, then the time axis: each menu shifted up onto the foot.
  wideScene("cp-axis-menus", "The time axis right-clicked low: its menu shifted up, its foot on the window's, as the price axis's", () => blindStudies(...BLIND_FRAME), { click: { at: [1200, 775], button: "right" } }),
  // The Chart template submenu right of its row, flush, its top on the row; Delete on Hollow drops it, the menu open.
  shortScene("cp-template-keys", "Chart template › on Hollow, Delete pressed: Hollow dropped, the submenu still open on Save as…", () => blindStudies(...BLIND_FRAME), {
    settings: { [CHART_TEMPLATES]: [HOLLOW] },
    click: { at: [700, 300], button: "right" },
    after: ["Chart template"],
  }),
  // The indicator removed while the plot menu is open: Remove 1 indicator stays, disabled, and no row moves.
  shortScene("cp-menu-steady", "The plot menu open while its one indicator is removed: every row where it opened, Remove indicators kept, disabled", () => blindStudies(...BLIND_FRAME), {
    binds: {},
    click: { at: [700, 300], button: "right" },
  }),
  // At rest no USD; the axis hovered shows it, opaque over the labels under it, which stay drawn.
  wideScene("cp-unit-hover", "The price axis hovered: USD at its top over the 750.00 label under it, A and L at its foot", () => blindPre(...BLIND_FRAME), { hover: '[data-eid="pane.axis"]' }),
);

// The trading panes and the order leftovers.
/** The bottom bar with ADJ pressed on `source`'s bars. */
function adjPressed(source: string): Tree {
  const tree = bottomScene(source);
  const view = `desk/${DESK}/chart/1/view`;
  return { ...tree, [view]: { ...(tree[view] as object), adjust_dividends: true } };
}
SCENES.push(
  withBook({ id: "s-bottom-analytics-empty", title: "Analytics over an empty book, maximized: the four stats —, Performance, Not enough data to show", url: "?view=desk", get tree() { return emptyTradingScene(); }, book: PAPER, settings: tradingOpen("analytics") }),
  withBook({ id: "s-bottom-balance-empty", title: "Balance history over an empty book, maximized: its column heads over There is no trading data here yet", url: "?view=desk", get tree() { return emptyTradingScene(); }, book: PAPER, settings: tradingOpen("balance") }),
  {
    id: "s-bottom-exit-menu",
    title: "The ticket's take profit unit opened: Ticks, % price, Reward USD, Reward % balance, Ticks picked",
    url: "?view=desk",
    get tree() { return aaplTicket("limit", true); },
    book: PAPER,
    press: ["Take profit unit"],
  },
  {
    id: "s-bottom-exit-usd",
    title: "Take profit in Reward USD: 300.00 for 100 shares 3.00 over the limit; 150 typed prices the take at 186.50, the Ticks path's for 150",
    url: "?view=desk",
    get tree() { return aaplTicket("limit", true); },
    book: PAPER,
    press: ["Take profit unit", "Reward USD"],
    enter: { selector: '[data-eid="tk.exit.take.distance"]', text: "150" },
    key: "Enter",
  },
  {
    id: "s-bottom-narrow-draft",
    title: "A staged buy limit at 600 px: the ticket floats over the chart",
    url: "?view=desk",
    get tree() { return aaplTicket("limit", true); },
    book: PAPER,
    width: 600,
  },
  {
    id: "s-bottom-narrow-place",
    title: "The floating ticket at 600 px places the draft: draft/place posted",
    url: "?view=desk",
    get tree() { return aaplTicket("limit", true); },
    book: PAPER,
    width: 600,
    press: ["100 AAPL @ 185.00 LIMIT"],
  },
  {
    id: "s-bottom-fade",
    title: "A working buy limit cancelled elsewhere: its line fades out, and a click on its ✕ while it does posts no cancel",
    url: "?view=desk",
    get tree() { return ordersScene(); },
    book: PAPER,
  },
  { id: "s-bottom-adj-hover", title: "ADJ hovered, off: the 2 px inset pill in #2e2e2e", url: "?view=desk", get tree() { return bottomScene(); }, book: PAPER, hover: '[data-eid="bottom.adj"]' },
  { id: "s-bottom-adj-pressed-hover", title: "ADJ pressed and hovered: the pill stays #3d3d3d", url: "?view=desk", get tree() { return adjPressed("alpaca"); }, book: PAPER, hover: '[data-eid="bottom.adj"]' },
  {
    id: "s-bottom-adj-refused",
    title: "ADJ pressed on TradeStation's bars, which it cannot adjust: pressed and switchable off, its tooltip the refusal",
    url: "?view=desk",
    get tree() { return adjPressed("tradestation"); },
    book: PAPER,
    hover: '[data-eid="bottom.adj"]',
  },
);

// A note in one click, the strip's Sync drawings, the floating bar's More menu and Visual order.
const NOTE_EDIT = '[data-eid="pane.text.edit"]';
const noteScene = (id: string, title: string, more: Partial<Scene>): Scene => ({
  id,
  title,
  url: "?view=desk",
  get tree() { return deskScene("paper", 0); },
  book: PAPER,
  annotate: true,
  press: ["All tools", "Note"],
  click: { at: [500, 400] },
  ...more,
});
SCENES.push(
  noteScene("s-drawing-note-click", "Note armed, one click on the plot: its editor reads Add text 5 bars right of the click, nothing posted", {}),
  noteScene("s-drawing-note-placed", "A note placed in one click and its words typed: the leg in the ink hue, the label 28 px tall on rgb(46,46,46), posted in layout", {
    enter: { selector: NOTE_EDIT, text: "Breakout watch" },
    key: "Enter",
  }),
  noteScene("s-drawing-note-unsynced", "Sync drawings off: a note placed is kept to its pane (No sync)", {
    settings: { "taji.drawings.sync": { on: false } },
    enter: { selector: NOTE_EDIT, text: "Only here" },
    key: "Enter",
  }),
  { id: "s-drawing-sync-menu", title: "The strip's More: Sync's New drawings sync in layout on, …globally disabled (drawings are per desk)", url: "?view=desk", get tree() { return deskScene("paper", 0); }, book: PAPER, press: ["More drawing options"] },
  noteScene("s-drawing-sync-kept-global", "A kept global sync pick reads as in layout: the note posts desk scope (the kernel keeps drawings per desk)", {
    settings: { "taji.drawings.sync": { on: true, global: true } },
    enter: { selector: NOTE_EDIT, text: "In layout" },
    key: "Enter",
  }),
  {
    id: "s-drawing-sync-off",
    title: "More's New drawings sync in layout switched off: kept as on false; globally stays disabled with why",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    press: ["More drawing options", "New drawings sync in layout"],
  },
  { id: "s-drawing-more", title: "Range high's More menu: Visual order, Visibility on intervals, Clone, Copy, Sync in layout checked, Hide", url: "?view=desk", get tree() { return drawingsScene(); }, book: PAPER, press: ["Range high", "More"] },
  { id: "s-drawing-visual-order", title: "More ▸ Visual order: Range high is at the back, so Send to back and Send backward are disabled", url: "?view=desk", get tree() { return drawingsScene(); }, book: PAPER, press: ["Range high", "More", "Visual order"] },
  {
    id: "s-drawing-bring-front",
    title: "Range high brought to front: one update_annotation, its z_index over the chart's",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    book: PAPER,
    annotate: true,
    press: ["Range high", "More", "Visual order", "Bring to front"],
  },
  { id: "s-drawing-remove-menu", title: "The strip's More over six drawings: its Remove rows", url: "?view=desk", get tree() { return drawingsScene(); }, book: PAPER, press: ["More drawing options"] },
);

// The dialogs: the search held on the ticker, Compare's rows, buttons and Added section, Add symbol's listed row, and
// Settings' Save as… and Apply to all.
const DLG_RECENT = {
  "taji.search.recent": [
    { symbol: "QQQ", item: "equity:QQQ", name: "Invesco QQQ Trust", cls: "equity", provider: "alpaca" },
    { symbol: "MSFT", item: "equity:MSFT", name: "Microsoft Corporation", cls: "equity", provider: "alpaca" },
    { symbol: "NVDA", item: "equity:NVDA", name: "NVIDIA Corporation", cls: "equity", provider: "alpaca" },
  ],
};
/** `compareScene` with QQQ already compared. */
function comparedScene(): Tree {
  const tree = compareScene();
  const view = `desk/${DESK}/chart/1/view`;
  return { ...tree, [view]: { ...(tree[view] as object), compare: ["QQQ"] } };
}
SCENES.push(
  {
    id: "s-dialogs-held",
    title: "The symbol pill opens the search holding the chart's ticker, selected, its rows under it",
    url: "?view=desk",
    get tree() { return searchScene({ "get/search?search=AAPL": SEARCH_AAPL }); },
    book: PAPER,
    press: ["Change symbol"],
  },
  {
    id: "s-dialogs-compare",
    title: "Compare symbols: QQQ under Added symbols with its check, the recents under theirs, MSFT's row lit with the three scale buttons",
    url: "?view=desk",
    get tree() { return comparedScene(); },
    book: PAPER,
    settings: DLG_RECENT,
    press: ["Compare symbol"],
    move: [640, 457],
  },
  {
    id: "s-dialogs-compare-remove",
    title: "Compare symbols: QQQ's check removes it from the pane's compared symbols, nothing charted",
    url: "?view=desk",
    get tree() { return comparedScene(); },
    book: PAPER,
    settings: DLG_RECENT,
    press: ["Compare symbol", "Remove QQQ"],
  },
  {
    id: "s-dialogs-compare-add",
    title: "Compare symbols: MSFT typed, its Same % scale adds it to the pane's compared symbols and the dialog stays open",
    url: "?view=desk",
    get tree() { return comparedScene(); },
    book: PAPER,
    settings: DLG_RECENT,
    press: ["Compare symbol"],
  },
  {
    id: "s-dialogs-add-listed",
    title: "Add symbol: AA typed, the listed rows end in Remove from Watchlist and Go to symbol, the others in +",
    url: "?view=desk",
    get tree() { return besideChart({ ...axisScene(TICKER), "get/search?search=AA": SEARCH_AA }, ["watchlist"]); },
    book: PAPER,
    press: ["Add symbol"],
  },
  {
    id: "s-dialogs-template",
    title: "Settings' Template menu: Apply defaults and Save as…",
    url: "?view=desk",
    get tree() { return spyScene(); },
    book: PAPER,
    press: ["Settings", "Template"],
  },
  {
    id: "s-dialogs-save-as",
    title: "Settings' Template › Save as…: the chart template's name dialog over Settings",
    url: "?view=desk",
    get tree() { return spyScene(); },
    book: PAPER,
    press: ["Settings", "Template", "Save as…"],
  },
  {
    id: "s-dialogs-one-chart",
    title: "Settings on a one-chart layout: no Apply to all",
    url: "?view=desk",
    get tree() { return spyScene(); },
    book: PAPER,
    press: ["Settings"],
  },
  {
    id: "s-dialogs-apply-all",
    title: "Settings on two charts: Apply to all, 12 px left of Cancel, hovered",
    url: "?view=desk",
    get tree() { return syncScene(); },
    book: PAPER,
    press: ["Settings"],
    move: [801, 706],
  },
  {
    id: "s-dialogs-apply-all-posts",
    title: "Settings on two charts: Apply to all posts the settings and axis to both, the dialog still open",
    url: "?view=desk",
    get tree() { return syncScene(); },
    book: PAPER,
    press: ["Settings", "Apply to all"],
  },
);

// A refused screener pick dropped: TSLA's set_symbol refused, ↑ steps
// from the chart's own SPY to the last row, NVDA (a kept pick would step from TSLA to itself and post nothing).
SCENES.push(
  screenerScene("s-screener-refused-pick", "TSLA's row clicked and its set_symbol refused, then ↑: NVDA charted from SPY", {
    answers: { [`desk/${DESK}/chart/1/set_symbol`]: { status: 409, body: { error: "declined", reason: "no bars for TSLA" } } },
    click: { at: MOVER("TSLA") },
    key: "ArrowUp",
  }),
);

// The frame: the card's foot rounded over the
// collapsed trading panel; the 296 px chart floor with the strip off; ⌥-click maximizing from the plot alone; Tab while
// maximized moving the focus on; a dismissed toast's space closing with it.
SCENES.push(
  {
    id: "s-frame-floor",
    title: "640 wide with the Drawings panel off: the chart keeps 296",
    url: "?view=desk",
    get tree() { return axisScene(TICKER); },
    book: PAPER,
    width: 640,
    settings: { "taji.strip": false },
  },
  { id: "s-frame-alt-axis", title: "⌥-click on the left chart's price axis: both charts stay", url: "?view=desk", get tree() { return syncScene(); }, book: PAPER },
  {
    id: "s-frame-max-tab",
    title: "⌥-click maximizes the left chart, then Tab: no other chart on screen, so nothing is focused",
    url: "?view=desk",
    get tree() { return syncScene(); },
    book: PAPER,
    key: "Tab",
  },
  { id: "s-frame-toasts", title: "Three of the agent's rungs shown, motion on: the newest dismissed, its space closing with it", url: "?view=desk", ...noticesManyScene(), book: PAPER },
);

// The live desk over a paper row holding the same AAPL stop and a staged bracket, and the live row its
// own copy of that bracket, One-click on.
function stageGapScene(): Tree {
  const tree = deskScene("live", 0);
  const live = `trading/${LIVE}`;
  const paper = `trading/${PAPER}`;
  const ticket = TICKET[`${paper}/ticket`] as TicketNode;
  return {
    ...tree,
    [`${paper}/account`]: { ...(tree[`${live}/account`] as object), account: PAPER, arm: "paper" },
    [`${paper}/orders`]: (tree[`${live}/orders`] as Record<string, unknown>[]).map((one) => ({ ...one, account: PAPER, live: false, intent_id: "0199a1b2-0000-7000-8000-00000000a57f" })),
    [`${paper}/fills`]: [],
    [`${paper}/ticket`]: ticket,
    [`${paper}/draft`]: TICKET[`${paper}/draft`],
    [`${paper}/plans`]: [],
    [`${paper}/capability`]: capability,
    [`${live}/ticket`]: { ...ticket, route: { ...ticket.route, account: LIVE, alias: "Alpaca live ····00009", live: true } },
    [`${live}/draft`]: TICKET[`${paper}/draft`],
  };
}
SCENES.push({
  id: "stage-gap",
  title: "The live desk with a paper bracket staged beside the live one, One-click on: the window places nothing until it knows Paper or Live",
  url: "?view=desk",
  get tree() { return stageGapScene(); },
  settings: { "taji.trading": { one_click: true } },
  // All paper accounts is the paper stage's pick: the router answers the paper row.
  replies: { "trading/orders/equity/route": { account: PAPER } },
});

// The drawing rows: a note's
// and a callout's labels, Text wrap, the bar's width menu, a group's menu.
const NOTE_WORDS = "First line of a deliberately long note to see how the label runs on\nSecond line";
const CALLOUT_WORDS = "Callout first line that runs deliberately long to test wrapping\nSecond line";
/** A note with its Label border on (a fresh note's default border is unmeasured). */
const borderedNote = (): Tree => {
  const tree = drawScene("drawing", (at) => ({ tool: "note", points: [at(-130, 183.6), at(-125, 183.6)] }), NOTE_WORDS);
  const path = `desk/${DESK}/chart/1/objects/0199a1b2-0000-7000-8000-0000000005c1`;
  const body = tree[path] as { style: Record<string, unknown> };
  const text = { color: "#dbdbdb", size: 14, bold: false, italic: false, background: "#2e2e2e", border: "#4a4a4a", border_width: 1, wrap: false, title: null, visibility: null };
  return { ...tree, [path]: { ...body, style: { ...body.style, text } } };
};
/** A callout in the default teal, its box at 70 %, `wrap` its Text wrap. */
const calloutScene = (wrap: boolean): Tree => {
  const tree = drawScene("drawing", (at) => ({ tool: "callout", points: [at(-120, 181.4), at(-90, 184.4)] }), CALLOUT_WORDS);
  const path = `desk/${DESK}/chart/1/objects/0199a1b2-0000-7000-8000-0000000005c1`;
  const body = tree[path] as { style: Record<string, unknown> };
  const text = { color: "#ffffff", size: 14, bold: false, italic: false, background: "#0097a7b3", border: "#0097a7", border_width: 2, wrap, title: null, visibility: null };
  return { ...tree, [path]: { ...body, style: { ...body.style, color: 0xff0097a7, text } } };
};
SCENES.push(
  {
    id: "p-drawing-note",
    title: "A note with its Label border on (D1-09): 1 px rgb(74,74,74), 6 px over and 9 px beside its words, 14 px lines, unwrapped, its label 5 bars right of the anchor",
    url: "?view=desk",
    get tree() { return borderedNote(); },
    book: PAPER,
  },
  {
    id: "p-drawing-callout",
    title: "A callout unwrapped (D1-11): one line per break, centred on its point, 10 px beside and 9 px over its words inside a 2 px border",
    url: "?view=desk",
    get tree() { return calloutScene(false); },
    book: PAPER,
    annotate: true,
  },
  { id: "p-drawing-callout-wrap", title: "The callout with Text wrap (D1-16): the box 222 px, its left edge where the unwrapped box's was, 14 px lines", url: "?view=desk", get tree() { return calloutScene(true); }, book: PAPER },
  { id: "p-drawing-width", title: "Range high's width menu: the current width's row inverted; Settings then Add alert, as the bar", url: "?view=desk", get tree() { return drawingsScene(); }, book: PAPER, press: ["Range high", "Line width"] },
  {
    id: "p-drawing-menu-front",
    title: "The trendline's right-click Visual order ▸ Bring to front (D5-02): one update_annotation, its z_index over the chart's",
    url: "?view=desk",
    get tree() { return drawingsScene(); },
    book: PAPER,
    annotate: true,
    click: { at: [600, 480], button: "right" },
    after: ["Visual order", "Bring to front"],
  },
);

// A flagged row's tab unflags
// it, the current swatch's ring, Red list listed at 0, the third click ascending and the ↺.
const LISTED_FLAGS = { url: "?view=desk", book: PAPER };
SCENES.push(
  { id: "p-watchlist-flags", title: "TSLA red, AAPL and NFLX green, ES.c.0 blue: each row's ribbon at its left edge", ...LISTED_FLAGS, get tree() { return besideChart(flaggedTree(), ["watchlist"]); } },
  { id: "p-watchlist-ring", title: "TSLA's row menu: its red swatch a ring round a dot", ...LISTED_FLAGS, get tree() { return besideChart(flaggedTree(), ["watchlist"]); }, click: { at: '[data-eid="watchlist.row"][data-symbol="equity:TSLA"]', button: "right" } },
  {
    id: "p-watchlist-marker",
    title: "TSLA's red ribbon clicked: TSLA unflagged, no menu, nothing charted",
    ...LISTED_FLAGS, get tree() { return besideChart(flaggedTree(), ["watchlist"]); },
    lists: true,
    click: { at: '[data-eid="watchlist.row"][data-symbol="equity:TSLA"] .wl-unflag' },
  },
  { id: "p-watchlist-sorted", title: "Last clicked three times: ascending again, the ↺ at the head's end", ...LISTED_FLAGS, get tree() { return besideChart(flaggedTree(), ["watchlist"]); }, press: ["Last", "Last", "Last"] },
  { id: "p-watchlist-unsorted", title: "Last sorted, then ↺: the kept order, no arrow, no ↺", ...LISTED_FLAGS, get tree() { return besideChart(flaggedTree(), ["watchlist"]); }, press: ["Last", "Return to custom watchlist order"] },
  {
    id: "p-watchlist-dialog",
    title: "Only ES.c.0 flagged, blue: the Watchlists dialog lists Red list at 0 and Blue list at 1",
    ...LISTED_FLAGS,
    get tree() { return besideChart({ ...flaggedTree(), [`desk/${DESK}/watchlist`]: { ...(flaggedTree()[`desk/${DESK}/watchlist`] as object), flags: { "ES.c.0": "blue" } } }, ["watchlist"]); },
    press: ["Watchlists", "Open list…"],
  },
);

// The Option chain pane's other modes read AAPL near 190 on 5m, its chain listing twelve expiries from 1 to 478 DTE, every strike 150-230.
const O_EXPIRIES: [string, number][] = [
  ["2026-10-01", 1],
  ["2026-10-02", 2],
  ["2026-10-05", 5],
  ["2026-10-09", 9],
  ["2026-10-16", 16],
  ["2026-10-30", 30],
  ["2026-11-20", 51],
  ["2026-12-18", 79],
  ["2027-01-15", 107],
  ["2027-03-19", 170],
  ["2027-06-17", 260],
  ["2028-01-21", 478],
];
const O_STRIKES = Array.from({ length: 33 }, (_, i) => 150 + 2.5 * i);
function optionsScene(): Tree {
  return belowChart({ ...chartScene("AAPL", "5m", walk(220, 300, 190, 1, 0.01), EQUITY, []), [chainPath("equity:AAPL")]: optionsChain("AAPL", 190.12, O_EXPIRIES, O_STRIKES) }, "chain", 8);
}
const OPTIONS = { url: "?view=desk", book: PAPER, width: 1280, height: 648 };

// The Dock chain over an indicative feed says so.
const indicative = (answer: { parts: { rows: object }[] }) => ({ ...answer, parts: answer.parts.map((part) => ({ ...part, rows: { ...part.rows, feed: "indicative" } })) });

// options-legend: the pane's Chain over its two reads: SPY near 581.23, its listing of ten expiries from 33 to 170 DTE, each expiry read for its 20
// strikes about spot, the first four as the listing lands. The pane lies under the chart; staging is the mock's option seat
// (`legs.ts`).
import { seatLegs } from "./legs";
const L_EXPIRIES: [string, number][] = ["2026-11-02", "2026-11-03", "2026-11-04", "2026-11-06", "2026-11-13", "2026-11-20", "2026-11-27", "2026-12-18", "2027-01-15", "2027-03-19"].map((expiry) => [expiry, dteOf(expiry)]);
const L_SPOT = 581.23;
/** SPY's 5m walk with its last close pinned to `L_SPOT`, the chain's spot, its high and low holding it. */
function spotWalk() {
  const drift = walk(220, 300, 0, 1.5, 0.01).at(-1)!.c;
  return walk(220, 300, L_SPOT - drift, 1.5, 0.01).map((row, i, all) => (i === all.length - 1 ? { ...row, c: L_SPOT, h: Math.max(row.h, L_SPOT), l: Math.min(row.l, L_SPOT) } : row));
}
/** The chain's strip asks for the underlying's statistics; none served. */
const NO_STATS: Tree = { "get/statistics": { rows: [], lapsed: null, lost: 0 } };
function legendScene(): Tree {
  return belowChart({ ...chartScene("SPY", "5m", spotWalk(), EQUITY, []), [chainPath("equity:SPY")]: optionsChain("SPY", L_SPOT, L_EXPIRIES, Array.from({ length: 61 }, (_, i) => 550 + i)), ...NO_STATS }, "chain", 8);
}
const lPut = (strike: number, side: "Buy" | "Sell") => ({ instrument: `option:SPY261102P${String(strike * 1000).padStart(8, "0")}`, side, ratio: 1 });
/** The 577/580 put credit spread on Nov 2, staged as the chain stages a second contract. */
function legendSpread(): Tree {
  const tree = legendScene();
  seatLegs(tree, PAPER, "stage", { symbol: "equity:SPY", spot: L_SPOT.toFixed(2), legs: [lPut(577, "Buy"), lPut(580, "Sell")], rationale: "chain", live: false }, SHOWN_REV);
  return tree;
}
const L_EXPIRY = (expiry: string) => `get/chains?symbols=equity:SPY&expiry=${expiry}&root=SPY`;
const L_CELL = (strike: number, side: "call" | "put", q: "bid" | "ask") =>
  `[data-eid="options.expiry"][data-expiry="2026-11-02"] [data-eid="options.row"][data-strike="${strike}"] [data-eid="options.cell.${side}.${q}"] button`;
const LEGEND = { url: "?view=desk", book: PAPER, width: 1440, height: 900, seat: true as const, legs: true as const };
/** The chain ticket's Cancel and Submit within the ticket as the pane shows it, however short the pane. */
const TICKET_FOOT: [string, string][] = [
  ['[data-eid="options.ticket.cancel"]', '[data-eid="options.ticket"]'],
  ['[data-eid="options.ticket.submit"]', '[data-eid="options.ticket"]'],
];
SCENES.push(
  { id: "o-legend-default", title: "SPY's chain in its pane: Nov 2 open with its 20 strikes about spot, the spot pill between 581 and 582, the other expiries listed", ...LEGEND, get tree() { return legendScene(); } },
  {
    id: "o-legend-loading",
    title: "The listing painted, each expiry's read held: Nov 2 open on its loading line, the rest listed",
    ...LEGEND, get tree() { return legendScene(); },
    stall: { "/expiry=/": Infinity },
  },
  { id: "o-legend-one-leg", title: "The Nov 2 585 call's Ask clicked: the cell filled gold, its side lit, the ticket floating with one leg", ...LEGEND, get tree() { return legendScene(); }, click: { at: L_CELL(585, "call", "ask") } },
  { id: "o-legend-spread", title: "The 577/580 put credit spread on Nov 2: both cells filled, the ticket's legs by strike, the net credit, max profit, max loss and breakeven", ...LEGEND, get tree() { return legendSpread(); }, inside: TICKET_FOOT },
  {
    id: "o-legend-expiry-error",
    title: "Nov 2's read refused, Nov 3 opened: the refusal in Nov 2's section alone, Nov 3's strikes beside it",
    ...LEGEND, get tree() { return legendScene(); },
    unread: { [L_EXPIRY("2026-11-02")]: { status: 502, body: { error: "vendor_error", reason: "robinhood answered 503 for SPY Nov 2" } } },
    click: { at: '[data-eid="options.expiry"][data-expiry="2026-11-03"] .ox-exp' },
  },
  { id: "o-legend-narrow", title: "At 900 wide: the centre block whole, each side cut to its first columns", ...LEGEND, get tree() { return legendScene(); }, width: 900, height: 720 },
);

// The chain's ticket tracking Mid on an SPX put credit spread: its net the passive tick of SPX's 0.05 net ladder under the
// legs' mid (a credit takes more), the limit's border live, Mid picked.
const X_SPOT = 6021.4;
const xPut = (strike: number, side: "Buy" | "Sell") => ({ instrument: `option:SPX261102P${String(strike * 1000).padStart(8, "0")}`, side, ratio: 1 });
/** `held`, why the limit holds where it does not follow; `single`, the 6005 put sold alone, on SPX's 0.10 tick above $3. */
function spxTracked(held: string | null = null, single = false): Tree {
  const tree = belowChart({ ...chartScene(GEX_CHART.symbol, GEX_CHART.timeframe, GEX_CHART.rows, GEX_CHART.spec, []), [chainPath("index:$SPX")]: optionsChain("SPX", X_SPOT, L_EXPIRIES, Array.from({ length: 41 }, (_, i) => 5925 + 5 * i)), ...NO_STATS }, "chain", 8);
  if (single) seatLegs(tree, PAPER, "stage", { symbol: xPut(6005, "Sell").instrument, side: "Sell", price: "153.90", spot: X_SPOT.toFixed(2) }, SHOWN_REV);
  else {
    const stage = { symbol: "index:$SPX", spot: X_SPOT.toFixed(2), legs: [xPut(5980, "Buy"), xPut(6005, "Sell")], rationale: "chain", live: false };
    seatLegs(tree, PAPER, "stage", stage, SHOWN_REV);
    const cents = Math.round(Number(((tree[`trading/${PAPER}/ticket`] as TicketNode).preview as Preview).net!.mid) * 100);
    seatLegs(tree, PAPER, "stage", { ...stage, net: { Credit: (-Math.floor(cents / 5) * 0.05).toFixed(2) } }, SHOWN_REV);
  }
  const [draft, ticket] = [tree[`trading/${PAPER}/draft`] as DraftNode, tree[`trading/${PAPER}/ticket`] as TicketNode];
  const chips = ["Bid", "Mid", "Ask"].map((label) => ({ label, value: label.toLowerCase(), on: label === "Mid" }));
  tree[`trading/${PAPER}/draft`] = { ...draft, track: "mid" };
  tree[`trading/${PAPER}/ticket`] = { ...ticket, ticks: [{ from: "0", increment: "0.05" }], track: { anchor: "mid", held }, controls: { track: chips } };
  return tree;
}
SCENES.push({ id: "o-legend-spread-track", title: "The SPX 5980/6005 put credit spread tracking Mid: Mark 11.63, the limit 11.65 on the 0.05 net grid (a credit rounds up), its border live, Bid | Mid | Ask | Off under it with Mid picked", ...LEGEND, height: 1200, get tree() { return spxTracked(); },
  // SPX's figures widen the limit's marks line past its label column: the field stays in its pinned row.
  inside: [...TICKET_FOOT, ['[data-eid="options.ticket.limit"]', '[data-eid="options.ticket"] .oxt-pin']],
});
/** What the user acts on, pinned under the ticket's scrolling body, within the ticket as the pane shows it. */
const TICKET_ACTS: [string, string][] = ['[data-eid="options.ticket.qty"]', '[data-eid="options.ticket.limit"]', '[data-eid="options.ticket"] .trk'].map((one) => [one, '[data-eid="options.ticket"]']);
const L_SHORT = { width: 1280, height: 832 };
SCENES.push(
  { id: "o-legend-spread-track-832", title: "o-legend-spread-track at 1280x832: the legs scroll above Quantity, the limit and Track, pinned over the total and Submit", ...LEGEND, ...L_SHORT, get tree() { return spxTracked(); }, inside: [...TICKET_FOOT, ...TICKET_ACTS] },
  { id: "o-legend-one-leg-832", title: "The Nov 2 582 call's Ask clicked at 1280x832: its book scrolls above Quantity and the limit, pinned over the total and Submit", ...LEGEND, get tree() { return legendScene(); }, ...L_SHORT, click: { at: L_CELL(582, "call", "ask") }, inside: [...TICKET_FOOT, ...TICKET_ACTS.slice(0, 2)] },
  {
    id: "o-legend-track-held",
    title: "The SPX 6005 put sold alone, set to follow Mid with no quote to follow, at 1280x832: the limit's border stale, no quote to track whole under Track",
    ...LEGEND,
    ...L_SHORT,
    get tree() { return spxTracked("no quote to track", true); },
    inside: [...TICKET_FOOT, ['[data-eid="options.ticket"] .trk-held', '[data-eid="options.ticket"]']],
  },
  {
    id: "o-legend-spread-drag",
    title: "The spread's ticket dragged past the pane's bottom right at 1280x832: it stops at the pane's edge, Submit inside the pane",
    ...LEGEND, get tree() { return legendSpread(); },
    ...L_SHORT,
    drag: ['[data-eid="options.ticket.drag"]', [400, 400]],
    drop: true,
    inside: TICKET_FOOT,
  },
);

/** `tree` with its `kind` pane focused: the phone opens on it. */
function paneFront(tree: Tree, kind: PaneKind): Tree {
  const was = tree[`desk/${DESK}/layout`] as LayoutNode;
  if (was.layout.kind !== "tree") throw new Error("paneFront: no tree");
  const focused = was.panes.find((pane) => pane.kind === kind)!.paneId;
  return { ...tree, [`desk/${DESK}/layout`]: { ...was, layout: { kind: "tree", value: { ...was.layout.value, focused } } } };
}
/** The leg ticket's pinned Quantity, limit, Cancel and Submit within the phone's sheet as it shows it. */
const PHONE_PIN: [string, string][] = [...TICKET_FOOT, ...TICKET_ACTS.slice(0, 2)].map(([act]) => [act, '[data-eid="ph.sheet"]']);
const PHONE_CHAIN = { url: "?view=desk", book: PAPER, width: 390, height: 844, touch: true as const, phone: { booted: true as const }, press: ["Not now"], seat: true as const, legs: true as const };
SCENES.push(
  { id: "phone-chain", title: "The Option chain on the phone: SPY Nov 2, Calls Bid Ask | Strike | Puts Bid Ask, the in-the-money cells shaded, opened at the spot between 581 and 582", ...PHONE_CHAIN, get tree() { return paneFront(legendScene(), "chain"); } },
  { id: "phone-chain-legs", title: "The 577/580 put credit spread drafted: both cells tagged Buy and Sell, the head's line SPY Put Credit Spread · 2 legs · its credit, Review lit", ...PHONE_CHAIN, get tree() { return paneFront(legendSpread(), "chain"); } },
  { id: "phone-chain-legs-375", title: "phone-chain-legs on a 375x667 phone: the draft's legs and net whole on the line's second row", ...PHONE_CHAIN, get tree() { return paneFront(legendSpread(), "chain"); }, width: 375, height: 667 },
  { id: "phone-chain-review", title: "Review on the spread: the leg ticket in the sheet, its legs, time in force, max profit and loss scrolling over Quantity, the limit, the total, Cancel and Submit pinned", ...PHONE_CHAIN, get tree() { return paneFront(legendSpread(), "chain"); }, press: ["Not now", "Review"], inside: PHONE_PIN },
  { id: "phone-chain-review-375", title: "phone-chain-review on a 375x667 phone: the body scrolls over Quantity, the limit, the total, Cancel and Submit pinned at the sheet's foot", ...PHONE_CHAIN, get tree() { return paneFront(legendSpread(), "chain"); }, press: ["Not now", "Review"], width: 375, height: 667, inside: PHONE_PIN },
  {
    id: "phone-chain-review-375-end",
    title: "phone-chain-review-375 with the ticket's body scrolled to its end: the account line last, Cancel and Submit still pinned",
    ...PHONE_CHAIN,
    get tree() { return paneFront(legendSpread(), "chain"); },
    press: ["Not now", "Review"],
    width: 375,
    height: 667,
    scroll: { selector: '[data-eid="options.ticket"] .oxt-body', top: 1e6 },
    inside: PHONE_PIN,
  },
  { id: "phone-chain-land", title: "The chain on its side (844x390): OI, Delta and IV beside each side, the head on one row", ...PHONE_CHAIN, get tree() { return paneFront(legendSpread(), "chain"); }, width: 844, height: 390 },
);

const PHONE_WATCH = { url: "?view=desk", book: PAPER, width: 390, height: 844, touch: true as const, phone: { booted: true as const }, press: ["Not now"] };
SCENES.push(
  { id: "phone-watchlist", title: "The Watchlist on the phone: each row the symbol and its last over its name and change %, the Futures section's head, a 44px ⋯ at the right", ...PHONE_WATCH, get tree() { return paneFront(besideChart(watchlistScene(), ["watchlist"]), "watchlist"); } },
  { id: "phone-watchlist-menu", title: "AAPL's ⋯ on the Watchlist: the sheet hugging the row's menu, Flag/Unflag, the flag colours, Add to watchlist, compare, note, section, symbol", ...PHONE_WATCH, get tree() { return paneFront(besideChart(watchlistScene(), ["watchlist"]), "watchlist"); }, press: ["Not now", "More for AAPL"] },
  { id: "phone-watchlist-lists", title: "The Watchlists menu open on the phone: every item a 44px row", ...PHONE_WATCH, get tree() { return paneFront(besideChart(watchlistScene(), ["watchlist"]), "watchlist"); }, press: ["Not now", "Watchlists, Watchlist"] },
  { id: "phone-watchlist-375", title: "phone-watchlist on a 375x667 phone", ...PHONE_WATCH, get tree() { return paneFront(besideChart(watchlistScene(), ["watchlist"]), "watchlist"); }, width: 375, height: 667 },
);

// The pane's Volatility and Volume modes over `read/options/surface`
// off the same AAPL chain: the smile of the expiry nearest 30 days (Oct 30), Oct 16 beside it, the ATM term structure
// with 3M null (a gap), the volume heatmap, By strike and By expiration.
import { surfacePath } from "@taji/kit/options/surface";
const O_TWO = ["2026-10-16", "2026-10-30"];
function surfaceScene(edit: (answer: ReturnType<typeof optionsSurface>) => object = (answer) => answer): Tree {
  const chain = optionsChain("AAPL", 190.12, O_EXPIRIES, O_STRIKES);
  return { ...optionsScene(), [plain(surfacePath("equity:AAPL"))]: edit(optionsSurface(chain)), [plain(surfacePath("equity:AAPL", O_TWO))]: edit(optionsSurface(chain, O_TWO)) };
}
const gapped = (answer: ReturnType<typeof optionsSurface>) => ({ ...answer, tenors: answer.tenors.map((one) => (one.tenor === "3M" ? { ...one, iv: null, from: [] } : one)) });
// The Volume scenes reach Volume through Volatility: on Chain the sortable Volume heads are buttons, and a press takes a
// button over a tab.
SCENES.push(
  { id: "o-vol-curves", title: "Volatility: Volatility curves on AAPL Oct 30 (the expiry nearest 30 days), strike × IV %, spot dashed, the hover at a strike", ...OPTIONS, get tree() { return surfaceScene(); }, press: ["Volatility"] },
  { id: "o-vol-two", title: "Oct 16 picked beside Oct 30: Expiration [2] ✕, a colour per curve, the axis rescaled", ...OPTIONS, get tree() { return surfaceScene(); }, press: ["Volatility", "Oct 30", "Oct 16"], key: "Escape" },
  { id: "o-vol-term", title: "ATM IV term structure, 1W to 1Y, the line over its gradient, 3M null a gap, the hover at 6M", ...OPTIONS, get tree() { return surfaceScene(gapped); }, press: ["Volatility"] },
  {
    id: "o-volume-heatmap",
    title: "Volume: the heatmap, strikes × expiries, Calls | Puts tinted by volume, Oct 1's calls under 187.5 untraded (—), compact values; the interval disabled",
    ...OPTIONS,
    get tree() { return surfaceScene((answer) => ({ ...answer, volume: answer.volume.map((one) => (one.expiry === "2026-10-01" && Number(one.strike) < 187.5 ? { ...one, calls: null } : one)) })); },
    press: ["Volatility", "Volume"],
  },
  { id: "o-volume-strike", title: "Volume By strike on Oct 1: call and put bars per strike, spot dashed, the hover", ...OPTIONS, get tree() { return surfaceScene(); }, press: ["Volatility", "Volume", "By strike"] },
  {
    id: "o-volume-expiry",
    title: "Volume By expiration over Alpaca without OPRA: grouped call and put bars per expiry, the hover; the indicative line",
    ...OPTIONS,
    get tree() { return surfaceScene((answer) => ({ ...answer, feed: "indicative" })); },
    press: ["Volatility", "Volume", "By expiration"],
  },
);

// The pane's Strategy builder: SPY
// near 501.25 on 5m, its chain off Alpaca without OPRA (five expiries, strikes 470-530), the kernel's presets fixture, and
// for the editor a short iron condor staged on the paper draft. The mock answers `options/payoff` off the chain.
const B_EXPIRIES: [string, number][] = [
  ["2026-10-16", 16],
  ["2026-10-23", 23],
  ["2026-10-30", 30],
  ["2026-11-20", 51],
  ["2026-12-18", 79],
];
const B_STRIKES = Array.from({ length: 13 }, (_, i) => 470 + 5 * i);
const bLeg = (strike: number, right: "Call" | "Put", side: "Buy" | "Sell") => ({ instrument: `option:SPY261023${right[0]}${String(strike * 1000).padStart(8, "0")}`, side, ratio: 1 });
const B_CONDOR = [bLeg(490, "Put", "Buy"), bLeg(495, "Put", "Sell"), bLeg(505, "Call", "Sell"), bLeg(510, "Call", "Buy")];
function builderScene(draft: boolean): Tree {
  const tree: Tree = {
    ...chartScene("SPY", "5m", walk(220, 300, 501, 1.5, 0.01), EQUITY, []),
    [chainPath("equity:SPY")]: indicative(optionsChain("SPY", 501.25, B_EXPIRIES, B_STRIKES)),
    "options/presets?symbols=equity:SPY": optionsPresets,
  };
  if (draft)
    tree[`trading/${PAPER}/draft`] = { ...(TICKET_OPTION[`trading/${PAPER}/draft`] as DraftNode), symbol: "SPY", price: "0", spot: "501.25", qty: "1", side: "Buy", legs: B_CONDOR, net: { Credit: "1.20" }, exits: [] };
  return belowChart(tree, "chain", 8);
}
const BUILDER = { url: "?view=desk", book: PAPER, width: 1280, height: 648 };
const EDITOR = { ...BUILDER, tree: builderScene(true) };
const OPEN = ["Strategy builder"];
SCENES.push(
  { id: "o-builder-home", title: "Strategy builder with nothing staged: Create your own strategy, its line, Create strategy", ...BUILDER, get tree() { return builderScene(false); }, press: OPEN },
  { id: "o-builder-presets", title: "Strategies for SPY: the filters, Build from scratch, the Directional cards (a covered setup disabled with why)", ...BUILDER, get tree() { return builderScene(false); }, press: [...OPEN, "Create strategy"] },
  { id: "o-builder-editor", title: "The staged short iron condor: the metrics strip, What-if and Greek, the payoff chart, its four legs; indicative, Create strategy disabled", ...EDITOR, press: OPEN },
  {
    id: "o-builder-whatif",
    title: "What-if's Time +5d on, its curve dotted, then Edit what-if open: Time shift 5 days, IV shift, Line style",
    ...EDITOR,
    press: [...OPEN, "What-if"],
    click: { at: '[data-eid="options.pop.whatif"] input[type="checkbox"]' },
    after: ["Edit Time +5d"],
  },
  { id: "o-builder-greek", title: "Greek's Delta picked: the chip reads Delta ✕, the delta curve dashed orange on the right axis", ...EDITOR, press: [...OPEN, "Greek", "Delta"] },
  { id: "o-builder-add", title: "Add position: the expiry strip by month on Oct 23 with its 4 legs, the mini chain with the condor's Short and Long", ...EDITOR, press: [...OPEN, "Add position"] },
  {
    id: "o-builder-adjust",
    title: "Adjust positions on Shift, 1 typed: each leg's strike and its next listed strike, Cancel / Apply",
    ...EDITOR,
    press: [...OPEN, "Adjust positions", "Shift"],
  },
);

// AAPL's chain stating no spot (a first Add position refuses).
const noSpot = (answer: { parts: { rows: object }[] }) => ({ ...answer, parts: answer.parts.map((part) => ({ ...part, rows: { ...part.rows, spot: null } })) });
SCENES.push({
  id: "o-builder-nospot",
  title: "AAPL's chain with no spot: Build from scratch's first Add position disabled saying so",
  ...OPTIONS,
  get tree() { return { ...optionsScene(), [chainPath("equity:AAPL")]: noSpot(optionsChain("AAPL", 190.12, O_EXPIRIES, O_STRIKES)) }; },
  press: ["Strategy builder", "Create strategy"],
  click: { at: '[data-eid="options.builder.scratch"]' },
});

// The pane's Strategy finder over the same AAPL chain, the route's answer
// `optionsFinder`, a row's payoff the fake kernel's (the builder's). Imported here to keep the block whole.
let oFound: ReturnType<typeof optionsFinder> | undefined;
const foundOf = () => (oFound ??= optionsFinder(optionsChain("AAPL", 190.12, O_EXPIRIES, O_STRIKES)));
const finderScene = (found = foundOf()): Tree => ({ ...optionsScene(), "options/finder": found });
const FINDER = { ...OPTIONS, press: ["Strategy finder"] };
SCENES.push(
  { id: "o-finder", title: "Strategy finder on AAPL: Next month, +5% to +10%, row 2's filters, 60 results by expected payoff, Formula chips", ...FINDER, get tree() { return finderScene(); } },
  { id: "o-finder-types", title: "Strategy types' popover: search, the 24 types unchecked (all searched), Select all at the foot", ...FINDER, get tree() { return finderScene(); }, press: [...FINDER.press, "Strategy types"] },
  { id: "o-finder-range", title: "Expected price range's popover: five bands with their outlooks, +5% to +10% Slightly bullish picked, Manual setup…", ...FINDER, get tree() { return finderScene(); }, press: [...FINDER.press, "Expected price range"] },
  {
    id: "o-finder-details",
    title: "The first spread's row clicked: Quick overview, Risk analysis with Max loss (90%) and (99%), Legs details, the payoff with the +5% to +10% band, Edit strategy",
    ...FINDER, get tree() { return finderScene(); },
    // The first spread among the results.
    get click() { return { at: `[data-eid="options.finder.row"][data-formula="${foundOf().candidates.find((one) => one.legs.length > 1)!.formula.join(" ")}"] [data-eid="options.finder.cell.type"]` }; },
  },
  {
    id: "o-finder-capped",
    title: "A search past 20,000 candidates over Alpaca without OPRA: the pane says it capped and how many it evaluated, and that its prices are indicative",
    ...FINDER,
    get tree() { return finderScene({ ...foundOf(), feed: "indicative", capped: true, evaluated: 20_000 }); },
  },
);

// Connections with nothing linked: the first link's pick (a card per provider, each button its form), Compare for the
// page's list and its line (a link landed on it: the pick gives way to the list).
const FIRST_LINK: Tree = {
  ...BASE,
  ...CHANNELS,
  link: linkWith({ venues: {}, accounts: [clone(ROWS[0]!)], data: { ...clone(root.link.data), databento: null } }),
  "data/coverage": {
    ...coverage,
    data: coverage.data.map((row) => ({ ...row, linked: false })),
    execution: coverage.execution.map((row) => ({ ...row, linked: false })),
  },
};
SCENES.push(
  {
    id: "connections-nothing-linked-class",
    title: "Connections asked for Options with nothing linked: Compare coverage on Options, every mark a ring",
    url: "?view=connections&class=option",
    tree: FIRST_LINK,
  },
);

// A hotlist row's 15px gutter holding its
// flag (RGTI, listed on Ready, flagged blue), the panel at its narrowest with the columns shrunk by its flex
// rule, and a 30-character list name ending in an ellipsis at 143px.
export const LONG_LIST_NAME = "Large cap semiconductor movers";
SCENES.push(
  hotScene("hot-gutter", "Percent Change Gainers opened, RGTI flagged blue: its ribbon in the row's 15px gutter, no status dot on a row no read describes", {
    press: HOT_GAIN,
    tree: (() => {
      const tree = hotTree();
      const list = tree[`desk/${DESK}/watchlist`] as { flags: object };
      return { ...tree, [`desk/${DESK}/watchlist`]: { ...list, flags: { ...list.flags, RGTI: "blue" } } };
    })(),
  }),
  {
    id: "wl-narrow",
    title: "The Watchlist pane at its narrowest, 232: Symbol, Last and Chg shrunk by the flex rule, Chg% held at 60",
    url: "?view=desk",
    get tree() { return besideChart(axisScene(TICKER), ["watchlist"], 19); },
    book: PAPER,
  },
  {
    id: "wl-title-long",
    title: "A 30-character list name: the title ends in an ellipsis at 143px",
    url: "?view=desk",
    get tree() { return besideChart({ ...axisScene(TICKER), [`desk/${DESK}/watchlist`]: { ...defaultList(), name: LONG_LIST_NAME, lists: [{ name: LONG_LIST_NAME, symbols: 14 }] } }, ["watchlist"]); },
    book: PAPER,
  },
);

// The notes composer's one-line form after the first note, the news card at the narrow widths,
// earnings over a dividend on one bar, a neutral earnings.
const SPY_HEADLINE =
  "Quillpoint widens its warehouse strategy pact with Tinder Robotics to three more regions, adds a robotics leasing arm and lifts its full-year margin outlook on lower freight costs and steadier orders";
const spyNews = { rows: [newsRow("1", ["SPY"], SPY_HEADLINE, "Example Wire", 7_200)] };
const eventsTree = (earnings: Quarter[], actions: unknown[]): Tree => {
  const tree = eventsScene("AAPL", "W", true);
  const asked = Object.keys(tree).find((key) => key.startsWith("get/earnings?"))!;
  return { ...tree, [asked]: earningsAnswer(earnings), "get/corporate_actions": { rows: actions } };
};
SCENES.push(
  notesScene("notes-collapsed", "SPY holds notes: the composer is a one-line field, the camera at its right, no Cancel or Add", NOTED),
  notesScene("notes-collapsed-open", "The one-line field clicked: the full composer, Cancel and Add, Add disabled; nothing posted", NOTED, {
  }),
  {
    id: "news-card-230",
    title: "The details' news card at the pane's narrowest: News and its age on one line",
    url: "?view=desk",
    get tree() { return besideChart({ ...axisScene(TICKER), "get/news": servedNews("SPY") }, ["watchlist", "details"], 19); },
    unread: NEWS_SERVED_UNREAD,
    book: PAPER,
  },
  {
    id: "news-card-300",
    title: "The news card at 300 with a long served headline: clamped at four lines",
    url: "?view=desk",
    get tree() { return besideChart({ ...axisScene(TICKER), "get/news": spyNews }, ["watchlist", "details"], 18); },
    unread: { "get/earnings": UNSERVED["get/earnings"]!, "get/corporate_actions": UNSERVED["get/corporate_actions"]! },
    book: PAPER,
  },
  {
    id: "events-stack",
    title: "AAPL 1W: earnings and a dividend in the week of 26 Jan '26: the E on top, the D behind it shifted right",
    url: "?view=desk",
    get tree() { return eventsTree([earningsRow("AAPL", "2026-01-29", 2.5, 2.6)], [dividendRow("AAPL", "2026-01-30", "2026-02-12", 0.25)]); },
    book: PAPER,
  },
  {
    id: "events-neutral",
    title: "AAPL 1W: a past quarter with no actual and one with no estimate, both neutral grey; the first's card, its figures —",
    url: "?view=desk",
    get tree() { return eventsTree(
      [
        earningsRow("AAPL", "2026-01-29", 2.5, 2.6),
        earningsRow("AAPL", "2026-04-30", 1.6, null),
        earningsRow("AAPL", "2026-07-30", null, 1.65),
      ],
      [],
    ); },
    book: PAPER,
    press: ["Earnings, Thu 30 Apr '26"],
  },
);

// Circle-flags' art (packages/kit/ui/flags/THIRD-PARTY.md) at the sizes; the sheet
// stands in for the app (main.ts).
SCENES.push({ id: "flags-sheet", title: "Every country's flag at 18px and 24px, and at 24px on Sources' light current row, its name under it", url: "", get tree() { return {}; }, height: 760 });

// The details' Volume, Seasonals and Options at the 232 panel, AAPL picked, each section alone under Key
// stats. Seasonals off AAPL's daily bars, else the empty state; Options
// off `options/surface`, else its refusal.
// AAPL's Seasonals as the kernel's `read/seasonals` answers them: a seeded daily walk from Jan 1 two years back, each UTC
// year's closes as its change since its first, percent to six places.
const DETAILS_DAILY = (() => {
  const year = new Date(NOW * 1000).getUTCFullYear();
  const years: { year: number; current: boolean; points: [number, string][] }[] = [];
  let [px, seed, i] = [185, 7, 0];
  const noise = () => ((seed = (seed * 16807) % 2147483647) / 2147483647 - 0.5) * 0.03;
  for (const y of [year - 2, year - 1, year]) {
    const [start, end] = [Date.UTC(y, 0, 1) / 1000, Date.UTC(y + 1, 0, 1) / 1000];
    const points: [number, string][] = [];
    let base = 0;
    for (let at = start; at < Math.min(end, NOW); at += 86_400) {
      const day = new Date(at * 1000).getUTCDay();
      if (day === 0 || day === 6) continue;
      i++;
      px *= 1 + 0.0007 + 0.004 * Math.sin(i / 31) + noise();
      const close = Number(px.toFixed(2));
      base ||= close;
      points.push([(at + 14.5 * 3600 - start) / (end - start), ((close / base - 1) * 100).toFixed(6)]);
    }
    years.unshift({ year: y, current: y === year, points });
  }
  return { "seasonals?symbols=equity:AAPL": { symbol: "AAPL", years } };
})();
const detailsScene = (id: string, title: string, sections: string[], more: Partial<Scene> = {}): Scene =>
  withPanes(
    {
      id,
      title,
      url: "?view=desk",
      get tree() { return axisScene(TICKER); },
      book: PAPER,
      unread: UNSERVED,
      settings: { "taji.details.sections": ["Key stats", ...sections] },
      click: { at: WL_ROW("equity:AAPL") },
      // Tall enough that the section shows whole under Key stats without a scroll racing its read.
      ...(sections.includes("Volume") ? {} : { height: 1500 }),
      ...more,
    },
    ["watchlist", "details"],
    19,
  );
const OPTIONS_SURFACE = { [plain(surfacePath("equity:AAPL"))]: optionsSurface(optionsChain("AAPL", 190.12, O_EXPIRIES, O_STRIKES)) };
SCENES.push(
  detailsScene("details-volume", "AAPL's Volume under its price: the session's volume, Avg. volume (30D), the bar split between them; Key stats without the volumes", ["Volume"]),
  detailsScene("details-seasonals", "AAPL's Seasonals off its daily bars: 2024, 2025 and 2026 since each January, 2026 thick with its end dot, Jan and Jul", ["Seasonals"], { tree: { ...axisScene(TICKER), ...DETAILS_DAILY } }),
  detailsScene("details-seasonals-refused", "Seasonals where the kernel serves no bars: the empty state naming Seasonals", ["Seasonals"], { unread: { ...UNSERVED, seasonals: { status: 501, body: { error: "not_served", product: "bars", class: "equity", skipped: [], reason: "" } } } }),
  detailsScene("details-options", "AAPL's Options off options/surface: the ATM IV term structure 1W to 1Y, the volatility curve of the expiry nearest 30 days", ["Options"], { tree: { ...axisScene(TICKER), ...OPTIONS_SURFACE }, height: 1760 }),
  detailsScene("details-options-indicative", "AAPL's Options off Alpaca without OPRA: the indicative line under the term structure", ["Options"], {
    tree: { ...axisScene(TICKER), ...Object.fromEntries(Object.entries(OPTIONS_SURFACE).map(([path, answer]) => [path, { ...answer, feed: "indicative" }])) },
    height: 1800,
  }),
  detailsScene("details-options-smile-indicative", "An indicative answer with no tenor stated: the volatility curve alone, the indicative line under it", ["Options"], {
    tree: { ...axisScene(TICKER), ...Object.fromEntries(Object.entries(OPTIONS_SURFACE).map(([path, answer]) => [path, { ...answer, feed: "indicative", tenors: answer.tenors.map((one) => ({ ...one, iv: null, from: [] })) }])) },
    height: 1600,
  }),
  detailsScene("details-options-refused", "Options where no provider serves AAPL's chain: the refusal's line", ["Options"], { unread: { ...UNSERVED, "options/surface": { status: 501, body: { error: "not_served", product: "chains", class: "option", skipped: [], reason: "" } } } }),
);
SCENES.push(
  detailsScene("details-seasonals-empty", "Seasonals where the kernel answers no years: No daily bars, no lines", ["Seasonals"]),
  detailsScene("details-volume-noavg", "A volume with no 30-day average stated: Volume alone, no average label, no bar", ["Volume"], {
    tree: { ...axisScene(TICKER), "get/details?symbols=equity:AAPL": details("AAPL", { name: "Apple Inc.", kind: "stock", exchange: "NASDAQ" }, { market_cap: "3000000000000" }) },
  }),
  { id: "details-etf", title: "SPY's details, an ETF: no fundamentals sections, so no options surface or Seasonals read", url: "?view=desk", get tree() { return besideChart(axisScene(TICKER), ["watchlist", "details"], 19); }, book: PAPER, unread: UNSERVED },
);
// Connections at 960×640 with the Watchlist open, the page's column narrower than the class tabs: the tabs
// scroll sideways inside their column, as the ticket's kinds do (`.tk-tabs`), and every tab is reachable.
SCENES.push({ id: "connections-narrow-tabs", title: "Connections › Compare coverage at 960×640 with the Watchlist open: the class tabs scroll inside their column", url: "?view=connections&compare=1", tree: CONNECTIONS, width: 960, height: 640 });
// Connections' open with what its providers offer still on its way: `data/coverage` and every class's sheet held.
SCENES.push({ id: "connections-stalled", title: "Connections while what its providers offer is still on its way: data/coverage and every class's sheet held", url: "?view=connections", tree: CONNECTIONS, height: 900, stall: { "data/coverage": Infinity } });
// Settings open with its own reads still on their way (the Shell's `link`, its door, answered): the head and the vault's
// row drawn, the Recorder and Voice waiting.
SCENES.push({ id: "settings-stalled", title: "Settings while the recorder and voice reads are still on their way: the head and the vault's row, nothing guessed", url: "?view=settings", get tree() { return { ...CONNECTIONS, recorder: RECORDER }; }, height: 1200, stall: { recorder: Infinity, voice: Infinity } });
// Live frames on the pane's pair (three ticks of the forming bar, a fill, then the next bar): no rebuild,
// and the Table view and the fill's marker follow them.
SCENES.push({
  id: "chart-live-tail",
  title: "Chart: three ticks of the forming bar and the next bar's first, each a tick or an append on the last mark, never a rebuild",
  url: "?view=desk",
  get tree() { return deskScene("paper", 0); },
  book: PAPER,
});
// The next bar forms before the last one's close lands; the late close rewrites its
// own candle in place, no rebuild.
SCENES.push({
  id: "chart-live-late-close",
  title: "Chart: the next bar forms, then the last bar's late close rewrites that candle in place, never a rebuild",
  url: "?view=desk",
  get tree() { return deskScene("paper", 0); },
  book: PAPER,
});
SCENES.push({
  id: "chart-live-tail-table",
  title: "The Table view over live frames: its newest row reads the forming bar's last tick, then the next bar's first",
  url: "?view=desk",
  get tree() { return deskScene("paper", 0); },
  book: PAPER,
  click: { at: [400, 200], button: "right" },
  after: ["Table view"],
});
// Live frames over the kernel's figures and styled rows. A tick never rebuilds the candles nor
// rereads the figures; a bar's close rereads them at most once a second; Heikin Ashi's frames are written in place, and a
// reopened socket's series replaces what was held.
function figuresScene(): Tree {
  const tree = deskScene("paper", 0);
  const chart = `desk/${DESK}/chart/1`;
  const rows = (tree[`${chart}/series`] as { rows: Row[] }).rows;
  const at = (i: number, price: number) => ({ kind: "time_price", time: rows.at(i)!.t, price });
  const drawings: [string, Record<string, unknown>][] = [
    ["0199a1b2-0000-7000-8000-0000000007a1", { tool: "regression_trend", points: [at(-60, 182), at(-1, 184)] }],
    ["0199a1b2-0000-7000-8000-0000000007a2", { tool: "anchored_vwap", points: [at(-80, 182)] }],
    ["0199a1b2-0000-7000-8000-0000000007a3", { tool: "anchored_volume_profile", points: [at(-40, 182)] }],
  ];
  const view = `${chart}/view`;
  return {
    ...tree,
    [view]: { ...(tree[view] as object), profile: true },
    [`${chart}/objects`]: drawings.map(([id]) => ({ id, kind: "drawing", node: `${chart}/objects/${id}` })),
    ...Object.fromEntries(
      drawings.map(([id, payload]) => [`${chart}/objects/${id}`, { label: null, primitive: { kind: "drawing", payload }, style: { color: 0xffdbdbdb, opacity: 1, width: 1, line_style: "solid" } }]),
    ),
  };
}
SCENES.push({
  id: "chart-live-figures",
  title: "Chart: a regression, an anchored VWAP and profile and the Volume Profile over live frames: ticks rebuild nothing and reread no figure; the bar's close rereads them once",
  url: "?view=desk",
  get tree() { return figuresScene(); },
  book: PAPER,
});
SCENES.push({
  id: "chart-live-heikin",
  title: "Chart: Heikin Ashi over live frames: the kernel's bars written in place, a new bar appended, never a rebuild",
  url: "?view=desk",
  get tree() { return renkoScene("heikin"); },
  book: PAPER,
});
SCENES.push({
  id: "chart-heikin-reconnect",
  title: "Chart: Heikin Ashi after a pan-back and a reopened socket: the kernel's series afresh replaces what was held, and a tick lands on its own bar",
  url: "?view=desk",
  get tree() { return renkoScene("heikin"); },
  book: PAPER,
});
// The book's figures are the kernel's (`trading/<acct>/trades`, `…/analytics`, an order's `avg_fill_price` and
// `fees`, a fill's `basis_at_close`). An AMD scale-in closed in two parts at average cost, each fill a dollar's fee, and the
// venue's book (a partial close, a close of an unpriced lot, one of a lot older than the journal).
function avgCostScene(): Tree {
  const tree = deskScene("paper", 0);
  const trading = `trading/${PAPER}`;
  const [bought] = tree[`${trading}/fills`] as { at: number }[];
  const id = (n: number) => `0199a1b2-0000-7000-8000-0000000009${String(n).padStart(2, "0")}`;
  const t = (minutes: number) => bought!.at + minutes * 60;
  const order = (n: number, side: string, qty: string, minutes: number) =>
    ours(id(n), equity("AMD", side, qty, "Market"), "Filled", null, { filled_qty: qty, at_utc: t(minutes), acked_utc: t(minutes), replaced_utc: [], ended_utc: t(minutes) + 1 });
  // A sell at average cost 105 books (price − 105) × qty; the kernel states the lot it met.
  const fill = (n: number, x: number, side: string, qty: string, price: string, minutes: number, realized: string | null) => ({
    id: id(n),
    instrument: { Equity: { symbol: "AMD" } },
    leg: null,
    side,
    qty,
    price,
    at: t(minutes) + 1,
    order_id: `v-91${n}`,
    execution_id: `e-91${n}${x}`,
    fee: "1.00",
    realized,
    source: "BrokerWire",
    closed: realized === null ? null : qty,
    multiplier: realized === null ? null : "1",
  });
  const rows = tree[`${trading}/orders`] as Record<string, unknown>[];
  return {
    ...tree,
    [`${trading}/orders`]: { rows: [order(3, "Sell", "5", 30), order(2, "Sell", "15", 20), order(1, "Buy", "20", 10), ...rows], rows_total: rows.length + 3 },
    [`${trading}/orders?working=1`]: rows,
    [`${trading}/fills`]: [
      ...(tree[`${trading}/fills`] as unknown[]),
      fill(1, 1, "Buy", "10", "100.00", 10, null),
      fill(1, 2, "Buy", "10", "110.00", 10, null),
      fill(2, 1, "Sell", "15", "120.00", 20, "225"),
      fill(3, 1, "Sell", "5", "115.00", 30, "50"),
    ],
  };
}
/** `venueHeldScene` with the NVDA sell stated as the kernel closes it: 3 off a lot it holds no price for. */
function venueBookScene(): Tree {
  const tree = venueHeldScene();
  const fills = `trading/${PAPER}/fills`;
  return { ...tree, [fills]: (tree[fills] as { execution_id: string }[]).map((f) => (f.execution_id === "e-8003" ? { ...f, closed: "3" } : f)) };
}
/** `venueHeldScene` with the venue's order naming no instrument: its row carries `item: null`. */
function venueNoItemScene(): Tree {
  const tree = venueHeldScene();
  const orders = `trading/${PAPER}/orders`;
  return { ...tree, [orders]: (tree[orders] as { venue_held?: boolean }[]).map((o) => (o.venue_held ? { ...o, symbol: "NQ CAL", item: null } : o)) };
}
SCENES.push(
  withBook({
    id: "book-venue-no-item",
    title: "The venue's order naming no instrument, right-clicked on the Orders tab: Cancel order stays, Create new order… is disabled and its tooltip says why",
    url: "?view=desk",
    get tree() { return venueNoItemScene(); },
    book: PAPER,
    settings: tradingOpen("orders"),
    click: { at: ".tp-chip:has-text('NQ CAL')", button: "right" },
  }),
  withBook({ id: "book-avg-trades", title: "Trade history over an AMD scale-in closed in two parts: one round trip at average cost, entry 105, exit 118.75", url: "?view=desk", get tree() { return avgCostScene(); }, book: PAPER, settings: tradingOpen("trades") }),
  withBook({ id: "book-avg-history", title: "Order history: the AMD buy's fill price its two fills' average, each order's commission its fills' fees", url: "?view=desk", get tree() { return avgCostScene(); }, book: PAPER, settings: tradingOpen("history") }),
  withBook({ id: "book-avg-balance", title: "Balance history: each AMD close names the average cost it met, 105", url: "?view=desk", get tree() { return avgCostScene(); }, book: PAPER, settings: tradingOpen("balance") }),
  withBook({ id: "book-avg-analytics", title: "Analytics over the AMD round trip: one trade, one win", url: "?view=desk", get tree() { return avgCostScene(); }, book: PAPER, settings: tradingOpen("analytics") }),
  withBook({ id: "book-venue-trades", title: "Trade history over the venue's book: MSFT open after its partial close, NVDA's unpriced close, BTC's close of an older lot", url: "?view=desk", get tree() { return venueBookScene(); }, book: PAPER, settings: tradingOpen("trades") }),
  withBook({ id: "book-venue-analytics", title: "Analytics over the venue's book: BTC's close the one priced trade, NVDA's unpriced", url: "?view=desk", get tree() { return venueBookScene(); }, book: PAPER, settings: tradingOpen("analytics") }),
);

SCENES.push({
  id: "close-drawing-bar-shadow",
  title: "Range high's floating bar on the shadow: 0 2px 4px at 40 %, the --menu-drop token, where it wore the menus' deeper drop",
  url: "?view=desk",
  get tree() { return drawingsScene(); },
  book: PAPER,
  press: ["Range high"],
});
SCENES.push({
  id: "close-drawing-price-spin",
  title: "The trendline's Coordinates tab: #1's price field focused wears a spinner, two chevrons at its right that step it a tick",
  url: "?view=desk",
  get tree() { return drawingsScene(); },
  book: PAPER,
  click: { at: [600, 480], button: "right" },
  after: ["Settings…"],
  drag: ['[data-eid="pane.drawing.props"] [role="tab"]:has-text("Coordinates")', [0, 0]],
  drop: true,
  key: "Tab",
});
SCENES.push({
  id: "close-drawing-tab-height",
  title: "The trendline's properties on Coordinates: the dialog its open tab's height, as the (312 there, Style 597), not the tallest tab's",
  url: "?view=desk",
  get tree() { return drawingsScene(); },
  book: PAPER,
  click: { at: [600, 480], button: "right" },
  after: ["Settings…"],
  drag: ['[data-eid="pane.drawing.props"] [role="tab"]:has-text("Coordinates")', [0, 0]],
  drop: true,
});

/** VWAP bound on the kernel's defaults, its catalog row the wire fixture's: the dialog draws what `vwap@1` serves. */
function vwapServed(tree: Tree): Tree {
  const chart = `desk/${DESK}/chart/1`;
  const binding = tree[`${chart}/indicators/0199a1b2-0000-7000-8000-0000000005a2`] as { definition: object };
  return {
    ...tree,
    [`${chart}/indicators/0199a1b2-0000-7000-8000-0000000005a2`]: { ...binding, definition: { ...binding.definition, params: indicator("vwap").indicator.defaults } },
    [`desk/${DESK}/catalog`]: tree[`desk/${DESK}/catalog`] ?? CATALOG,
  };
}
SCENES.push({
  id: "indicator-settings-vwap",
  title: "Indicator settings: VWAP's Inputs in the schema's dialect, its rows (Hide, Anchor Period, Source, Offset, Bands Settings with its three inline checkbox rows, Timeframe, Wait for timeframe closes), bands #2 and #3 greyed",
  url: "?view=desk",
  height: 1000,
  get tree() { return vwapServed(withCustom(boundScene((rows) => smaVwap(rows, null, true)))); },
  book: PAPER,
  hover: '[data-name="VWAP"]',
  press: ["Settings for VWAP"],
});

const STYLES_ID = "0199a1b2-0000-7000-8000-0000000005c1";
/**
 * The SPY chart with one strip holding a binding's output in each of the eleven plot styles, each in its own band
 * over values with a three-bar gap every 23 bars (Histogram above zero, Columns below it, the areas filling down to zero): Line
 * with its Price line, Line with breaks dotted, Step line dashed; and three titled levels, dashed, dotted and solid.
 */
function plotStylesScene(): Tree {
  const tree = spyScene();
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as { rows: Row[]; indicators: unknown[] };
  const n = bars.rows.length;
  // The last bar valued, so the legend reads every output.
  const gap = (i: number) => (i + 5) % 23 >= 10 && (i + 5) % 23 < 13;
  const wave = (base: number, step = false) =>
    Array.from({ length: n }, (_, i) => (gap(i) ? null : step ? Math.round(base + 4 * Math.sin(i / 7)) : base + 3 * Math.sin(i / 6)));
  const meta: Meta = {
    name: "Plot styles",
    definition: "plot_styles@1",
    legend: [],
    levels: [
      { title: "Upper Band", value: 104, color: "#787b86", line: "dashed" },
      { title: "Middle Band", value: 47, color: "#787b8680", line: "dotted" },
      { title: "Lower Band", value: -8, color: "#787b86", line: "solid" },
    ],
    fills: [],
    show: SHOWN,
  };
  const outputs: [PlotStyle, string, (number | null)[], Partial<Plot>?][] = [
    ["histogram", "#2962ff", Array.from({ length: n }, (_, i) => (gap(i) ? null : 2 + 2 * Math.sin(i / 5)))],
    ["columns", "#1fc7a0", Array.from({ length: n }, (_, i) => (gap(i) ? null : -(2 + 2 * Math.cos(i / 5))))],
    ["area", "#00bcd440", wave(12)],
    ["area_breaks", "#ff980040", wave(22)],
    ["line", "#ff4d5e", wave(32), { priceLine: true }],
    ["line_breaks", "#4caf50", wave(42), { line: "dotted" }],
    ["step", "#ffeb3b", wave(52, true), { line: "dashed" }],
    ["step_breaks", "#e91e63", wave(62, true)],
    ["step_diamonds", "#9c27b0", wave(72, true)],
    ["cross", "#ff9800", wave(82)],
    ["circles", "#7e57c2", wave(92)],
  ];
  return {
    ...tree,
    [`${chart}/view`]: { ...(tree[`${chart}/view`] as object), panes: [STACK_MAIN, stackPane([STYLES_ID], 2)] },
    [`${chart}/series`]: {
      ...bars,
      indicators: [
        ...bars.indicators,
        ...outputs.map(([style, color, v, more]): Indicator => ({
          id: STYLES_ID,
          name: style,
          pane: "subplot",
          color: null,
          kind: style === "histogram" || style === "columns" ? "histogram" : "line",
          style,
          meta,
          plot: { title: style, color, offset: 0, width: 1, visible: true, ...more },
          v,
        })),
      ],
    },
    [`${chart}/indicators/${STYLES_ID}`]: {
      id: STYLES_ID,
      node: `${chart}/indicators/${STYLES_ID}`,
      definition: { id: "plot_styles@1", params: {}, source: "Plot styles", pane: "subplot" },
      series: [],
    },
  };
}
SCENES.push(
  {
    id: "indicator-plot-styles",
    title: "Indicators: the eleven plot styles in one strip over gappy values (the joined styles bridge a gap, the break styles leave it), Line's Price line, a dotted and a dashed line, three titled levels dashed, dotted and solid",
    url: "?view=desk",
    height: 1000,
    get tree() { return plotStylesScene(); },
    book: PAPER,
  },
  {
    id: "indicator-settings-rsi-style",
    title: "Indicator settings: RSI's Style, its plot-style menu open: the Price line toggle at its head, then the schema's eleven x-titles in order; the bands by their titles, each with its line style and value field",
    url: "?view=desk",
    height: 1000,
    get tree() { return paneScene([STACK_MAIN, stackPane([RSI_ID])]); },
    book: PAPER,
    dblclick: '.lg-ind .r[data-name="RSI"] .lg-t',
    press: ["Style", "RSI plot style"],
  },
);

/** A Desk's anchored VWAP as `desk/<id>/catalog` lists it: a script's `input.time` with `confirm`, the anchor at it (`custom_schema`). */
const ANCHORED_VWAP_ROW = customRow(
  "anchored_vwap",
  "Anchored VWAP",
  {
    start: { type: "integer", format: "timestamp", description: "UTC milliseconds", title: "Anchor", "x-confirm": true },
    anchor: { type: "string", enum: ["session", "week", "month", "quarter", "year", "decade", "century", "time"], default: "time" },
  },
  [{ name: "vwap", title: "VWAP", kind: "line", color: "" }],
);
const pickTimeTree = (): Tree => {
  const tree = indicatorsScene();
  return { ...tree, ...withCustoms(tree, ANCHORED_VWAP_ROW) };
};
SCENES.push({
  id: "indicator-pick-time",
  title: "Indicators: a custom with a confirm time picked from My scripts closes the dialog and asks for the anchor on the chart, nothing added until the click",
  url: "?view=desk",
  get tree() { return pickTimeTree(); },
  book: PAPER,
  press: ["Indicators", "My scripts", "Anchored VWAP"],
});
SCENES.push({
  id: "indicator-pick-time-clicked",
  title: "Indicators: the anchor picked with a click on the plot adds the custom with its defaults and the clicked bar's open as start, the prompt gone",
  url: "?view=desk",
  get tree() { return pickTimeTree(); },
  book: PAPER,
  press: ["Indicators", "My scripts", "Anchored VWAP"],
  click: { at: [420, 420] },
  // The bar under the click opens Wed 30 Sep '26 10:25 New York, as the crosshair's time tag reads.
});

const GRADIENT_ID = "0199a1b2-0000-7000-8000-0000000005c3";
/**
 * The gradient script (`taji-script/examples/gradient.rs`) in its own pane, as `get/indicators` frames it: `pos` steps -1, 0, 1,
 * 2, 3 by bar, its line and `move`'s columns in `Color::gradient`'s colour (red at and below 0, midway at 1, half-clear blue
 * at and above 2), served as RGBA, and the fill under the line in that colour at alpha 0x33.
 */
function gradientScene(): Tree {
  const tree = deskScene("paper", 0);
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as { rows: Row[]; indicators: Indicator[] };
  const pos = bars.rows.map((_, i) => (i % 5) - 1);
  const words = pos.map((p) => (p <= 0 ? "#ff0000ff" : p === 1 ? "#a90055bf" : "#0000ff80"));
  const fills: Fill[] = [{ between: { plot_at: [0, -1] }, title: "under", colors: [], alpha: 1, computed: true }];
  const meta: Meta = { name: "Gradient", definition: "gradient@1", legend: [], levels: [], fills, show: SHOWN };
  const entry = (name: string, style: PlotStyle, width: number): Indicator => ({
    id: GRADIENT_ID,
    name,
    pane: "subplot",
    color: "#2962ff",
    kind: style === "columns" ? "histogram" : "line",
    style,
    meta,
    plot: { title: name, color: "#2962ff", offset: 0, width, visible: true, computed: true },
    colors: words,
    v: pos,
  });
  return {
    ...tree,
    [`${chart}/view`]: { ...(tree[`${chart}/view`] as object), panes: [STACK_MAIN, stackPane([GRADIENT_ID], 2)] },
    [`${chart}/series`]: {
      ...bars,
      indicators: [...bars.indicators, { ...entry("pos", "line", 2), fillColors: { 0: words.map((w) => w.slice(0, 7) + "33") } }, entry("move", "columns", 1)],
    },
    [`${chart}/indicators/${GRADIENT_ID}`]: { id: GRADIENT_ID, node: `${chart}/indicators/${GRADIENT_ID}`, definition: { id: "gradient@1", params: {}, source: "Gradient", pane: "subplot" }, series: [] },
    ...withCustoms(tree, customRow("gradient", "Gradient", {}, ["pos", "move"].map((name) => ({ name, title: name, kind: name === "pos" ? "line" : "columns", color: "#2962ff", computed: true })), "subplot")),
  };
}
SCENES.push(
  {
    id: "chart-gradient",
    title: "Chart: the gradient script in its own pane: its line and columns coloured per bar by color.from_gradient, red at and below 0, crimson midway, half-clear blue at and above 2, the fill under the line in the same colour at alpha 0x33",
    url: "?view=desk",
    height: 1000,
    get tree() { return gradientScene(); },
    book: PAPER,
  },
  {
    id: "indicator-settings-gradient-style",
    title: "Indicator settings: the gradient script's Style: pos, move and the under fill, each its check and no colour swatch",
    url: "?view=desk",
    height: 1000,
    get tree() { return gradientScene(); },
    book: PAPER,
    dblclick: '.lg-ind .r[data-name="Gradient"] .lg-t',
    press: ["Style"],
  },
);

const DRAWINGS_ID = "0199a1b2-0000-7000-8000-0000000005b4";
/**
 * The opening-range desk with a script drawing every kind on the price, as `get/indicators` frames it: an arrowed line extended
 * right, a dashed one and a two-headed one; bubble, shape and arrow labels, one above its bar, one below, one four bars on the
 * future axis; a boxed range with its text, extended right, and a dashed one; a closed filled polyline and an open one; and a
 * `marker` output, up triangles under the bars that close up three in a row, down triangles over three down.
 */
function drawingsKindsScene(): Tree {
  const tree = boundScene((rows) => [volumeBound(rows)]);
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as { rows: Row[]; indicators: Indicator[] };
  const rows = bars.rows;
  const n = rows.length;
  const at = (k: number) => rows[n + k]!;
  const ahead = (k: number) => at(-1).t + k * (at(-1).t - at(-2).t);
  const line = (a: number, b: number, more: object) => ({ x1: at(a).t, y1: at(a).c, x2: at(b).t, y2: at(b).c, color: "#ff9800", width: 2, style: "solid" as const, extend: "none" as const, ...more });
  const label = (k: number, style: string, more: object = {}) => ({ x: at(k).t, y: at(k).h, text: style, yloc: "price" as const, color: "#2962ff", style, textcolor: "#ffffff", size: "normal" as const, textalign: "center" as const, tooltip: null, ...more });
  const range = rows.slice(n - 60, n - 45);
  const box = (a: number, b: number, more: object) => ({
    left: at(a).t,
    top: Math.max(...range.map((r) => r.h)),
    right: at(b).t,
    bottom: Math.min(...range.map((r) => r.l)),
    border_color: "#1fc7a0",
    border_width: 1,
    border_style: "solid" as const,
    extend: "none" as const,
    bg: "#1fc7a033",
    text: "",
    text_color: "#d1d4dc",
    text_size: "normal" as const,
    text_halign: "center" as const,
    text_valign: "center" as const,
    ...more,
  });
  const poly = (ks: number[], more: object) => ({ points: ks.map((k) => [at(k).t, k % 2 === 0 ? at(k).l : at(k).h] as [number, number]), curved: false, closed: false, line_color: "#ffeb3b", fill_color: null, line_style: "solid" as const, line_width: 2, ...more });
  const drawings = {
    lines: [line(-30, -20, { style: "arrow_right", extend: "right" }), line(-44, -32, { style: "dashed", color: "#e040fb" }), line(-14, -6, { style: "arrow_both", color: "#00bcd4" })],
    labels: [
      label(-56, "label_down"),
      label(-52, "label_up", { y: at(-52).l, color: "#ff4d5e" }),
      label(-48, "label_left", { color: "#1fc7a0" }),
      label(-40, "triangleup", { y: at(-40).l, color: "#1fc7a0" }),
      label(-36, "circle", { color: "#ff9800" }),
      label(-27, "xcross", { color: "#e040fb" }),
      label(-21, "flag", { color: "#ff4d5e" }),
      label(-16, "arrowdown", { color: "#787b86" }),
      label(-10, "abovebar", { style: "label_down", yloc: "abovebar", text: "above\nbar" }),
      label(-4, "belowbar", { style: "label_up", yloc: "belowbar", color: "#1fc7a0", size: "small" }),
      { ...label(-1, "future", { style: "label_down", color: "#ff9800" }), x: ahead(4), y: at(-1).c, off: { x: 4 } },
    ],
    boxes: [box(-60, -45, { extend: "right", text: "Opening range", text_valign: "top" }), box(-38, -28, { border_style: "dashed", border_color: "#2962ff", bg: null, top: at(-33).h + 0.4, bottom: at(-33).l - 0.4 })],
    polylines: [poly([-58, -54, -50, -46], { closed: true, fill_color: "#2962ff26", line_color: "#2962ff" }), poly([-16, -12, -8, -4, 0].map((k) => k - 1), {})],
    tables: [],
    last: at(-1).t,
  };
  const run = (k: number, up: boolean) => k >= 2 && [0, 1, 2].every((j) => (rows[k - j]!.c >= rows[k - j]!.o) === up);
  const meta: Meta = { name: "Drawings", definition: "drawings@1", legend: [], levels: [], fills: [], show: SHOWN, drawings };
  const mark = (name: string, shape: "triangle-up" | "triangle-down", up: boolean, color: string): Indicator => ({
    id: DRAWINGS_ID,
    name,
    pane: "overlay",
    color,
    kind: "line",
    style: "marker",
    meta,
    plot: { title: name, color, offset: 0, width: 1, visible: true, mark: { shape, at: up ? "below" : "above" } },
    v: rows.map((r, k) => (run(k, up) && !run(k - 1, up) ? (up ? r.l : r.h) : null)),
  });
  return {
    ...tree,
    [`${chart}/series`]: { ...bars, indicators: [...bars.indicators, mark("up", "triangle-up", true, "#1fc7a0"), mark("down", "triangle-down", false, "#ff4d5e")] },
    [`${chart}/indicators/${DRAWINGS_ID}`]: { id: DRAWINGS_ID, node: `${chart}/indicators/${DRAWINGS_ID}`, definition: { id: "drawings@1", params: {}, source: "Drawings", pane: "overlay" }, series: [] },
  };
}
SCENES.push({
  id: "chart-script-drawings",
  title: "Chart: a script's every drawing kind on the price: lines with arrows, extend and a dash; bubble, shape and arrow labels, above and below their bars and one on the future axis; boxes with text and extend; a filled closed polyline and an open one; up and down triangle markers",
  url: "?view=desk",
  get tree() { return drawingsKindsScene(); },
  book: PAPER,
});
/** A script table at its top six rows: white, `border_width = 1` in `color.gray`, black text at the default size, middle right. */
function formatTable(): ScriptTable {
  const rows = [
    ["input", "2345678.912", "0.12345", "-0.5"],
    ["#.##", "2345678.91", "0.12", "-0.5"],
    ["#.##%", "234567891.2%", "12.35%", "-50%"],
    ["0.000", "2345678.912", "0.123", "-0.500"],
    ["format.mintick", "2345678.91", "0.12", "-0.50"],
    ["format.percent", "2345678.91%", "0.12%", "-0.50%"],
  ];
  const cells = rows.flatMap((texts, row) => texts.map((text, column) => ({ column, row, text, color: "#000000", bg: null, halign: "center" as const, size: "normal" as const })));
  return { position: "middle_right", columns: 4, rows: rows.length, bg: "#ffffff", frame: null, frame_width: 0, border: "#787b86", cells };
}
SCENES.push({
  id: "chart-table-format",
  title: "Chart: a script's table with its format: four columns, white, 1 px grey borders between cells, black 14 px text 6 px from each cell's edge, at the price pane's middle right",
  url: "?view=desk",
  get tree() { return withDashboard(boundScene((rows) => [volumeBound(rows)]), formatTable()); },
  book: PAPER,
});

const PIVOTS_ID = "0199a1b2-0000-7000-8000-0000000005b9";
/**
 * The opening-range desk with Pivot Points Standard at its defaults, as `get/indicators` frames it: seven hidden plots and its
 * levels in `drawings` as `pivot_point_levels.rs` serves them on these bars, held here as the fake kernel's (no daily bars, so
 * a day's regular-hours bars): 9/30's from 9/29's from its first bar to the next period's, three bars past the last, then
 * 10/1's from 9/30 so far on the future axis, each level labelled "R1 (184.21)" left of its period's first bar.
 */
function pivotsScene(): Tree {
  const tree = boundScene((rows) => [volumeBound(rows)]);
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as { rows: Row[]; indicators: Indicator[] };
  const rows = bars.rows;
  const last = rows.at(-1)!.t;
  const spacing = last - rows.at(-2)!.t;
  const today = rows.findIndex((r) => new Date(r.t * 1000).getUTCDate() !== new Date(rows[0]!.t * 1000).getUTCDate());
  const levels = (day: Row[]) => {
    const [h, l, c] = [Math.max(...day.map((r) => r.h)), Math.min(...day.map((r) => r.l)), day.at(-1)!.c];
    const p = (h + l + c) / 3;
    const range = h - l;
    return [
      ["P", p],
      ["R1", 2 * p - l],
      ["R2", p + range],
      ["R3", h + 2 * (p - l)],
      ["R4", p * 3 + (h - 3 * l)],
      ["R5", p * 4 + (h - 4 * l)],
      ["S1", 2 * p - h],
      ["S2", p - range],
      ["S3", l - 2 * (h - p)],
      ["S4", p * 3 - (3 * h - l)],
      ["S5", p * 4 - (4 * h - l)],
    ] as [string, number][];
  };
  const x = (off: number) => last + off * spacing;
  // The current period's lines end where the next's begin: the bars 9/29 had past those 9/30 has, plus one.
  const end = today - (rows.length - today) + 1;
  const set = (of: [string, number][], x1: number, x2: number, off: { x1?: number; x2?: number }) => ({
    lines: of.map(([, y]) => ({ x1, y1: y, x2, y2: y, color: "#fb8c00", width: 1, style: "solid" as const, extend: "none" as const, off })),
    labels: of.map(([name, y]) => ({ x: x1, y, text: `${name} (${y.toFixed(2)})`, yloc: "price" as const, color: "#00000000", style: "label_right", textcolor: "#fb8c00", size: "normal" as const, textalign: "center" as const, tooltip: null, ...(off.x1 ? { off: { x: off.x1 } } : {}) })),
  });
  const now = set(levels(rows.slice(0, today)), rows[today]!.t, x(end), { x2: end });
  const next = set(levels(rows.slice(today)), x(end), x(end + today), { x1: end, x2: end + today });
  const drawings = { lines: [...now.lines, ...next.lines], labels: [...now.labels, ...next.labels], boxes: [], polylines: [], tables: [], last };
  const meta: Meta = { name: "Pivots", definition: "pivot_point_levels@1", legend: [{ text: "Traditional", key: "kind" }, { text: "Auto", key: "anchor" }], levels: [], fills: [], show: SHOWN, drawings };
  const plots = indicator("pivot_point_levels").indicator.plots!.map((plot, k): Indicator => ({
    id: PIVOTS_ID,
    name: plot.title,
    pane: "overlay",
    color: plot.color,
    kind: "line",
    meta,
    plot: { title: plot.title, color: plot.color, offset: 0, width: 1, visible: false },
    v: rows.map((_, i) => (i < today ? null : now.lines[[0, 1, 2, 3, 6, 7, 8][k]!]!.y1)),
  }));
  return {
    ...tree,
    [`${chart}/series`]: { ...bars, indicators: [...bars.indicators, ...plots] },
    [`${chart}/indicators/${PIVOTS_ID}`]: { id: PIVOTS_ID, node: `${chart}/indicators/${PIVOTS_ID}`, definition: { id: "pivot_point_levels@1", params: {}, source: "Pivots", pane: "overlay" }, series: [] },
  };
}
SCENES.push({
  id: "chart-pivots",
  title: "Chart: Pivot Points Standard at its defaults: 9/30's eleven levels from 9/29, labelled \"R1 (184.21)\" left of the period's first bar and running three bars past the last, then 10/1's from 9/30 so far on the future axis",
  url: "?view=desk",
  get tree() { return pivotsScene(); },
  book: PAPER,
});
/** A script table per place holding "Ag 123" at every size.* (a red frame 3 px wide, none, mixed heights in one row), a label and a box per size. */
function sizesScene(): Tree {
  const tree = withDashboard(boundScene((rows) => [volumeBound(rows)]));
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as { rows: Row[]; indicators: Indicator[] };
  const rows = bars.rows;
  const n = rows.length;
  const at = (k: number) => rows[n + k]!;
  const SIZES = ["tiny", "small", "normal", "large", "huge"] as const;
  const cell = (row: number, column: number, size: (typeof SIZES)[number]) => ({ column, row, text: "Ag 123", color: "#000000", bg: "#ffffff", halign: "center" as const, size });
  const table = (position: ScriptTable["position"], columns: number, rowCount: number, frame_width: number, cells: ScriptTable["cells"]): ScriptTable => ({ position, columns, rows: rowCount, bg: null, frame: "#ff4d5e", frame_width, border: "#2962ff", cells });
  const shown = rows.slice(n - 90);
  const [top, bottom] = [Math.max(...shown.map((r) => r.h)), Math.min(...shown.map((r) => r.l))];
  const label = (k: number, size: string, y: number) => ({ x: at(k).t, y, text: "Ag 123", yloc: "price" as const, color: "#ffffff", style: "label_up", textcolor: "#000000", size: size as "tiny", textalign: "center" as const, tooltip: null });
  const box = (a: number, size: string, hi: number, lo: number) => ({
    left: at(a).t,
    top: hi,
    right: at(a + 20).t,
    bottom: lo,
    border_color: "#2962ff",
    border_width: 1,
    border_style: "solid" as const,
    extend: "none" as const,
    bg: "#ffffff",
    text: "Ag 123",
    text_color: "#000000",
    text_size: size as "tiny",
    text_halign: "center" as const,
    text_valign: "center" as const,
  });
  const step = (top - bottom) / 8;
  const drawings = {
    lines: [],
    labels: [...SIZES, "auto"].map((size, k) => label([-94, -83, -72, -58, -40, -24][k]!, size, bottom + 2 * step)),
    boxes: [...SIZES, "auto"].map((size, k) => box(-128 + k * 21, size, top - 0.5 * step, top - 2.5 * step)),
    polylines: [],
    tables: [
      table("top_right", 5, 1, 3, SIZES.map((size, k) => cell(0, k, size))),
      table("middle_left", 1, 5, 0, SIZES.map((size, k) => cell(k, 0, size))),
      table("bottom_right", 5, 1, 0, SIZES.map((size, k) => cell(0, k, size))),
    ],
    last: at(-1).t,
  };
  const entry = bars.indicators.find((one) => one.id === DASHBOARD_ID)!;
  return { ...tree, [`${chart}/series`]: { ...bars, indicators: bars.indicators.map((one) => (one === entry ? { ...entry, meta: { ...entry.meta!, drawings } } : one)) } };
}
SCENES.push({
  id: "chart-sizes",
  title: "Chart: a script's text at the sizes: tables at tiny to huge with a 3 px red frame, none, and mixed heights in a row; a label and a box at each size and auto",
  url: "?view=desk",
  get tree() { return sizesScene(); },
  book: PAPER,
});

// The Favorite indicators caret's popover and a template applying all or nothing.
const TEN_STARS = ["rsi", "aroon", "ema", "sma", "macd", "cci", "stoch_rsi", "supertrend", "volume", "atr"];
SCENES.push(
  templatesScene("indicator-templates", "The caret's Templates tab with one template saved: Save, Recently used, Open template…", { settings: MY_TEMPLATE, press: [CARET, "Templates"] }),
  templatesScene("indicator-templates-refused", "A template whose first binding the kernel refuses: its line under the toolbar, the chart's indicators untouched", {
    settings: MY_TEMPLATE,
    press: OPEN_TEMPLATES,
    click: { at: [700, 321] },
    answers: { [`desk/${DESK}/chart/1/add_indicator`]: { status: 400, body: { error: "bad_ask", reason: "unknown indicator" } } },
  }),
  templatesScene("spy-indfav", "The caret's Indicators tab with ten favourites", { settings: { "taji.indicators.favorites": TEN_STARS }, press: [CARET] }),
);

// A script's drawings for accuracy.
const REACH_ID = "0199a1b2-0000-7000-8000-0000000005c0";
/**
 * One script on the price holding: a bgcolor behind the volume columns; vertical lines a hundredth tall extended up, down and both; curved
 * polylines, open and closed; boxes with `auto` text extended right and left; a label of 420 characters, wider than the atlas page; and
 * tables of proportional digits over the volume columns and the candles, which the plot draws over.
 */
function scriptReachScene(): Tree {
  const tree = boundScene((rows) => [volumeBound(rows)]);
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as { rows: Row[]; indicators: Indicator[] };
  const { rows } = bars;
  const n = rows.length;
  const at = (k: number) => rows[n + k]!;
  const shown = rows.slice(n - 90);
  const [top, bottom] = [Math.max(...shown.map((r) => r.h)), Math.min(...shown.map((r) => r.l))];
  const step = (top - bottom) / 8;
  const line = (k: number, extend: "left" | "right" | "both", color: string) => ({ x1: at(k).t, y1: at(k).c, x2: at(k).t, y2: at(k).c + 0.01, color, width: 1, style: "solid" as const, extend });
  const box = (a: number, b: number, extend: "left" | "right", hi: number, lo: number) => ({
    left: at(a).t,
    top: hi,
    right: at(b).t,
    bottom: lo,
    border_color: "#1fc7a0",
    border_width: 1,
    border_style: "solid" as const,
    extend,
    bg: "#1fc7a033",
    text: "Auto fit",
    text_color: "#d1d4dc",
    text_size: "auto" as const,
    text_halign: "center" as const,
    text_valign: "center" as const,
  });
  const poly = (ks: number[], more: object) => ({ points: ks.map((k, j) => [at(k).t, j % 2 === 0 ? bottom + 2 * step : bottom + 4 * step] as [number, number]), curved: true, closed: false, line_color: "#ffeb3b", fill_color: null, line_style: "solid" as const, line_width: 2, ...more });
  const cell = (row: number, text: string) => ({ column: 0, row, text, color: "#000000", bg: "#ffffff", halign: "right" as const, size: "normal" as const });
  const table = (position: ScriptTable["position"]): ScriptTable => ({ position, columns: 1, rows: 3, bg: null, frame: null, frame_width: 0, border: "#787b86", cells: [cell(0, "1111.11"), cell(1, "0000.00"), cell(2, "8888.88")] });
  const drawings = {
    lines: [line(-70, "both", "#ff9800"), line(-64, "right", "#e040fb"), line(-58, "left", "#00bcd4")],
    labels: [{ x: at(-40).t, y: top - 0.5 * step, text: "0123456789".repeat(42), yloc: "price" as const, color: "#2962ff", style: "label_down", textcolor: "#ffffff", size: "normal" as const, textalign: "center" as const, tooltip: null }],
    boxes: [box(-52, -42, "right", top - 1.5 * step, top - 3.5 * step), box(-30, -22, "left", top - 4.5 * step, top - 6.5 * step)],
    polylines: [poly([-110, -104, -98, -92, -86], {}), poly([-16, -10, -4, -1], { closed: true, fill_color: "#2962ff26", line_color: "#2962ff" })],
    tables: [table("bottom_left"), table("bottom_right"), table("middle_right")],
    last: at(-1).t,
  };
  const tint = "#2962ff55";
  const meta: Meta = { name: "Reach", definition: "reach@1", legend: [], levels: [], fills: [], show: SHOWN, drawings };
  const entry: Indicator = {
    id: REACH_ID,
    name: "bg",
    pane: "overlay",
    color: null,
    kind: "line",
    style: "bgcolor",
    meta,
    plot: { title: "bg", color: "", colors: [tint], offset: 0, width: 1, visible: true },
    colors: rows.map((_, i) => (i % 24 < 12 ? tint : null)),
    v: rows.map((_, i) => (i % 24 < 12 ? 1 : null)),
  };
  return {
    ...tree,
    [`${chart}/series`]: { ...bars, indicators: [...bars.indicators, entry] },
    [`${chart}/indicators/${REACH_ID}`]: { id: REACH_ID, node: `${chart}/indicators/${REACH_ID}`, definition: { id: "reach@1", params: {}, source: "Reach", pane: "overlay" }, series: ["bg"] },
  };
}
SCENES.push({
  id: "chart-script-reach",
  title: "Chart: a script's bgcolor behind the volume columns; upright lines a hundredth tall extended to the pane's edges; curved polylines, open and closed; auto-text boxes extended right and left; a 420-character label; proportional-digit tables under the candles and volume",
  url: "?view=desk",
  get tree() { return scriptReachScene(); },
  book: PAPER,
});

/** AAPL 1m across 2016-01-04: the last 85 minutes of 2015-12-31 from TradeStation, then Alpaca's from its first bar at the open (14:30 UTC) to 10:15 ET, five minutes of Alpaca's missing at 9:50. */
function segmentsScene(): Tree {
  const at = (day: number, hour: number, minute: number) => Date.UTC(day === 31 ? 2015 : 2016, day === 31 ? 11 : 0, day, hour, minute) / 1000;
  const [seam, hole, end] = [at(4, 14, 30), [at(4, 14, 50), at(4, 14, 55)] as const, at(4, 15, 15)];
  const minutes = (from: number, to: number) => Array.from({ length: (to - from) / 60 }, (_, i) => from + i * 60);
  const close = (t: number) => (t < seam ? 105.9 - (0.6 * (t - at(31, 19, 35))) / 5100 : 102.7 + (1.9 * (t - seam)) / 2700) + 0.28 * Math.sin(t / 900) + 0.1 * Math.sin(t / 60 / 1.7);
  const rows: Row[] = [...minutes(at(31, 19, 35), at(31, 21, 0)), ...minutes(seam, end).filter((t) => t < hole[0] || t >= hole[1])].map((t, i) => {
    const [o, c] = [Number(close(t === seam ? t : t - 60).toFixed(2)), Number(close(t).toFixed(2))];
    const reach = 0.03 + 0.03 * Math.abs(Math.sin(i * 0.9));
    return { t, o, h: Number((Math.max(o, c) + reach).toFixed(2)), l: Number((Math.min(o, c) - reach).toFixed(2)), c, v: 9_000 + ((i * 7919) % 31_000) };
  });
  const tree = chartScene("AAPL", "1m", rows, EQUITY, []);
  const chart = `desk/${DESK}/chart/1`;
  return {
    ...tree,
    [`${chart}/series`]: {
      ...(tree[`${chart}/series`] as object),
      source: "alpaca",
      liveness: "historical",
      delay_s: null,
      last_tick_utc: null,
      session: "regular",
      segments: [
        { provider: "tradestation", from_utc: rows[0]!.t, to_utc: seam },
        { provider: "alpaca", from_utc: seam, to_utc: end },
      ],
      gaps: [[hole[0], hole[1]]],
    },
    "data/liveness": { state: "none", last_tick_utc: null, upstreams: [] },
  };
}
SCENES.push({
  id: "chart-segments",
  title: "Chart: AAPL 1m across 2016-01-04, TradeStation's bars before the open and Alpaca's after, five minutes no source has; the status card names both and the gap",
  url: "?view=desk",
  get tree() { return segmentsScene(); },
  book: PAPER,
  now: Date.UTC(2016, 0, 4, 15, 16) / 1000,
  press: ["Market"],
});

// SEC filings scenes (filings.ts, secdepth.ts, ownership.ts, holdings.ts): a fictional company charted, listed and detailed.
const SEC_KIT: Kit = { book: PAPER, desk: DESK, base: (symbol, name) => ({ ...eventsScene(symbol, "D", false), [`desk/${DESK}/watchlist`]: { ...watchlist, rows: [section("Stocks"), quoted(LISTED[0]!, symbol, 262.4, 3.1)] }, [`get/details?symbols=equity:${symbol}`]: details(symbol, { name, kind: "stock", exchange: "NASDAQ" }, { market_cap: "20000000000" }) }) };
// A page opened from Details' Metrics menu presses it in the Details pane; a scene opening on "Financials" lays that pane instead.
SCENES.push(
  ...[...filingScenes(SEC_KIT), ...secDepthScenes(SEC_KIT), ...ownershipScenes(SEC_KIT), ...holdingsScenes(SEC_KIT)].map((scene) =>
    scene.press?.[0] === "Metrics"
      ? withPanes(scene, ["watchlist", "details"])
      : scene.press?.[0] === "Financials"
        ? withPanes({ ...scene, press: scene.press.slice(1) }, ["financials"])
        : scene,
  ),
);
SCENES.push(...pluginScenes(BASE, CONNECTIONS));

// The refusals and pending figures (the stall gate's refused and stalled modes, `ui/mock/app/stall.ts`).
const PAST_LAYOUT = "^(?!(?:desks$|link$|desk\\/[^\\/]+\\/layouts?$|ui\\/settings$|plugins$))";
SCENES.push(
  withBook({ id: "trading-stalled", title: "The book pane before `ui` and its books answer: the figures blank, the tabs' heads over no rows, no empty line", url: "?view=desk", get tree() { return watchlistScene(); }, book: PAPER, settings: tradingOpen("positions"), stall: { [`/${PAST_LAYOUT}/`]: Infinity } }),
  withBook({ id: "trading-refused", title: "The book pane when `ui` is refused: the kernel's words in the figures' strip, the heads over no rows", url: "?view=desk", get tree() { return watchlistScene(); }, book: PAPER, settings: tradingOpen("positions"), refuse: "^ui$" }),
  panelAt("alertspanel-refused", "The Alerts pane when the desk's alerts are refused: Alerts | Log over the kernel's words", { refuse: "^desk/[^/]+/watches$" }),
  { id: "agent-agents-refused", title: "The AI Agent when its agent list is refused: its sentence over the kernel's words", url: "?view=desk", get tree() { return { ...axisScene(TICKER), "agent/adapters": AGENTS }; }, book: PAPER, settings: { "taji.agent": "float" }, refuse: "^agent/adapters$" },
  { id: "symbol-info-refused", title: "Symbol info when SPY's details are refused: the kernel's words in the groups' place, the session bar beneath", url: "?view=desk", get tree() { return axisScene(TICKER); }, book: PAPER, hover: '[data-eid="pane.legend.identity"]', press: ["More for SPY", "Symbol info…"], refuse: "get/details" },
  { id: "chart-view-refused", title: "A chart whose view is refused: the pane says Taji could not read this chart and the kernel's line", url: "?view=desk", get tree() { return watchlistScene(); }, book: PAPER, refuse: "desk/[^/]+/chart(/\\d+)?/view$" },
  advancedScene("advanced-details-refused", "The Advanced view when every details read is refused: each row's name says the kernel's words, its market cap and ratios blank", { refuse: "get/details" }),
  detailsScene("details-row-refused", "AAPL's Details when its details read is refused: the kernel's words under the symbol, the session's volume without its 30-day average", ["Volume"], { refuse: "get/details" }),
);

// Rate limits: the legend's chip and its card, off the bars' `draws`, `providers` and `pin`
// and `link/rate_limits`. Quotas are the vendor docs': Alpaca's 200 a minute per host and 1,000 on the clock, Databento's
// 100 a second held 60 s on a 429, Massive unbounded on a subscribed class, Robinhood unpublished.
const ALPACA_KEY = "000011";
const rate = (name: string, draws: string[], used: number, quota: number | null, more: Partial<Limit> = {}): Limit => ({
  name,
  kind: "rate",
  draws,
  used,
  quota,
  window_s: 60,
  basis: "venue",
  frees_utc: null,
  clears_utc: null,
  held_until_utc: null,
  debt: 0,
  ...more,
});
const alpacaLogin = (data: number, trading = 4, more: Partial<Limit> = {}): Login => ({
  provider: "alpaca",
  login: ALPACA_KEY,
  limits: [
    rate("data", ["bars", "quotes"], data, 200, { clears_utc: NOW + 42, frees_utc: data >= 200 ? NOW + 1 : null, ...more }),
    rate("trading", ["orders", "account"], trading, 200, { clears_utc: NOW + 51, frees_utc: trading >= 200 ? NOW + 1 : null }),
    rate("clock", ["clock"], 2, 1000, { clears_utc: NOW + 33 }),
  ],
});
const databentoLogin = (used: number, held = false): Login => ({
  provider: "databento",
  login: "process",
  limits: [rate("data", ["bars"], used, 100, { window_s: 1, basis: "published", clears_utc: NOW + 1, held_until_utc: held ? NOW + 60 : null })],
});
const drawsOf = (...logins: Login[]): Draw[] => logins.map(({ provider, login }) => ({ provider, login, limit: "data" }));
const CANDIDATES: Candidate[] = [
  { provider: "alpaca", serves: true, tier: "realtime", basis: "split" },
  { provider: "databento", serves: true, tier: "realtime", basis: "raw" },
  { provider: "massive", serves: false, tier: "realtime", basis: "split", reason: "not_linked" },
];
/** SPY 5m on `status`'s bars served by `serving` in turn, an equal share of its rows each, the pane pinned to `pin`, every
 *  login's limits `logins`. */
function limitsScene(status: Partial<BarsNode>, logins: Login[], pin: string | null = null, serving = [status.source ?? "alpaca"]): Tree {
  const tree = bottomScene(status.source ?? "alpaca");
  const [bars, view] = [`desk/${DESK}/chart/1/series`, `desk/${DESK}/chart/1/view`];
  const rows = (tree[bars] as BarsNode).rows!;
  const at = (i: number) => (i === serving.length ? rows.at(-1)!.t + 300 : rows[Math.floor((rows.length * i) / serving.length)]!.t);
  const segments = serving.map((provider, i) => ({ provider, from_utc: at(i), to_utc: at(i + 1) }));
  return { ...tree, [bars]: { ...(tree[bars] as object), liveness: "live", providers: CANDIDATES, segments, ...status }, [view]: { ...(tree[view] as object), pin }, "link/rate_limits": { logins } };
}
const CHIP = { at: '[data-eid="pane.legend.limits.chip"]' };
SCENES.push(
  (() => {
    const alpaca = alpacaLogin(24);
    return { id: "limits-quiet", title: "The legend's rate-limit chip at rest: Alpaca answering SPY 5m, its data limit 24 of 200 used, 12%", url: "?view=desk", get tree() { return limitsScene({ draws: drawsOf(alpaca) }, [alpaca]); }, book: PAPER };
  })(),
  (() => {
    const [alpaca, databento] = [alpacaLogin(200), databentoLogin(12)];
    const tree = limitsScene({ source: "databento", draws: drawsOf(alpaca, databento) }, [alpaca, databento], null, ["alpaca", "databento"]);
    return { id: "limits-fell-through", title: "Alpaca's data limit full, the chart fell through to Databento: the chip Databento 12%, the card Alpaca's Data 100% clearing in 0:42", url: "?view=desk", tree, book: PAPER, click: CHIP };
  })(),
  (() => {
    const [alpaca, databento] = [alpacaLogin(200), databentoLogin(100, true)];
    const tree = limitsScene({ draws: drawsOf(databento, alpaca) }, [alpaca, databento], null, ["databento", "alpaca"]);
    return { id: "limits-all-held", title: "Every candidate limited: the chip Alpaca 100% · 0:42 to its data limit clearing, Databento held by the venue for 1:00", url: "?view=desk", tree, book: PAPER, click: CHIP };
  })(),
  (() => {
    const alpaca = alpacaLogin(200, 4, { held_until_utc: NOW + 75 });
    return {
      id: "limits-pinned",
      title: "The chart pinned to Alpaca while the venue holds it: the pin glyph, 100% and the hold's countdown, nothing falls through; the source list open, Alpaca picked, Massive not linked",
      url: "?view=desk",
      get tree() { return limitsScene({ draws: drawsOf(alpaca) }, [alpaca, databentoLogin(3)], "alpaca"); },
      book: PAPER,
      // The chip by the words that hold: its countdown runs on the page's clock through the settle before the press.
      press: ["Alpaca 100%", "Source"],
    };
  })(),
  {
    id: "limits-no-limit",
    title: "The chart pinned to Yahoo Finance, which states no rate limit: the chip names it with the pin glyph and no meter; its card holds the Source switch",
    url: "?view=desk",
    get tree() { return limitsScene({ source: "yahoo", draws: [], providers: [{ provider: "yahoo", serves: true, tier: "delayed", basis: "split" }, ...CANDIDATES] }, [], "yahoo"); },
    book: PAPER,
    click: CHIP,
  },
  (() => {
    const massive: Login = { provider: "massive", login: "00006", limits: [rate("data", ["bars", "quotes"], 42, null, { basis: "unbounded" })] };
    return {
      id: "limits-unknown",
      title: "Massive with no quota known: the chip 42 req/min and its basis word, no meter",
      url: "?view=desk",
      get tree() { return limitsScene({ source: "massive", draws: drawsOf(massive), providers: [{ provider: "massive", serves: true, tier: "realtime", basis: "split" }, ...CANDIDATES.slice(0, 2)] }, [massive]); },
      book: PAPER,
      click: CHIP,
    };
  })(),
  (() => {
    const robinhood: Login = {
      provider: "robinhood-agentic",
      login: "00008",
      limits: [
        rate("data", ["bars", "quotes"], 96, null, { basis: "unbounded" }),
        rate("trading", ["orders", "account"], 3, null, { basis: "unbounded" }),
        { ...rate("bar_streams", ["bars"], 10, 10, { basis: "published" }), kind: "cap", window_s: null },
      ],
    };
    return {
      id: "limits-slots-full",
      title: "Robinhood's bar streams at their cap, 10 of 10 open: the chip Robinhood 100%, no countdown",
      url: "?view=desk",
      get tree() { return limitsScene(
        { source: "robinhood-agentic", draws: [...drawsOf(robinhood), { provider: "robinhood-agentic", login: "00008", limit: "bar_streams" }], providers: [{ provider: "robinhood-agentic", serves: true, tier: "realtime", basis: "split" }, ...CANDIDATES] },
        [robinhood],
      ); },
      book: PAPER,
      click: CHIP,
    };
  })(),
  (() => {
    const web: Login = {
      provider: "robinhood-agentic",
      login: "00003",
      limits: [rate("data", ["quotes", "chains", "reference"], 6, 32, { window_s: 1, basis: "published", clears_utc: NOW + 1 }), { ...rate("stream", ["bars", "quotes", "trades", "depth"], 12, null, { basis: "unbounded" }), kind: "symbols", window_s: null }],
    };
    const draws = [...drawsOf(web), { provider: "robinhood-agentic", login: "00003", limit: "stream" }];
    return {
      id: "limits-stream-symbols",
      title: "Robinhood's one md socket carrying 12 symbols: the card's Stream · 12 symbols with no meter, its data limit 6 of 32 a second",
      url: "?view=desk",
      get tree() { return limitsScene({ source: "robinhood-agentic", draws, providers: [{ provider: "robinhood-agentic", serves: true, tier: "realtime", basis: "split-spinoff" }, ...CANDIDATES] }, [web]); },
      book: PAPER,
      click: CHIP,
    };
  })(),
  (() => {
    const alpaca = alpacaLogin(30, 190);
    return { id: "limits-trading-tight", title: "Alpaca's trading limit near its quota in the card, 190 of 200, while the chart's data limit reads 15%", url: "?view=desk", get tree() { return limitsScene({ draws: drawsOf(alpaca) }, [alpaca]); }, book: PAPER, click: CHIP };
  })(),
  (() => {
    const robinhood: Login = {
      provider: "robinhood-agentic",
      login: "00008",
      limits: [
        rate("data", ["bars", "quotes"], 4, 10, { window_s: 1, basis: "published", clears_utc: NOW + 1 }),
        rate("account", ["orders", "account"], 9, 60, { basis: "learned", clears_utc: NOW + 38 }),
        { ...rate("bar_streams", ["bars"], 7, 10, { basis: "published" }), kind: "cap", window_s: null },
        { ...rate("quote_streams", ["quotes"], 38, 100, { basis: "published" }), kind: "cap", window_s: null },
      ],
    };
    const alpaca = alpacaLogin(150);
    const draws = [...drawsOf(robinhood, alpaca), { provider: "robinhood-agentic", login: "00008", limit: "bar_streams" }];
    const tree = limitsScene({ source: "robinhood-agentic", draws, providers: [{ provider: "robinhood-agentic", serves: true, tier: "realtime", basis: "split" }, ...CANDIDATES] }, [robinhood, alpaca], null, ["alpaca", "yahoo", "robinhood-agentic"]);
    const bars = tree[`desk/${DESK}/chart/1/series`] as BarsNode;
    bars.gaps = [[bars.rows![92]!.t, bars.rows![101]!.t]];
    return {
      id: "limits-provenance",
      title: "Who served SPY 5m: Alpaca, then Yahoo Finance with a gap no source has, then Robinhood live; Robinhood's per-second data, account and two caps, Alpaca's per-minute scopes clearing",
      url: "?view=desk",
      tree,
      book: PAPER,
      click: CHIP,
    };
  })(),
);

// ── The chart pane over the book (accounts mockups Briefs B and C): the toolbar's book chip and its popover, the chart's
// positions from every account (a merged line opening into its legs) and orders tagged by account, the book pane's
// scope switch. The four live accounts are `liveBook.ts`'s (imported with the Accounts page's block below); the
// kernel's own book over them is stated. ──

/** The desk's AAPL 5m session scaled to close at `close`: a chart of another symbol at its own price. */
function scaledBars(rows: Row[], close: number): Row[] {
  const k = close / 185.22;
  const at = (p: number) => Number((p * k).toFixed(2));
  return rows.map((row) => ({ ...row, o: at(row.o), h: at(row.h), l: at(row.l), c: at(row.c) }));
}

/** The live desk charting `symbol` over the sim row and `rows` of the four live accounts, each row's own nodes; with all
 *  four the kernel's own book over them (`trading-book.json`), else the fake kernel's off the rows. */
function bookDeskScene(symbol = "AMD", rows: AccountRow[] = liveRows() as unknown as AccountRow[], close?: number): Tree {
  const tree = deskScene("live", 0);
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as BarsNode;
  const mark = close ?? Number(LIVE_BOOK.positions.find((one) => one.symbol === symbol)?.mark ?? 185.22);
  const scaled = scaledBars(bars.rows ?? [], mark);
  const layout = tree[`desk/${DESK}/layout`] as LayoutNode;
  const sealed = (provider: string, method: string) => ({ provider, method, source: "vault", sealed: { paper: false, live: true }, tier: null, plans: false });
  const all = rows.length === LIVE_BOOK.accounts.length;
  return {
    ...tree,
    link: linkWith({
      accounts: [clone(ROWS[0]!), ...rows],
      venues: { ibkr: sealed("ibkr", "gateway"), "robinhood-agentic": sealed("robinhood-agentic", "oauth"), schwab: sealed("schwab", "oauth"), tradovate: sealed("tradovate", "password") },
    }),
    ...liveNodes(),
    ...(all ? { "trading/book?stage=live": clone(LIVE_BOOK) } : {}),
    [`desk/${DESK}/layout`]: { ...layout, panes: layout.panes.map((pane) => ({ ...pane, symbol })) },
    [`${chart}/view`]: {
      ...(tree[`${chart}/view`] as object),
      symbol,
      price_range: { low: String(Math.min(...scaled.map((r) => r.l))), high: String(Math.max(...scaled.map((r) => r.h))) },
    },
    [`${chart}/series`]: { ...bars, rows: scaled, instrument: wireSpec(EQUITY, `equity:${symbol}`) },
  };
}
const SYMBOL_OPEN = { "taji.trading.scope": "symbol" };
/** The ✕ of IBKR's leg and of its held row, named by its account's alias in the book fixture. */
const CLOSE_IBKR = `Close at ${LIVE_BOOK.accounts.find((one) => one.id === IBKR)!.alias}`;

/** `bookDeskScene` with a bracket staged on `account`: a 100.40 AMD buy limit, a 103.40 target and a 98.90 stop, AMD at 101.00. */
function bookTicketScene(account: string): Tree {
  const tree = bookDeskScene();
  const row = LIVE_BOOK.accounts.find((one) => one.id === account)!;
  return {
    ...tree,
    [`trading/${account}/ticket`]: {
      staged: true,
      rev: SHOWN_REV,
      header: "AMD · Buy limit",
      class: "Equity",
      prices: { entry: "100.40", ...priced(100.4, [{ take: "103.40", stop: "98.90", qty: "100" }], 100, shares(Number(row.equity))), funds_pct: "10.04" },
      order_type: "limit",
      trail: null,
      route: { account, alias: row.alias, live: true, rule: "auto", why: "lowest fee: $0 on this order", fee: "0" },
      stats: [
        { label: "Quantity", value: "100 shares", basis: "the clip, 100 shares" },
        { label: "Risk to stop", value: "$150.00", basis: "100 shares × 1.50 per share to stop 98.90" },
        { label: "Reward to take", value: "$300.00", basis: "100 shares × 3.00 per share to take 103.40" },
        { label: "Notional", value: "$10,100.00", basis: "100 shares × the 101.00 you saw" },
      ],
      disposition: { chip: "ADVISORY · CLEAR", tone: "ok", note: "100 shares, nothing refuses it" },
      drops: null,
      notice: null,
      send: "Send bracket — Buy 100 AMD limit 100.40 · TP 103.40 · SL 98.90",
      can_send: true,
    } satisfies TicketNode,
    [`trading/${account}/draft`]: {
      rev: SHOWN_REV,
      symbol: "AMD",
      price: "100.40",
      spot: "101.00",
      qty: "100",
      side: "Buy",
      order_type: "limit",
      trail: null,
      pairs: [{ take: "103.40", stop: "98.90", qty: "100" }],
      risk_budget: null,
      notional: null,
      tif: "DAY",
      session: "regular",
    } satisfies DraftNode,
  };
}

SCENES.push(
  { id: "book-chip", title: "The toolbar's book chip on Live: 4 accounts, the equity across them, today's P&L and the open risk to stops, the kernel's totals", url: "?view=desk", get tree() { return bookDeskScene(); } },
  {
    id: "book-chip-open",
    title: "The book chip pressed: every live account with its brokerage's mark, equity, today, buying power (Tradovate's margin used) and state; the Total's buying power reads per account; Intelligent routing checked, Connections…, Open Accounts ›",
    url: "?view=desk",
    get tree() { return bookDeskScene(); },
    press: ["Live book"],
  },
  {
    id: "book-chip-routed",
    title: "The book chip with Schwab picked for the ticket: its row checked in the menu, the face still the whole book's and naming no destination",
    url: "?view=desk",
    get tree() { return bookDeskScene(); },
    book: SCHWAB,
    press: ["Live book"],
  },
  {
    id: "ticket-routed",
    title: "The floating ticket with Schwab picked: under its Sell and Buy, one quiet line → Schwab's mark, Schwab ····00004, the full name on its tip",
    url: "?view=desk",
    get tree() { return bookTicketScene(SCHWAB); },
    book: SCHWAB,
    replies: ROUTE(SCHWAB),
  },
  {
    id: "ticket-router",
    title: "The floating ticket under Intelligent routing: under its Sell and Buy, → the route icon and Intelligent routing",
    url: "?view=desk",
    get tree() { return bookTicketScene(IBKR); },
    replies: ROUTE(IBKR),
  },
  {
    id: "ticket-send-confirm",
    title: "The chart's staged AMD buy sent with One-click trading off: the confirm names where it goes, → Schwab ····00004 under the order",
    url: "?view=desk",
    get tree() { return bookTicketScene(SCHWAB); },
    book: SCHWAB,
    replies: ROUTE(SCHWAB),
    press: ["Send buy order"],
  },
  {
    id: "book-chip-paper",
    title: "The book chip on Paper, pressed: Alpaca paper and Taji's sim row in Taji's own mark, the sim's figures blank and the Total naming it as stating no balance",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    press: ["Paper book"],
  },
  {
    id: "book-chip-one",
    title: "The book chip with one live account: Schwab's mark and short name in place of the count, the full name and tail on its tip; a figure that no longer fits leaves under an ellipsis, the camera uncovered",
    url: "?view=desk",
    get tree() { return bookDeskScene("AMD", (liveRows() as unknown as AccountRow[]).filter((row) => row.id === SCHWAB)); },
  },
  { id: "book-chip-stalled", title: "The book chip while the book is unanswered: the count alone, no figure flashing", url: "?view=desk", get tree() { return bookDeskScene(); }, stall: { "trading/book": Infinity } },
  {
    id: "chart-position-accounts",
    title: "AMD held in two accounts: one line, +600 @ 100.00 and its P&L across both, a 2 accounts chip; the IBKR limit and the Schwab stop each tagged with its account",
    url: "?view=desk",
    get tree() { return bookDeskScene(); },
  },
  {
    id: "chart-legs",
    title: "The merged AMD line's 2 accounts chip pressed: Schwab +400 @ 99.00 and IBKR +200 @ 102.00, each with its P&L and its own ✕, and close or flatten acting per account",
    url: "?view=desk",
    get tree() { return bookDeskScene(); },
    click: { at: '[data-eid="ch.pos.legs"]' },
  },
  {
    id: "chart-leg-close",
    title: "IBKR's leg ✕: the Close position dialog naming the account it closes at",
    url: "?view=desk",
    get tree() { return bookDeskScene(); },
    click: { at: '[data-eid="ch.pos.legs"]' },
    after: [CLOSE_IBKR],
  },
  {
    id: "chart-position-other-account",
    title: "NVDA held at IBKR alone while the ticket sends to Schwab: IBKR's own pill and its stop, both tagged IBKR, managed at IBKR",
    url: "?view=desk",
    get tree() { return bookDeskScene("NVDA"); },
    book: SCHWAB,
  },
  {
    id: "chart-position-opposite",
    title: "AMD long 400 at Schwab and short 200 at IBKR: no one average, so each leg draws at its own basis under its account's tag, never neither",
    url: "?view=desk",
    get tree() { return (() => {
      const tree = bookDeskScene();
      // The fake kernel's book off the edited rows: the kernel's own states the long legs.
      delete tree["trading/book?stage=live"];
      const node = tree[`trading/${IBKR}/account`] as { positions: { symbol: string; net: string; unrealized: string | null; pct: string | null; pnl_per_point: string }[] };
      const amd = node.positions.find((one) => one.symbol === "AMD")!;
      // Short at 102.00 marked 101.00: the kernel signs `pct` by the side held, as it does `unrealized`.
      Object.assign(amd, { net: "-200", unrealized: "200", pct: "0.98", pnl_per_point: "-200" });
      return tree;
    })(); },
  },
  withBook({
    id: "panel-symbol",
    title: "The book pane on AMD: net +600, the blended 100.00, unrealized and realized today, 400 of 600 under a stop, Flatten AMD…; held by account, the working orders and today's fills, each naming its account",
    url: "?view=desk",
    get tree() { return bookDeskScene(); },
    settings: SYMBOL_OPEN,
  }),
  withBook({
    id: "panel-symbol-none",
    title: "The book pane on TSLA, held in no live account: one line saying so, today's IBKR fills of it under Today's fills",
    url: "?view=desk",
    get tree() { return bookDeskScene("TSLA", undefined, 249.15); },
    settings: SYMBOL_OPEN,
  }),
  withBook({
    id: "panel-symbol-flatten",
    title: "Flatten AMD…: one confirm listing each account's part, each closed at its own account",
    url: "?view=desk",
    get tree() { return bookDeskScene(); },
    settings: SYMBOL_OPEN,
    press: ["Flatten AMD…"],
  }),
  withBook({
    id: "panel-symbol-close",
    title: "IBKR's held row ✕ on AMD: the Close position dialog, the account it closes at named beneath in full, since the row names it short",
    url: "?view=desk",
    get tree() { return bookDeskScene(); },
    settings: SYMBOL_OPEN,
    press: [CLOSE_IBKR],
  }),
  withBook({
    id: "panel-everything-accounts",
    title: "The book pane on Everything, Positions: every live account's rows, each led by its account's mark and name; the strip the kernel's totals, Available funds per account",
    url: "?view=desk",
    get tree() { return bookDeskScene(); },
    settings: tradingOpen("positions"),
  }),
  withBook({ id: "panel-everything-orders", title: "Everything, Orders: IBKR's AMD limit and NVDA stop, Schwab's seat stop, Tradovate's MNQ stop, each led by its account", url: "?view=desk", get tree() { return bookDeskScene(); }, settings: tradingOpen("orders") }),
  withBook({ id: "panel-everything-trades", title: "Everything, Trade history: each account's round trips under its account", url: "?view=desk", get tree() { return bookDeskScene(); }, settings: tradingOpen("trades") }),
);

// ── The Accounts page (ui/src/accounts/): every linked account of a stage, and one book across them ──
import { IBKR, LIVE_BOOK, LIVE_FILLS, LIVE_TRADES, liveNodes, liveRows, SCHWAB } from "./liveBook";

/** The four live accounts at four brokerages beside the sim row, each row's own nodes, and the kernel's own book over
 *  them (`trading-book.json`); the seat's desk named as the matrix names it. */
function accountsTree(rows: AccountRow[] = liveRows() as unknown as AccountRow[]): Tree {
  const brokerage = (provider: string, method: string) => ({ provider, method, source: "vault", sealed: { paper: false, live: true }, tier: null, plans: false });
  return {
    ...BASE,
    ui: { ...root.ui, stage: "live" },
    desks: clone(root.desks).map((row) => ({ ...row, name: "Momentum" })),
    [`desk/${DESK}`]: { ...clone(desk), name: "Momentum" },
    link: linkWith({
      accounts: [clone(ROWS[0]!), ...rows],
      venues: { ibkr: brokerage("ibkr", "gateway"), "robinhood-agentic": brokerage("robinhood-agentic", "oauth"), schwab: brokerage("schwab", "oauth"), tradovate: brokerage("tradovate", "password") },
    }),
    ...liveNodes(),
  };
}
const ACCOUNTS: Tree = { ...accountsTree(), "trading/book?stage=live": clone(LIVE_BOOK) };

SCENES.push(
  {
    id: "accounts",
    title: "Accounts on Live: the totals (buying power per account), a card per account with its mark, positions by symbol with each account's legs, trade history",
    url: "?view=accounts",
    tree: ACCOUNTS,
    height: 1320,
  },
  {
    id: "accounts-matrix",
    title: "Accounts, the positions turned to Matrix: symbols down, accounts across, each account's equity, today, what it can still spend and its capital to seats; AMD at Schwab picked, and who placed it",
    url: "?view=accounts",
    tree: ACCOUNTS,
    settings: { "taji.accounts.positions": "matrix" },
    click: { at: `[data-eid="accounts.matrix.AMD.${SCHWAB}"]` },
    height: 1320,
  },
  {
    id: "accounts-by-account",
    title: "Accounts, Schwab's card picked: the positions turn to By account, Schwab's legs alone under its mark, the filter chip naming it",
    url: "?view=accounts",
    tree: ACCOUNTS,
    click: { at: `[data-eid="accounts.card.${SCHWAB}"] .ac-card-hit` },
    height: 1320,
  },
  {
    id: "accounts-by-desk",
    title: "Accounts, the positions By desk: the Momentum seat's legs, then you and your agent, then what was placed outside Taji, each group's open and today's P&L",
    url: "?view=accounts",
    tree: ACCOUNTS,
    settings: { "taji.accounts.positions": "desk" },
    height: 1320,
  },
  {
    id: "accounts-paper",
    title: "Accounts on Paper: Taji's sim row in Taji's own mark beside Alpaca paper, the sim stating no balance and left out of the totals by name",
    url: "?view=accounts",
    get tree() { return deskScene("paper", 0); },
    height: 1100,
  },
  {
    id: "accounts-empty",
    title: "Accounts on Live with nothing linked: one line pointing at Connections and the agent",
    url: "?view=accounts",
    get tree() { return { ...BASE, ui: { ...root.ui, stage: "live" }, link: linkWith({ accounts: [clone(ROWS[0]!)], venues: {} }) }; },
  },
  {
    id: "accounts-one",
    title: "Accounts with one live account (Schwab): no Held at column, no share bar, no book column on the matrix, its own buying power in the totals",
    url: "?view=accounts",
    get tree() { return accountsTree((liveRows() as unknown as AccountRow[]).filter((row) => row.id === SCHWAB)); },
    height: 1200,
  },
  {
    id: "accounts-halted",
    title: "Accounts with trading halted at Schwab: its card says why over Resume trading…, whose confirm is up",
    url: "?view=accounts",
    tree: { ...ACCOUNTS, [`trading/${SCHWAB}/account`]: halted(ACCOUNTS[`trading/${SCHWAB}/account`]) },
    click: { at: `[data-eid="accounts.card.${SCHWAB}.halted.resume"]` },
    height: 1320,
  },
  {
    id: "accounts-stalled",
    title: "Accounts while the book is unanswered: the head alone, no figure flashing",
    url: "?view=accounts",
    tree: ACCOUNTS,
    stall: { "trading/book": Infinity },
  },
  {
    id: "accounts-refused",
    title: "Accounts when the book is refused: the kernel's words under the head",
    url: "?view=accounts",
    tree: ACCOUNTS,
    refuse: "^trading/book",
  },
);

function stackOf(panes: number[], active = panes[0]!): Node {
  return { stack: { panes, active } };
}
function splitOf(id: number, dir: Dir, at: number, a: Node, b: Node): Node {
  return { split: { id, dir, at, a, b } };
}

/** `panesScene`'s desk over `root`: the chart pane 1 is AAPL, pane 2 or 3 of kind `chart` is MSFT on the same bars, `solo.hello` is the installed pane. */
function canvasScene(root: Node | null, panes: LayoutNode["panes"], focused: number): Tree {
  const tree = panesScene();
  const [one, ...others] = [1, ...panes.filter((pane) => pane.kind === "chart" && pane.paneId !== 1).map((pane) => pane.paneId)].map((id) => `desk/${DESK}/chart/${id}`);
  const charts = Object.fromEntries(
    others.flatMap((two) => [
      [`${two}/view`, { ...(tree[`${one}/view`] as object), symbol: "MSFT" }],
      [`${two}/series`, tree[`${one}/series`]],
      [`${two}/objects`, []],
    ]),
  );
  const layout: LayoutNode = {
    layout: root ? { kind: "tree", value: { root, focused } } : { kind: "empty" },
    popup: null,
    chart_pane_id: panes.some((pane) => pane.paneId === focused && pane.kind === "chart") ? focused : (panes.find((pane) => pane.kind === "chart")?.paneId ?? null),
    sync: { symbol: false, interval: false, crosshair: true },
    panes,
  };
  return { ...tree, ...charts, plugins: installedScene().plugins, [`desk/${DESK}/layout`]: layout };
}

const AAPL_5M = { paneId: 1, kind: "chart" as const, symbol: "AAPL", timeframe: "5m" };
const HELLO = (paneId: number) => ({ paneId, kind: "solo.hello" });
/** A chart head's quick picks: 1m, 5m and D starred, Line pinned. */
/** Four starred intervals and two pinned styles: the head shows the last three and the last one, the rest in their menus. */
const HEAD_PICKS = { "taji.intervals": { custom: [], favourites: ["15m", "1m", "5m", "D"], folded: [] }, "taji.styles.pinned": ["area", "line"] };
/** The chart beside a ladder, Hello the popup: the dock's pins (the chart dotted, the Watchlist not), then the ladder
 *  dotted and Hello ringed in its open group. */
function dockScene(): Tree {
  const tree = canvasScene(splitOf(10, "row", 16, stackOf([1]), stackOf([2])), [AAPL_5M, { paneId: 2, kind: "ladder" }, HELLO(4)], 1);
  const layout = tree[`desk/${DESK}/layout`] as LayoutNode;
  return { ...tree, [`desk/${DESK}/layout`]: { ...layout, popup: 4 } };
}

/** One AAPL chart with the Watchlist as the popup, at its first rectangle: the canvas's right edge, centred top to bottom. */
function popupScene(): Tree {
  const tree = canvasScene(stackOf([1]), [AAPL_5M, { paneId: 2, kind: "watchlist" }], 1);
  const layout = tree[`desk/${DESK}/layout`] as LayoutNode;
  return { ...tree, [`desk/${DESK}/layout`]: { ...layout, popup: 2 } };
}

/** Two layouts of the desk: the chart beside the Watchlist and Hello as tabs (Trading, active), and MSFT's chart beside
 *  Hello (Research), the second held where the mock kernel's `layouts/pick` brings it from. */
function twoLayoutsScene(): Tree {
  const trading = canvasScene(splitOf(10, "row", 16, stackOf([1]), stackOf([3, 4], 3)), [AAPL_5M, { paneId: 3, kind: "watchlist" }, HELLO(4)], 1);
  const research = canvasScene(splitOf(20, "row", 14, stackOf([5]), stackOf([6])), [AAPL_5M, { paneId: 5, kind: "chart", symbol: "MSFT", timeframe: "5m" }, HELLO(6)], 5);
  const shelved = research[`desk/${DESK}/layout`] as LayoutNode;
  return {
    ...research,
    ...trading,
    [`desk/${DESK}/layout@2`]: { ...shelved, chart_pane_id: 5, panes: shelved.panes.filter((pane) => pane.paneId !== 1) },
    [`desk/${DESK}/layouts`]: [
      { id: 1, name: "Trading", active: true, symbol: "AAPL", timeframe: "5m" },
      { id: 2, name: "Research", active: false, symbol: "MSFT", timeframe: "5m" },
    ],
  };
}

/** `tree`'s layout on `at` of 24 columns, beside `kinds` stacked top to bottom: a kind a frame region held, as a pane. */
function besideChart(tree: Tree, kinds: PaneKind[], at = 16): Tree {
  const was = tree[`desk/${DESK}/layout`] as LayoutNode;
  const first = Math.max(...was.panes.map((pane) => pane.paneId)) + 1;
  const ids = kinds.map((_, i) => first + i);
  const right = ids.length === 1 ? stackOf(ids) : splitOf(11, "col", 12, stackOf([ids[0]!]), stackOf([ids[1]!]));
  const left = (was.layout as Extract<LayoutNode["layout"], { kind: "tree" }>).value;
  const layout: LayoutNode = {
    ...was,
    popup: null,
    panes: [...was.panes, ...kinds.map((kind, i) => ({ paneId: ids[i]!, kind }))],
    layout: { kind: "tree", value: { root: splitOf(10, "row", at, left.root, right), focused: left.focused } },
  };
  return { ...tree, [`desk/${DESK}/layout`]: layout };
}

/** `get/constituents` of `index:$SPX`: two members of each sector and two with none, their figures made up, stamped a minute before `NOW`. */
const SECTOR_ROWS = (
  [
    ["TX", "Information Technology", "Software", "8.5", "26.00", "0.30", "1.15", false],
    ["ZHM", "Information Technology", "Semiconductors", "4.2", "300.00", "0.00", "0.0", false],
    ["LKR", "Communication Services", "Entertainment", "1.6", "300.00", "9.60", "3.2", true],
    ["XQI", "Communication Services", "Interactive Media", "1.0", "17.00", "-0.20", "-1.18", false],
    ["MPCF", "Industrials", "Ground Transportation", "0.9", "20.00", "0.20", "1.0", false],
    ["ZW", "Industrials", "Ground Transportation", "0.8", "470.00", "-7.00", "-1.49", false],
    ["VOMJ", "Financials", "Insurance", "0.7", "470.00", "8.60", "1.83", false],
    ["FEP", "Financials", "Banks", "0.6", "130.00", "1.50", "1.15", true],
    ["YPL", "Consumer Discretionary", "Broadline Retail", "0.5", "510.00", "-5.00", "-0.98", false],
    ["HDB", "Consumer Discretionary", "Automobiles", "0.4", "240.00", "-6.70", "-2.79", false],
    ["TUS", "Health Care", "Health Care Equipment", "0.3", "420.00", "11.90", "2.83", true],
    ["KXOJ", "Health Care", "Biotechnology", "0.2", "47.00", "-0.70", "-1.49", true],
    ["MWI", "Consumer Staples", "Beverages", "0.1", "46.00", "0.80", "1.74", false],
    ["THW", "Consumer Staples", "Household Products", "0.1", "270.00", "5.80", "2.15", false],
    ["JUS", "Energy", "Energy Equipment", "0.07", "40.00", "-1.10", "-2.75", false],
    ["ST", "Energy", "Energy Equipment", "0.06", "165.00", "0.70", "0.42", false],
    ["DQ", "Utilities", "Multi-Utilities", "0.04", "42.00", "-0.40", "-0.95", false],
    ["NFB", "Utilities", "Multi-Utilities", "0.03", "34.00", "0.30", "0.88", false],
    ["ZY", "Materials", "Chemicals", "0.02", "220.00", "-3.30", "-1.5", false],
    ["ULD", "Materials", "Metals & Mining", "0.2", "540.00", "4.80", "0.89", true],
    ["LKC", "Real Estate", "Specialized REITs", "0.1", "18.00", "-0.20", "-1.11", false],
    ["GQ", "Real Estate", "Residential REITs", "8.5", "380.00", "0.90", "0.24", false],
    ["VHA", null, null, "4.2", "880.00", "-5.60", "-0.64", false],
    ["IP", null, null, "1.6", "43.00", "0.60", "1.4", false],
  ] as const
).map(([symbol, sector, industry, weight, last, change, change_pct, delayed]) => ({
  symbol,
  name: `${symbol[0]}${symbol.slice(1).toLowerCase()} Corp.`,
  sector,
  industry,
  weight,
  last,
  change,
  change_pct,
  delayed,
  knowable_utc: NOW - 60,
  sources: ["weight", "sector", "last"].map((column) => ({ column, provider: "fixture" })),
}));

/** `scene` with `keys` of what `build` makes laid over it, built on the first read of any, as a scene's tree getter is:
 *  a spread would read `scene`'s getters, and `build`, at import. */
function lazy<K extends keyof Scene>(scene: Partial<Scene>, keys: K[], build: () => Pick<Scene, K>): Scene {
  let built: Pick<Scene, K> | undefined;
  const fields = Object.fromEntries(keys.map((key) => [key, { get: () => (built ??= build())[key], enumerable: true, configurable: true }]));
  return Object.defineProperties({}, { ...Object.getOwnPropertyDescriptors(scene), ...fields }) as Scene;
}

/** `scene` with `kinds` laid beside its chart (`besideChart`). */
function withPanes(scene: Scene, kinds: PaneKind[], at?: number): Scene {
  return lazy(scene, ["tree"], () => ({ tree: besideChart(scene.tree, kinds, at) }));
}

/** `scene` with the book as a pane under its chart, half the height each: its rows all draw. */
function withBook(scene: Scene): Scene {
  return lazy(scene, ["tree"], () => ({ tree: belowChart(scene.tree, "book", 12) }));
}

/** `tree`'s chart on `at` of 24 rows, `kind` under it: the new desk's Trading layout without its right stack. */
function belowChart(tree: Tree, kind: PaneKind, at = 16): Tree {
  const was = tree[`desk/${DESK}/layout`] as LayoutNode;
  const chart = was.panes.find((pane) => pane.paneId === was.chart_pane_id)!;
  const id = chart.paneId + 1;
  const layout: LayoutNode = {
    ...was,
    popup: null,
    panes: [chart, { paneId: id, kind }],
    layout: { kind: "tree", value: { root: splitOf(10, "col", at, stackOf([chart.paneId]), stackOf([id])), focused: chart.paneId } },
  };
  return { ...tree, [`desk/${DESK}/layout`]: layout };
}

SCENES.push(
  {
    id: "canvas-trading",
    title: "The canvas: the chart over a ladder left, the Watchlist and Hello as tabs right; every pane with its head",
    url: "?view=desk",
    get tree() { return canvasScene(
      splitOf(10, "row", 17, splitOf(11, "col", 16, stackOf([1]), stackOf([2])), stackOf([3, 4], 3)),
      [AAPL_5M, { paneId: 2, kind: "ladder" }, { paneId: 3, kind: "watchlist" }, HELLO(4)],
      1,
    ); },
    book: PAPER,
    focus: true,
  },
  {
    id: "shortcuts-sheet",
    title: "⌘/ pressed on the trading canvas: the shortcuts sheet docked right, its search focused, every key by group",
    url: "?view=desk",
    get tree() { return canvasScene(
      splitOf(10, "row", 17, splitOf(11, "col", 16, stackOf([1]), stackOf([2])), stackOf([3, 4], 3)),
      [AAPL_5M, { paneId: 2, kind: "ladder" }, { paneId: 3, kind: "watchlist" }, HELLO(4)],
      1,
    ); },
    book: PAPER,
    focus: true,
    key: "Meta+Slash",
  },
  {
    id: "shortcuts-sheet-tall",
    title: "The shortcuts sheet in a window tall enough to hold every group: Window, Layout, Chart, Drawing, Trading, Watchlist, Agent",
    url: "?view=desk",
    get tree() { return canvasScene(splitOf(10, "row", 17, stackOf([1]), stackOf([3])), [AAPL_5M, { paneId: 3, kind: "watchlist" }], 1); },
    book: PAPER,
    focus: true,
    height: 2600,
    key: "Meta+Slash",
  },
  {
    id: "shortcuts-sheet-search",
    title: "The shortcuts sheet with \"layout\" typed: only the actions whose words hold it, their groups' labels over them",
    url: "?view=desk",
    get tree() { return canvasScene(
      splitOf(10, "row", 17, splitOf(11, "col", 16, stackOf([1]), stackOf([2])), stackOf([3, 4], 3)),
      [AAPL_5M, { paneId: 2, kind: "ladder" }, { paneId: 3, kind: "watchlist" }, HELLO(4)],
      1,
    ); },
    book: PAPER,
    focus: true,
    key: ["Meta+Slash", ..."layout"],
  },
  {
    id: "shortcuts-edit",
    title: "The shortcuts sheet's Ask the agent recording: its chord reads Press keys…, ringed, focus on it",
    url: "?view=desk",
    get tree() { return canvasScene(
      splitOf(10, "row", 17, splitOf(11, "col", 16, stackOf([1]), stackOf([2])), stackOf([3, 4], 3)),
      [AAPL_5M, { paneId: 2, kind: "ladder" }, { paneId: 3, kind: "watchlist" }, HELLO(4)],
      1,
    ); },
    book: PAPER,
    focus: true,
    press: ["Account", "Keyboard shortcuts"],
    click: { at: '[data-eid="shortcuts.key.prompt"]' },
  },
  {
    id: "shortcuts-edit-clash",
    title: "⌘B pressed while Ask the agent records: the row names Show or hide the sidebar, Reassign focused beside Cancel",
    url: "?view=desk",
    get tree() { return canvasScene(
      splitOf(10, "row", 17, splitOf(11, "col", 16, stackOf([1]), stackOf([2])), stackOf([3, 4], 3)),
      [AAPL_5M, { paneId: 2, kind: "ladder" }, { paneId: 3, kind: "watchlist" }, HELLO(4)],
      1,
    ); },
    book: PAPER,
    focus: true,
    press: ["Account", "Keyboard shortcuts"],
    click: { at: '[data-eid="shortcuts.key.prompt"]' },
    key: "ControlOrMeta+KeyB",
  },
  {
    id: "shortcuts-edit-changed",
    title: "Changed on with Ask the agent at ⌘⇧K and the sidebar at no key: those two rows, each with its Reset, Reset all in the head",
    url: "?view=desk",
    get tree() { return canvasScene(
      splitOf(10, "row", 17, splitOf(11, "col", 16, stackOf([1]), stackOf([2])), stackOf([3, 4], 3)),
      [AAPL_5M, { paneId: 2, kind: "ladder" }, { paneId: 3, kind: "watchlist" }, HELLO(4)],
      1,
    ); },
    book: PAPER,
    focus: true,
    settings: { "taji.keys": { prompt: "⌘ ⇧ K", bar: null } },
    press: ["Account", "Keyboard shortcuts", "Changed"],
  },
  {
    id: "shortcuts-edit-broken",
    title: "taji.keys holding a bare K for Ask the agent and a key for no command, Changed on: each reason in red, each with its Reset",
    url: "?view=desk",
    get tree() { return canvasScene(
      splitOf(10, "row", 17, splitOf(11, "col", 16, stackOf([1]), stackOf([2])), stackOf([3, 4], 3)),
      [AAPL_5M, { paneId: 2, kind: "ladder" }, { paneId: 3, kind: "watchlist" }, HELLO(4)],
      1,
    ); },
    book: PAPER,
    focus: true,
    settings: { "taji.keys": { prompt: "K", nope: "⌘ J" } },
    press: ["Account", "Keyboard shortcuts", "Changed"],
  },
  {
    id: "shortcuts-edit-fixed",
    title: "Change interval's keys hovered: the tip says why they are fixed",
    url: "?view=desk",
    get tree() { return canvasScene(
      splitOf(10, "row", 17, splitOf(11, "col", 16, stackOf([1]), stackOf([2])), stackOf([3, 4], 3)),
      [AAPL_5M, { paneId: 2, kind: "ladder" }, { paneId: 3, kind: "watchlist" }, HELLO(4)],
      1,
    ); },
    book: PAPER,
    focus: true,
    key: "Meta+Slash",
    hover: '[data-eid="shortcuts.key.interval"]',
  },
  {
    id: "canvas-drop",
    title: "The canvas's drag held: the Watchlist tab over the chart's right third, the drop preview on the chart's right half",
    url: "?view=desk",
    get tree() { return canvasScene(
      splitOf(10, "row", 17, splitOf(11, "col", 16, stackOf([1]), stackOf([2])), stackOf([3, 4], 3)),
      [AAPL_5M, { paneId: 2, kind: "ladder" }, { paneId: 3, kind: "watchlist" }, HELLO(4)],
      1,
    ); },
    book: PAPER,
    focus: true,
    drag: ['[data-eid="pane.tab"][data-pane="3"]', [-180, 224]],
  },
  {
    id: "canvas-drag-tab",
    title: "A pane drag held on another layout's tab: the Watchlist's tab held 500 ms on Research, which is picked and drawn under the drag (MSFT's chart beside Hello), the tab lit, the ghost at the pointer",
    url: "?view=desk",
    get tree() { return twoLayoutsScene(); },
    book: PAPER,
    focus: true,
    drag: ['[data-eid="pane.tab"][data-pane="3"]', '[data-eid="toolbar.layouts.2"]'],
  },
  {
    id: "canvas-even",
    title: "A split evened: the sash between the chart (17 of 24) and the Watchlist double-clicked, the two at 12 each",
    url: "?view=desk",
    get tree() { return canvasScene(splitOf(10, "row", 17, stackOf([1]), stackOf([3])), [AAPL_5M, { paneId: 3, kind: "watchlist" }], 1); },
    book: PAPER,
    focus: true,
    dblclick: '[data-eid="split.10"]',
  },
  {
    id: "canvas-options",
    title: "The canvas, the wireframe's Options: the chart beside a ladder over a row of a Watchlist, Hello and a ladder",
    url: "?view=desk",
    get tree() { return canvasScene(
      splitOf(10, "col", 14, splitOf(11, "row", 12, stackOf([1]), stackOf([2])), splitOf(12, "row", 16, stackOf([3]), splitOf(13, "row", 20, stackOf([4]), stackOf([5])))),
      [AAPL_5M, { paneId: 2, kind: "ladder" }, { paneId: 3, kind: "watchlist" }, HELLO(4), { paneId: 5, kind: "ladder" }],
      1,
    ); },
    book: PAPER,
    focus: true,
  },
  {
    id: "canvas-research",
    title: "The canvas, the wireframe's Research: a Watchlist beside the chart over Hello beside a ladder",
    url: "?view=desk",
    get tree() { return canvasScene(
      splitOf(10, "col", 12, splitOf(11, "row", 12, stackOf([2]), stackOf([1])), splitOf(12, "row", 8, stackOf([3]), stackOf([4]))),
      [AAPL_5M, { paneId: 2, kind: "watchlist" }, HELLO(3), { paneId: 4, kind: "ladder" }],
      1,
    ); },
    book: PAPER,
    focus: true,
  },
  {
    id: "canvas-popup",
    title: "The popup: the Watchlist on Taji glass over the chart at the canvas's right edge; its head moves it, Place and ✕ in it, the corner resizes it",
    url: "?view=desk",
    get tree() { return popupScene(); },
    book: PAPER,
    focus: true,
  },
  {
    id: "canvas-popup-opaque",
    title: "The popup under reduced transparency: its glass solid",
    url: "?view=desk",
    get tree() { return popupScene(); },
    book: PAPER,
    focus: true,
  },
  {
    id: "dock-shown",
    title: "The dock with Hiding off at the canvas's right, the canvas ending 8px left of it: the pins (Chart dotted, Watchlist), a divider, the open group (Ladder dotted, Hello ringed as the popup), All panes",
    url: "?view=desk",
    get tree() { return dockScene(); },
    book: PAPER,
    focus: true,
    settings: DOCK_SHOWN,
  },
  {
    id: "dock-upgrade",
    title: "A desk made before W4: its one chart; the dock and All panes reach the watchlist, the book and the rest",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    focus: true,
    settings: DOCK_SHOWN,
  },
  {
    id: "dock-gallery",
    title: "The dock's All panes pressed: the gallery to its left, the pinned cards wearing the pin",
    url: "?view=desk",
    get tree() { return dockScene(); },
    book: PAPER,
    focus: true,
    settings: DOCK_SHOWN,
    press: ["All panes"],
  },
  {
    id: "installed-icon",
    title: "An installed pane wearing its package's icon: with no pane placed, Solo's Hello pinned in the dock and its card in the gallery in place, both drawing the icon served at /plugin/solo/ui/hello.svg",
    url: "?view=desk",
    get tree() { return { ...canvasScene(null, [], 1), plugins: installedScene([{ kind: "solo.hello", label: "Hello", icon: "/plugin/solo/ui/hello.svg" }]).plugins }; },
    book: PAPER,
    focus: true,
    settings: { ...DOCK_SHOWN, "taji.dock.pins": ["chart", "watchlist", "solo.hello"] },
    height: 1300,
  },
  {
    id: "dock-menu",
    title: "A dock app's menu, right-clicked on the Watchlist: Unpin, Add to canvas (Close in this layout only for a placed kind)",
    url: "?view=desk",
    get tree() { return dockScene(); },
    book: PAPER,
    focus: true,
    settings: DOCK_SHOWN,
    click: { at: '[data-eid="dock.app.watchlist"]', button: "right" },
  },
  {
    id: "dock-drag",
    title: "The Watchlist dragged from the dock and held over the chart's left third: the preview on the chart's left half",
    url: "?view=desk",
    get tree() { return dockScene(); },
    book: PAPER,
    focus: true,
    settings: DOCK_SHOWN,
    drag: ['[data-eid="dock.app.watchlist"]', [-777, 54]],
  },
  {
    id: "gallery-drag",
    title: "The Ladder's card dragged from the gallery and held over the dock's pins: the gallery gone, a line between Chart and Watchlist",
    url: "?view=desk",
    get tree() { return dockScene(); },
    book: PAPER,
    focus: true,
    settings: DOCK_SHOWN,
    press: ["All panes"],
    drag: ['[data-eid="gallery.card.ladder"]', [409, -173]],
  },
  {
    id: "dock-opaque",
    title: "The dock under reduced transparency: its glass solid",
    url: "?view=desk",
    get tree() { return dockScene(); },
    book: PAPER,
    focus: true,
    settings: DOCK_SHOWN,
  },
  {
    id: "dock-hidden",
    title: "The dock hidden, as by default: off the canvas's right edge, the chart to the window's edge, its handle at that edge",
    url: "?view=desk",
    get tree() { return dockScene(); },
    book: PAPER,
    focus: true,
  },
  {
    id: "dock-left",
    title: "The dock at the left edge (Hiding off): a column left of the canvas, which starts 8px right of it, the dots on its left, the tips and menus opening to its right",
    url: "?view=desk",
    get tree() { return dockScene(); },
    book: PAPER,
    focus: true,
    settings: { ...DOCK_SHOWN, "taji.dock.edge": "left" },
  },
  {
    id: "dock-large",
    title: "The dock at the bottom edge, large (44px apps), shown: a row centred under the canvas, its groups parted by upright dividers, the dots below the apps",
    url: "?view=desk",
    get tree() { return dockScene(); },
    book: PAPER,
    focus: true,
    settings: { ...DOCK_SHOWN, "taji.dock.edge": "bottom", "taji.dock.size": "large" },
  },
  {
    id: "dock-menu-edge",
    title: "The dock's ground menu, right-clicked between its apps: Position on screen (Left, Bottom, Right, the current ticked) and Size (Small, Medium, Large) over Turn Hiding On",
    url: "?view=desk",
    get tree() { return dockScene(); },
    book: PAPER,
    focus: true,
    settings: DOCK_SHOWN,
    click: { at: '[data-eid="dock"] .dock-sep', button: "right" },
  },
  {
    id: "canvas-empty",
    title: "The canvas with no pane: the gallery in place under Add a pane, Taji's kinds then Solo's, tagged Development; the dock shown over it, both ways in",
    url: "?view=desk",
    get tree() { return canvasScene(null, [], 1); },
    book: PAPER,
    focus: true,
  },
  {
    id: "gallery",
    title: "Gallery open over two charts: the search, Taji's Chart (2 on this layout), Watchlist, Details and news, Alerts, Notes and Ladder each over its sketch, then Solo's Hello over its icon, tagged Development; a card adds at the kernel's place",
    url: "?view=desk",
    get tree() { return canvasScene(splitOf(10, "row", 12, stackOf([1]), stackOf([2])), [AAPL_5M, { paneId: 2, kind: "chart", symbol: "MSFT", timeframe: "5m" }], 1); },
    book: PAPER,
    focus: true,
    settings: DOCK_SHOWN,
    press: ["All panes"],
  },
  {
    id: "gallery-search",
    title: "Gallery with watch typed: Taji's section alone, its Watchlist card",
    url: "?view=desk",
    get tree() { return canvasScene(splitOf(10, "row", 12, stackOf([1]), stackOf([2])), [AAPL_5M, { paneId: 2, kind: "chart", symbol: "MSFT", timeframe: "5m" }], 1); },
    book: PAPER,
    focus: true,
    settings: DOCK_SHOWN,
    press: ["All panes"],
    enter: { selector: '[data-eid="gallery.search"]', text: "watch" },
  },
  {
    id: "canvas-tabs",
    title: "The canvas with a stack: AAPL's chart, MSFT's chart and the Watchlist as tabs, the second active, a ladder right",
    url: "?view=desk",
    get tree() { return canvasScene(
      splitOf(10, "row", 16, stackOf([1, 2, 3], 2), stackOf([4])),
      [AAPL_5M, { paneId: 2, kind: "chart", symbol: "MSFT", timeframe: "5m" }, { paneId: 3, kind: "watchlist" }, { paneId: 4, kind: "ladder" }],
      2,
    ); },
    book: PAPER,
    focus: true,
  },
  {
    id: "chart-head",
    title: "A lone chart's head, every tool shown and no title (the legend names AAPL · 5m): the link key, Compare, the last three starred 1m, 5m and D (15m starred too, in the interval menu), the interval, the bar style and the last pinned Line (Area pinned too, in the style menu), Indicators and its favourites, Alert, undo and redo, Settings, then ⋮ and ✕",
    url: "?view=desk",
    get tree() { return deskScene("paper", 0); },
    book: PAPER,
    focus: true,
    settings: HEAD_PICKS,
  },
  {
    id: "chart-head-said",
    title: "A lone chart about 740px wide beside the Watchlist, its starred 1m refused: the kernel's sentence hangs under this pane's head, inside the pane and wrapping within it, the top bar and the Watchlist clear",
    url: "?view=desk",
    get tree() { return canvasScene(splitOf(10, "row", 17, stackOf([1]), stackOf([2])), [AAPL_5M, { paneId: 2, kind: "watchlist" }], 1); },
    book: PAPER,
    focus: true,
    width: 1344,
    settings: HEAD_PICKS,
    answers: {
      [`desk/${DESK}/chart/1/set_timeframe`]: {
        status: 409,
        body: { error: "no_history", reason: "Alpaca serves AAPL's 1m bars from 2016-01-04 on, and this view starts before then: pan right of that day, or pick a daily interval to see further back" },
      },
    },
    click: { at: '[data-eid="w.1.interval.favorite"]' },
  },
  {
    id: "chart-head-narrow",
    title: "A lone chart about 420px wide beside the Watchlist, its head untitled and folded: the Indicators and Alert words go, the starred intervals (still in the interval menu) and the pinned Line (the style menu), Settings (the plot's right-click Settings…) and redo (⌘⇧Z on the focused chart); narrower, undo (⌘Z), Alert (⌥A, right-click Add alert), Indicators and its favourites (/, right-click), then the style (right-click Bar's style) and Compare (right-click Compare symbol…) go in turn; the link key and the interval never",
    url: "?view=desk",
    get tree() { return canvasScene(splitOf(10, "row", 10, stackOf([1]), stackOf([2])), [AAPL_5M, { paneId: 2, kind: "watchlist" }], 1); },
    book: PAPER,
    focus: true,
    width: 1344,
    settings: HEAD_PICKS,
  },
  {
    id: "chart-plot-menu-style",
    title: "A chart about 290px wide beside the Watchlist, its head folded to the link key, Compare and the interval: the plot right-clicked, its menu holding Compare symbol… (the head's Compare dialog) and Bar's style (a submenu of the head's styles), the style no longer in the head",
    url: "?view=desk",
    get tree() { return canvasScene(splitOf(10, "row", 7, stackOf([1]), stackOf([2])), [AAPL_5M, { paneId: 2, kind: "watchlist" }], 1); },
    book: PAPER,
    focus: true,
    width: 1290,
    settings: HEAD_PICKS,
    click: { at: 'section.pane[data-pane-id="1"] .plot', button: "right" },
  },
  {
    id: "chart-head-two",
    title: "Two charts side by side, each head titled (two charts) and its own chart's: AAPL at 5m left, AAPL at D right, each interval, style and Indicators acting on its own pane",
    url: "?view=desk",
    get tree() { return syncScene(); },
    book: PAPER,
    focus: true,
  },
  { id: "pane-alerts", title: "Alerts as a pane beside the chart: Alerts | Log, ten alerts A to Z by symbol, each its state", url: "?view=desk", get tree() { return besideChart(alertsPanel(), ["alerts"]); }, book: PAPER },
  { id: "pane-details", title: "The Watchlist over Details and news, two panes beside the chart: ES.c.0 charted, so Details shows it", url: "?view=desk", get tree() { return besideChart(watchlistScene(), ["watchlist", "details"]); }, book: PAPER },
  {
    id: "pane-details-picked",
    title: "A Watchlist row picked: Details and news, the pane under it, follows the pick",
    url: "?view=desk",
    get tree() { return besideChart(watchlistScene(), ["watchlist", "details"]); },
    book: PAPER,
    click: { at: '[data-eid="watchlist.row"][data-symbol="equity:AAPL"]' },
  },
  {
    id: "pane-details-note",
    title: "The details' Add note: the Details pane turns to the symbol's notes in place, the composer under them",
    url: "?view=desk",
    get tree() { return besideChart(watchlistScene(), ["watchlist", "details"]); },
    book: PAPER,
    press: ["Add note"],
  },
  { id: "pane-notes", title: "The desk's Notes as a pane beside the chart: the agent's and the seat's notes by day", url: "?view=desk", get tree() { return besideChart(panelScene(), ["notes"]); }, book: PAPER },
  { id: "pane-table", title: "Data table as a pane beside the chart: SPY's bars newest first, Vol and RSI 14 in their groups", url: "?view=desk", get tree() { return besideChart(SPY_TREE(), ["table"]); }, book: PAPER },
  { id: "pane-news", title: "News as a pane beside the chart: SPY's headlines on its chart's symbol", url: "?view=desk", get tree() { return besideChart({ ...axisScene(TICKER), "get/news": servedNews("SPY") }, ["news"]); }, unread: NEWS_SERVED_UNREAD, book: PAPER },
  { id: "pane-financials", title: "Financials as a pane beside the chart: SPY's Overview on its chart's stock", url: "?view=desk", get tree() { return besideChart({ ...axisScene(TICKER), "trading/exits": { rows: [], notices: [] }, "get/fundamentals?symbols=equity:SPY&kind=income": SERVED_INCOME }, ["financials"]); }, unread: UNSERVED, book: PAPER },
  { id: "pane-filings", title: "Filings as a pane beside the chart: QLPT's SEC events on its chart's stock", url: "?view=desk", get tree() { return besideChart({ ...SEC_KIT.base("QLPT", "Quillpoint Systems Inc."), "get/filings": { rows: FILINGS } }, ["filings"]); }, unread: UNSERVED, book: PAPER },
  { id: "pane-sectors", title: "The sector map as a pane beside the chart: $SPX's members by sector, sized by index weight, coloured by the day's change", url: "?view=desk", get tree() { return besideChart({ ...canvasScene(stackOf([1]), [AAPL_5M], 1), "get/constituents": { rows: SECTOR_ROWS } }, ["taji-sectors.map"]); }, plugin: () => import("../../../plugins/taji-sectors/ui/plugin"), book: PAPER },
  { id: "pane-sectors-reading", title: "The sector map while a session's first read is still out: past three seconds its pending line names what it reads, counts the seconds and says the first read can take two minutes", url: "?view=desk", get tree() { return besideChart(canvasScene(stackOf([1]), [AAPL_5M], 1), ["taji-sectors.map"]); }, stall: { "/^get\\/constituents/": Infinity }, plugin: () => import("../../../plugins/taji-sectors/ui/plugin"), book: PAPER },
);

/** A stored table of five made-up names and AAPL (the chart's, so its row is current): a price, a share as a percent, a
 *  ratio with one name unsourced and its gap said under the rows, a count. Computed five minutes before `NOW`, each cell knowable a minute or a day before it. */
const STOCK_TABLE: StoredTable = {
  id: "t1",
  spec: { as: null, universe: { list: ["equity:QRV", "equity:ZLM", "equity:AAPL", "equity:HDX", "equity:TUSK", "equity:BRAV"] }, columns: ["last"], where: null, timeframe: null },
  rank: null,
  title: "Value screen: lowest P/E first",
  computed_utc: NOW - 300,
  due: "close",
  columns: [
    { name: "last", label: "Last", unit: "price", how: "bars' last close knowable by computed_utc.", origin: null },
    { name: "change", label: "Change", unit: "fraction", how: "The last close over the prior session's, less one.", origin: null },
    { name: "pe", label: "P/E", unit: "ratio", how: "fundamentals' pe_ratio: its latest row knowable by computed_utc, of any period. Not point-in-time from this provider.", origin: null },
    { name: "volume", label: "Volume", unit: "count", how: "bars' volume of the last session.", origin: null },
  ],
  rows: (
    [
      ["equity:QRV", 41.2, 0.0123, 9.8, 3_120_400],
      ["equity:ZLM", 0.82, -0.0405, 11.36, 18_204_000],
      ["equity:AAPL", 231.4, 0.0061, 14.02, 52_310_900],
      ["equity:HDX", 118.05, -0.0012, null, 870_200],
      ["equity:TUSK", 64.5, 0.0218, 17.4, 4_402_100],
      ["equity:BRAV", 12.75, 0, 21.9, 640_000],
    ] as const
  ).map(([symbol, ...values]) => ({
    symbol,
    cells: values.map((value, i) => (value === null ? null : { value, provider: i === 2 ? "edgar" : i === 1 ? null : "yahoo", at_utc: i === 2 ? NOW - 86_400 : NOW - 360 })),
  })),
  gaps: [{ symbol: "equity:HDX", why: "no fundamentals row knowable by computed_utc", tried: [{ provider: "edgar", why: "empty" }], need: { product: "fundamentals", span: "history" }, would: [] }],
  assumed: [],
};
SCENES.push({
  id: "stock-table",
  title: "A stored table as a pane beside the chart: its rows and count, when it was computed, each column in its unit's format, sorted by P/E rising with the unsourced one last, the chart's AAPL current",
  url: "?view=desk",
  get tree() { return (() => {
    const tree = besideChart({ ...canvasScene(stackOf([1]), [AAPL_5M], 1), [`desk/${DESK}/tables/t1`]: STOCK_TABLE }, ["taji.table"]);
    const layout = tree[`desk/${DESK}/layout`] as LayoutNode;
    const props = { source: { table: "t1" }, columns: [], sort: { column: "pe", dir: "asc" } };
    return { ...tree, [`desk/${DESK}/layout`]: { ...layout, panes: layout.panes.map((pane) => (pane.kind === "taji.table" ? { ...pane, props, title: STOCK_TABLE.title } : pane)) } };
  })(); },
  book: PAPER,
});

/** STOCK_TABLE's names ranked by a Desk custom's tilt: its column computed on this desk, untested, the score last. */
const TILT_LEAD = "Read tilt_20@2, written on this desk: ";
const TILT_SAID = `${TILT_LEAD}untested`;
const REACH_TABLE: StoredTable = {
  ...STOCK_TABLE,
  id: "t2",
  rank: { as: null, of: "t2", weights: { tilt: 1, change: 1 } },
  title: "Tilt leaders: ranked by tilt and change",
  columns: [
    STOCK_TABLE.columns[0]!,
    STOCK_TABLE.columns[1]!,
    { name: "tilt", label: "Tilt 20", unit: null, how: "tilt_20@2's last plot knowable by computed_utc.", origin: { origin: "yours", name: "tilt_20@2", badge: { tested: false, text: "untested", study: null, at_utc: null }, lead: TILT_LEAD, said: TILT_SAID, reach: null } },
    { name: "score", label: "Score", unit: "fraction", how: "The weighted mean of each row's percentile among the table's rows with a value in tilt ×1, change ×1; null where any is null, ranked last.", origin: null },
  ],
  rows: (
    [
      ["equity:TUSK", 64.5, 0.0218, 1.84, 0.917],
      ["equity:QRV", 41.2, 0.0123, 1.12, 0.75],
      ["equity:AAPL", 231.4, 0.0061, 0.96, 0.583],
      ["equity:BRAV", 12.75, 0, 0.71, 0.333],
      ["equity:HDX", 118.05, -0.0012, 0.35, 0.25],
      ["equity:ZLM", 0.82, -0.0405, -0.42, 0.083],
    ] as const
  ).map(([symbol, ...values]) => ({
    symbol,
    cells: values.map((value, i) => ({ value, provider: i === 0 ? "yahoo" : null, at_utc: i === 3 ? NOW - 300 : NOW - 360 })),
  })),
  gaps: [],
};
SCENES.push({
  id: "reach-table",
  title: "A ranked table beside the chart: the head's badge after its title in muted caption text, Tilt 20 written on this desk and wearing yours, its column menu open on Add to watchlist",
  url: "?view=desk",
  get tree() { return (() => {
    const tree = besideChart({ ...canvasScene(stackOf([1]), [AAPL_5M], 1), [`desk/${DESK}/tables/t2`]: REACH_TABLE }, ["taji.table"], 12);
    const layout = tree[`desk/${DESK}/layout`] as LayoutNode;
    const props = { source: { table: "t2" }, columns: [], sort: null };
    const badge = { tested: true, study: "reach-rank", at_utc: NOW - 86_400, text: "tested on 6 names, top 2 by rank each week: Top two by rank: 57% beat the list over 5 days against 50% for any name, 104 picks" };
    return { ...tree, [`desk/${DESK}/layout`]: { ...layout, panes: layout.panes.map((pane) => (pane.kind === "taji.table" ? { ...pane, props, title: REACH_TABLE.title, badge } : pane)) } };
  })(); },
  book: PAPER,
  press: ["Tilt 20 column menu"],
});

/** STOCK_TABLE's names with Levels' close beside them, a source the agent wrote, at version `n` reaching `reach`: the column untested. */
function levelsTable(n: number, reach: string): StoredTable {
  const name = `levels@${n}`;
  const lead = `Read ${name}, written on this machine: `;
  const badge = { tested: false, text: "untested", study: null, at_utc: null };
  return {
    ...STOCK_TABLE,
    id: "t3",
    rank: null,
    title: "Levels: last close",
    columns: [
      STOCK_TABLE.columns[0]!,
      { name: "levels", label: "Levels close", unit: "price", how: `${name}'s last close knowable by computed_utc.`, origin: { origin: "yours", name, badge, lead, said: `${lead}untested`, reach } },
    ],
    rows: STOCK_TABLE.rows.map(({ symbol, cells: [last = null] }) => ({ symbol, cells: [last, last && { ...last, value: Math.round(last.value * 100.2) / 100, provider: null }] })),
    gaps: [],
  };
}
/** A stored table folding Levels at version `n` beside the chart, its head's badge (untested unless given) and then the hosts Levels reaches. */
function writtenScene(n: number, reach: string, badge: Verdict = { tested: false, study: null, at_utc: null, text: "untested" }): Tree {
  const table = levelsTable(n, reach);
  const tree = besideChart({ ...canvasScene(stackOf([1]), [AAPL_5M], 1), [`desk/${DESK}/tables/t3`]: table }, ["taji.table"], 9);
  const layout = tree[`desk/${DESK}/layout`] as LayoutNode;
  const props = { source: { table: "t3" }, columns: [], sort: null };
  return { ...tree, [`desk/${DESK}/layout`]: { ...layout, panes: layout.panes.map((pane) => (pane.kind === "taji.table" ? { ...pane, props, title: table.title, badge } : pane)) } };
}
const LEVELS_ADDED = "Reaches a.example.com, b.example.com. New in levels@2: b.example.com.";
/** A rank study's verdict on the Levels table, led as the kernel leads one over a source's stated times: wider than the head leaves it. */
const LEVELS_TESTED: Verdict = {
  tested: true,
  study: "levels-rank",
  at_utc: NOW - 86_400,
  text: "tested on the source's times: 6 names, top 2 by rank each week: Top two by rank: 57% beat the list over 5 days against 50% for any name, 104 picks",
};
SCENES.push(
  {
    id: "written-source",
    title: "A stored table beside the chart folding Levels, a keyless source the agent wrote: after the head's untested badge, Reaches a.example.com.; its Levels close column wears yours",
    url: "?view=desk",
    get tree() { return writtenScene(1, "Reaches a.example.com."); },
    book: PAPER,
  },
  {
    id: "written-source-added",
    title: "The same table after Levels' second version added a host: after the head's untested badge, Reaches a.example.com, b.example.com. New in levels@2: b.example.com.",
    url: "?view=desk",
    get tree() { return writtenScene(2, LEVELS_ADDED); },
    book: PAPER,
  },
  {
    id: "written-source-tested",
    title: "The same table once a study ranked it: the head's verdict, wider than the head leaves it, shares the width with Reaches a.example.com, b.example.com. New in levels@2: b.example.com.",
    url: "?view=desk",
    get tree() { return writtenScene(2, LEVELS_ADDED, LEVELS_TESTED); },
    book: PAPER,
  },
  {
    id: "written-source-apps",
    title: "The Plugins dialog with Levels under Yours, written by your agent: levels@1, On, its Levels chart layer, the one host a.example.com and Turn off, no Remove",
    url: "?view=desk",
    get tree() { return { ...barScene(), plugins: [...APPS_ROWS, writtenRow(1, ["a.example.com"])], "plugins/index": APPS_OFFERS }; },
    book: PAPER,
    press: ["Plugins"],
  },
  {
    id: "written-source-added-apps",
    title: "The Plugins dialog after Levels' second version added a host: levels@2, On, a.example.com and b.example.com, Turn off",
    url: "?view=desk",
    get tree() { return { ...barScene(), plugins: [...APPS_ROWS, writtenRow(2, ["a.example.com", "b.example.com"], ["b.example.com"])], "plugins/index": APPS_OFFERS }; },
    book: PAPER,
    press: ["Plugins"],
  },
);

/** A table beside the chart reading Levels' product itself, version 2: three of AAPL's made-up levels, each stamped, the pane's
 *  origin the kernel's sentence of levels@2 and the hosts it reaches. */
function writtenProductScene(): Tree {
  const tree = besideChart(canvasScene(stackOf([1]), [AAPL_5M], 1), ["taji.table"], 9);
  const layout = tree[`desk/${DESK}/layout`] as LayoutNode;
  const props = { source: { product: "levels.levels", words: { symbols: "equity:AAPL" } }, columns: [], sort: null };
  const lead = "Read levels@2, written on this machine: ";
  const origin = { origin: "yours" as const, name: "levels@2", badge: null, lead, said: `${lead}${LEVELS_ADDED.slice(0, -1)}`, reach: LEVELS_ADDED };
  const row = (ago: number, level: number) => ({ ts_utc: NOW - ago, symbol: "equity:AAPL", level, knowable_utc: NOW - ago + 60, version: "2", recorded: false, stated: false });
  const body = { rows: [row(3 * 86_400, 186.4), row(2 * 86_400, 188.05), row(86_400, 183.5)], provider: null, lapsed: null, lost: 0, computed_by: { plugin: "levels", version: "2" }, model: null };
  return {
    ...tree,
    "get/levels.levels": body,
    [`desk/${DESK}/layout`]: { ...layout, panes: layout.panes.map((pane) => (pane.kind === "taji.table" ? { ...pane, props, title: "Levels: AAPL's swing levels", badge: null, origin } : pane)) },
  };
}
SCENES.push({
  id: "written-product",
  title: "A table beside the chart reading Levels' product directly: after its title, Read levels@2, written on this machine: Reaches a.example.com, b.example.com. New in levels@2: b.example.com",
  url: "?view=desk",
  get tree() { return writtenProductScene(); },
  book: PAPER,
});

/** Levels' three versions, @3 seated: `seated` and its fork's lineage as `GET /read/plugins/levels/versions` answers them. */
const levelsVersions = (seated: number) => ({
  follow: true,
  head: 3,
  seated,
  versions: [
    { version: 1, at_utc: NOW - 2 * 86_400, from: null, hosts: ["a.example.com"], note: "AAPL's swing levels over 60 sessions", sha256: "" },
    { version: 2, at_utc: NOW - 3_600, from: null, hosts: ["a.example.com", "b.example.com"], note: "weight each level by volume", sha256: "" },
    { version: 3, at_utc: NOW - 300, from: null, hosts: ["a.example.com", "b.example.com"], note: "cap the levels at five", sha256: "" },
  ],
});
/** The Levels table at `levels@3` in `state` with the kernel's `sentence` (Fault1), its versions served. */
function writtenStateScene(state: string, sentence: string | null): Tree {
  const tree = writtenProductScene();
  const layout = tree[`desk/${DESK}/layout`] as LayoutNode;
  const lead = "Read levels@3, written on this machine: ";
  const origin = { origin: "yours" as const, name: "levels@3", badge: null, lead, said: `${lead}Reaches a.example.com, b.example.com`, reach: "Reaches a.example.com, b.example.com." };
  return {
    ...tree,
    "plugins/levels/versions": levelsVersions(3),
    [`desk/${DESK}/layout`]: { ...layout, panes: layout.panes.map((pane) => (pane.kind === "taji.table" ? { ...pane, origin, state, sentence } : pane)) },
  };
}
const WRITTEN_STATES: [string, string | null, string][] = [
  ["not_built", "Not built: no product levels.levels", "not built: the kernel's sentence in place of the body"],
  ["checking", "levels@4: checking", "checking: a write of it checks, the sentence over its rows"],
  ["waiting", "levels@3: waiting for you to link a.example.com", "waiting: its sign-in unlinked, the sentence and its link sheet's button over its rows"],
  ["no_data", "Needs bars on equities: link a data source", "no data: the sentence over its rows"],
  ["live", null, "live: its rows, no sentence"],
  ["fault", "levels@3 threw at main.py:12: ZeroDivisionError: division by zero", "fault: the throw's sentence in place of its rows, then Fix, Show as table and Revert to @2, their keys named on the focused pane alone"],
  ["stale", "levels@3 no longer loads: taji-plugin.toml names no product levels", "stale: its version no longer loads, the sentence alone"],
];
SCENES.push(
  ...WRITTEN_STATES.map(([state, sentence, words]) => ({
    id: `written-${state.replace("_", "-")}`,
    title: `The Levels table at levels@3 beside the chart, ${words}`,
    url: "?view=desk",
    get tree() { return writtenStateScene(state, sentence); },
    book: PAPER,
  })),
  {
    id: "written-fault-table",
    title: "The faulted Levels table's Show as table pressed: the throw's sentence a line under its head with Show the fault, its stored rows below",
    url: "?view=desk",
    get tree() { return writtenStateScene("fault", "levels@3 threw at main.py:12: ZeroDivisionError: division by zero"); },
    book: PAPER,
    press: ["Show as table"],
  },
  {
    id: "written-versions",
    title: "The Levels table's head sentence, its ⇅ after it, pressed: its versions newest first, @3 checked, each with its note and time",
    url: "?view=desk",
    get tree() { return writtenStateScene("live", null); },
    book: PAPER,
    press: ["Read levels@3"],
  },
);

// The look over canvas-trading's desk: every frame surface in its material at once,
// then every hideable one hidden. The floating conversation draws its own composer, so the window's composer is not drawn
// beside it (`prompt-shown` draws it).
/** canvas-trading's panes, Hello the popup over the chart's top left, clear of the conversation, rather than a tab beside
 *  the Watchlist, the dock shown and the conversation floating. */
const LOOK_FRAME = (() => {
  const tree = canvasScene(splitOf(10, "row", 17, splitOf(11, "col", 16, stackOf([1]), stackOf([2])), stackOf([3])), [AAPL_5M, { paneId: 2, kind: "ladder" }, { paneId: 3, kind: "watchlist" }, HELLO(4)], 1);
  const layout = tree[`desk/${DESK}/layout`] as LayoutNode;
  return {
    url: "?view=desk",
    tree: { ...tree, "agent/adapters": AGENTS, [`desk/${DESK}/layout`]: { ...layout, popup: 4, popup_rect: { x: 16, y: 24, w: 270, h: 240 } } },
    book: PAPER,
    focus: true as const,
    settings: { ...DOCK_SHOWN, "taji.agent": "float", "taji.agent.adapter": "claude" },
    answers: { "agent/start": started("claude") },
  };
})();
SCENES.push(
  {
    ...LOOK_FRAME,
    id: "look-frame",
    title: "The look over canvas-trading's desk: the left bar and top bar on frame glass, the pane cards opaque, Hello the popup and the conversation floating on Taji glass, the dock a capsule at the right; reach also shoots it under each preference (`look-frame.<mode>.png`)",
  },
  {
    id: "look-frame-quiet",
    title: "canvas-trading's desk with every hideable surface hidden: the left bar closed, the dock and the composer hidden at their edges, no popup or conversation",
    url: "?view=desk",
    get tree() { return canvasScene(splitOf(10, "row", 17, splitOf(11, "col", 16, stackOf([1]), stackOf([2])), stackOf([3, 4], 3)), [AAPL_5M, { paneId: 2, kind: "ladder" }, { paneId: 3, kind: "watchlist" }, HELLO(4)], 1); },
    book: PAPER,
    focus: true,
    settings: { "taji.bar": "closed" },
  },
  // Keys, not a press: a submenu a pointer opened closes when `play` rests the pointer at the viewport's foot, one a key opened stays.
  { ...LOOK_FRAME, id: "look-mac", title: "The Mac look's desk: the chart pane, the Account menu open, and the conversation floating over the chart", press: ["Account"] },
  { ...LOOK_FRAME, id: "look-narrow", title: "look-frame at 680px, the narrowest the top bar's items fit side by side (Toolbar.tsx `FOLD_FLOOR`): the left bar a drawer opened over the dimmed frame", width: 680, press: ["Sidebar"] },
);

SCENES.push(
  { id: "look-mac-dialog", title: "The Mac look's plain Alert: the welcome's Forget everything pressed, Cancel focused", url: "?view=first", get tree() { return lockedWelcome(); }, press: ["Forgot the password? Forget everything"] },
  { id: "look-mac-confirm", title: "The Mac look's order confirm (`.confirm`): the chart's staged AMD buy sent with One-click trading off", url: "?view=desk", get tree() { return bookTicketScene(SCHWAB); }, book: SCHWAB, replies: ROUTE(SCHWAB), press: ["Send buy order"] },
  { id: "look-mac-connections", title: "The Mac look's Connections page: Remote Control's card, Alpaca and Databento linked, the rest available", url: "?view=connections", tree: CONNECTIONS },
);

// The window's composer (`shell/Prompt.tsx`) at the canvas's foot, the conversation hidden: Hiding on, its orb's press
// (`PROMPT_ORB`) shows it and gives the field focus.
const PROMPT_FIELD = '[data-eid="prompt"]:not([inert]) textarea';
const PROMPT_ORB = '[data-eid="prompt.orb"]';
const prompted = (tree: Tree = axisScene(TICKER), hide = false) => ({ url: "?view=desk", tree: { ...tree, "agent/adapters": AGENTS }, book: PAPER, settings: { "taji.agent.adapter": "claude", "taji.composer.hide": hide } });
const PROMPT_LONG =
  "Walk me through the last three sessions on both charts: where each one opened against the prior close, how far it ran before the first pullback, whether that pullback held the opening range low, and how volume through the afternoon compared with the morning. Then tell me which of the two names is holding up better into the close, which level on each you would watch tomorrow, and what would change your read if the market gaps down at the open. Keep it to the levels and the reasons, and say how sure you are of each. If the two disagree, tell me which one you would trust and what would prove you wrong before the first hour is out. ";
SCENES.push(
  {
    ...prompted(undefined, true),
    id: "prompt-hidden",
    title: "The window's composer with Hiding on, shown over the canvas by its orb's press, empty and focused: the box and row on one Taji glass plate",
    click: { at: PROMPT_ORB },
    enter: { selector: PROMPT_FIELD, text: "" },
  },
  { ...prompted(undefined, true), id: "prompt-orb", title: "The window's composer with Hiding on, hidden: the agent's orb at the canvas's foot at 55%" },
  { ...prompted(undefined, true), id: "prompt-orb-hover", title: "The hidden composer's orb under the pointer: solid, its tip", move: [762, 790] },
  { ...prompted(undefined, true), id: "prompt-orb-aside", title: "The hidden composer's orb beside a hidden bottom dock: the orb at the foot's right quarter, the dock's handle in the middle", settings: { "taji.agent.adapter": "claude", "taji.composer.hide": true, "taji.dock.edge": "bottom" } },
  { ...prompted(), id: "prompt-shown", title: "The window's composer under the canvas, Hiding off, empty and focused: the box with the field and Send, and under it `+`, the note, Claude Code and New conversation, bare on the frame's ground", enter: { selector: PROMPT_FIELD, text: "" } },
  {
    ...prompted(canvasScene(splitOf(10, "row", 12, stackOf([1]), stackOf([2])), [AAPL_5M, { paneId: 2, kind: "chart", symbol: "MSFT", timeframe: "5m" }], 1)),
    id: "prompt-draft",
    title: "The window's composer holding a draft: AAPL's and MSFT's charts as chips and AAPL's snapshot in the box above the field, a long question wrapped to the field's cap",
    enter: { selector: PROMPT_FIELD, text: `${PROMPT_LONG}@AAPL`, key: "Enter" },
    after: ["Attach", "Attach the chart"],
    key: ["@", "M", "S", "F", "T", "Enter"],
  },
  { ...prompted(undefined, true), id: "prompt-opaque", title: "The window's composer with Hiding on, shown and focused under reduced transparency: its plate solid", click: { at: PROMPT_ORB }, enter: { selector: PROMPT_FIELD, text: "" } },
  { ...prompted(), id: "prompt-slash", title: "`/` typed in the window's composer: Window (/open, /split, /layout, /symbol, /alert), Plugins (/screen with its hint and plugin) and Agent (/clear) under their names", enter: { selector: PROMPT_FIELD, text: "/" } },
  {
    ...prompted(),
    id: "prompt-refused",
    title: "`/layout nope` sent from the window's composer: no layout has the name, the draft stays in the field and the composer's line says which layouts there are; no agent started",
    enter: { selector: PROMPT_FIELD, text: "/layout nope", key: "Enter" },
  },
  {
    ...prompted(canvasScene(stackOf([1]), [AAPL_5M], 1)),
    id: "prompt-ask",
    title: "Ask pressed in the AAPL chart pane's head: the window's composer comes up focused with the chip Chart · AAPL above its row",
    click: { at: 'section.pane[data-pane-id="1"] [data-eid="pane.ask"]' },
  },
);

/** The README's still: SPY 5m on `taji_sim`, RSI 14 in its strip, the agent's `breakout` point and its one filled buy of 1 share, under the conversation that did it. */
function readmeScene(): Pick<Scene, "tree" | "book" | "settings" | "chats"> {
  const rows = walk(220, 300, 671, 4, 0.01);
  const last = rows.at(-1)!;
  // The last bar whose close clears the high of the 20 before it, the breakout the agent marks.
  const broke = rows.findLastIndex((row, i) => i >= 20 && row.c > Math.max(...rows.slice(i - 20, i).map((one) => one.h)));
  const price = last.c.toFixed(2);
  const sim = BASE["trading/taji_sim/account"] as { day: object };
  const base = chartScene("SPY", "5m", rows, EQUITY, looked("rsi@1", { length: 14 }, [{ id: "0199a1b2-0000-7000-8000-0000000000a1", name: "rsi", pane: "subplot", v: rsi(rows, 14) }]));
  const link = base.link as LinkNode;
  const tree: Tree = {
    ...base,
    // A keyless first run's board: the sim row alone is bound, so no figure on the toolbar is another account's, and Yahoo serves the bars.
    link: { ...link, venues: {}, accounts: link.accounts.filter((row) => row.id === "taji_sim") },
    "data/coverage": {
      ...coverage,
      data: coverage.data.map((row) => ({ ...row, linked: row.provider === "edgar" || row.provider === "yahoo" })),
      execution: coverage.execution.map((row) => ({ ...row, linked: false })),
    },
    [`desk/${DESK}/chart/1/series`]: { ...(base[`desk/${DESK}/chart/1/series`] as object), source: "yahoo" },
    "data/liveness": { state: "live", last_tick_utc: NOW, upstreams: [{ provider: "yahoo", symbol: "SPY", timeframe: "5m", state: "live", last_tick_utc: NOW }] },
    "ui/point": { desk: DESK, pane: 1, time: rows[broke]!.t, price: rows[broke]!.h, label: "breakout", at_utc: NOW },
    "trading/taji_sim/account": {
      ...sim,
      positions: [{ symbol: "SPY", net: "1", basis: price, venue_held: false, mark: price, unrealized: "0.00", pct: "0.00", ticks: "0", pnl_per_point: "1", tick: "0.01", desk_id: null }],
      day: { ...sim.day, fills: 1 },
    },
    "trading/taji_sim/fills": [
      {
        id: "0199a1b2-0000-7000-8000-0000000000b2",
        instrument: { Equity: { symbol: "SPY" } },
        leg: { role: "entry", tranche: null },
        side: "Buy",
        qty: "1",
        price,
        at: last.t,
        order_id: "v-0002",
        execution_id: "e-0002",
        fee: null,
        realized: null,
        source: "BrokerWire",
      },
    ],
    "agent/adapters": AGENTS,
    [`agent/chats/${DESK}`]: [{ ...barChat(1, "claude", "Add RSI to my SPY chart", 60), session: AGENT_SESSION }],
  };
  const frames: [string, unknown][] = [
    ["prompt", { text: "Add RSI to my SPY chart, mark the last breakout, and buy 1 share on the simulated account." }],
    call("t1", "mcp__taji__call", "pending"),
    call("t1", "mcp__taji__call", "completed"),
    call("t2", "mcp__taji__call", "pending"),
    call("t2", "mcp__taji__call", "completed"),
    call("t3", "mcp__taji__order", "pending"),
    call("t3", "mcp__taji__order", "completed"),
    chunk("agent_message_chunk", `RSI 14 is on, the breakout bar is marked, and 1 SPY filled at ${price} on taji_sim (simulated).`),
    ["done", { stopReason: "end_turn" }],
  ];
  return {
    tree,
    book: "taji_sim",
    // Left of the chart's right half and under its legend line, so the source chip, the breakout, the fill and the RSI's end stay in view.
    settings: { "taji.agent": "float", "taji.agent.adapter": "claude", "taji.agent.size": { w: 400, h: 470 }, "taji.agent.at": { x: 16, y: 140 } },
    chats: { [DESK]: { session: AGENT_SESSION, frames } },
  };
}
const readme = readmeScene();
SCENES.push(
  { id: "readme-card", title: "The repository's social card, 1280×640: SPY with RSI 14, the breakout marked, a simulated buy filled on taji_sim, and the conversation that did it", url: "?view=desk", ...readme, width: 1280, height: 640 },
);

/** SPY 5m top left, its ladder top right and its chain across the foot, the chart's last close the chain's spot. */
function readmePanes(): Tree {
  const tree: Tree = {
    ...chartScene("SPY", "5m", spotWalk(), EQUITY, []),
    [chainPath("equity:SPY")]: optionsChain("SPY", L_SPOT, L_EXPIRIES, Array.from({ length: 61 }, (_, i) => 550 + i)),
    ...bookAbout("SPY", "equity", L_SPOT, "100", (k) => 100 * (1 + ((k * 7) % 11))),
  };
  const layout = tree[`desk/${DESK}/layout`] as LayoutNode;
  return {
    ...tree,
    [`desk/${DESK}/layout`]: {
      ...layout,
      panes: [...layout.panes, { paneId: 2, kind: "ladder" }, { paneId: 3, kind: "chain" }],
      layout: { kind: "tree", value: { root: splitOf(10, "col", 10, splitOf(11, "row", 16, stackOf([1]), stackOf([2])), stackOf([3])), focused: 1 } },
    },
  };
}

/** SPY live on 1m off Alpaca beside five years of its daily bars off Databento. */
function readmeData(): Tree {
  // The last minute forming, so its close counts down on the last-price tag.
  const minutes = walk(220, 60, 665, 1, 0.01).map((row, i, all) => (i === all.length - 1 ? { ...row, closed: false } : row));
  const weekend = (t: number) => [0, 6].includes(new Date(t * 1000).getUTCDay());
  // A five-year climb to the 1m chart's last close, so the two read as one market; stamped at midnight ET, as the venue stamps a day.
  const days = walk(1260, 86_400, 1, 0.06, 0.0001, weekend).map((row, i, all) => {
    const at = (p: number) => Number(((p * minutes.at(-1)!.c * (0.6 + (0.4 * i) / (all.length - 1))) / all.at(-1)!.c).toFixed(2));
    return { ...row, t: row.t + 4 * 3600, o: at(row.o), h: at(row.h), l: at(row.l), c: at(row.c), v: row.v * 40_000 };
  });
  const live = chartScene("SPY", "1m", minutes, EQUITY, []);
  const daily = chartScene("SPY", "D", days, EQUITY, []);
  const [one, two] = [`desk/${DESK}/chart/1`, `desk/${DESK}/chart/2`];
  const layout = live[`desk/${DESK}/layout`] as LayoutNode;
  return {
    ...live,
    "data/coverage": coverageLinked(),
    "data/liveness": {
      state: "live",
      last_tick_utc: NOW,
      upstreams: [
        { provider: "alpaca", symbol: "SPY", timeframe: "1m", state: "live", last_tick_utc: NOW },
        { provider: "databento", symbol: "SPY", timeframe: "D", state: "live", last_tick_utc: NOW },
      ],
    },
    [`desk/${DESK}/layout`]: {
      ...layout,
      panes: [...layout.panes, { paneId: 2, kind: "chart", symbol: "SPY", timeframe: "D" }],
      layout: { kind: "tree", value: { root: splitOf(10, "row", 12, stackOf([1]), stackOf([2])), focused: 1 } },
    },
    [`${two}/view`]: { ...(daily[`${one}/view`] as object), visible_range: { start_utc: days[0]!.t, end_utc: days.at(-1)!.t } },
    [`${two}/series`]: { ...(daily[`${one}/series`] as object), source: "databento", session: "regular" },
    [`${two}/objects`]: [],
  };
}

SCENES.push(
  { id: "readme-panes", title: "The README's panes, 1280×800: SPY's chart, its ladder's sized book and its chain on one layout, one price across the three", url: "?view=desk", get tree() { return readmePanes(); }, book: PAPER, settings: { "taji.bar": "closed" }, width: 1280, height: 800 },
  { id: "readme-trading", title: "The README's trading, 1120×700: the position, its working orders, the plan's take and stop and two executions on the chart", url: "?view=desk", get tree() { return ordersScene(); }, book: PAPER, width: 1120, height: 700 },
  { id: "readme-data", title: "The README's data, 1120×700: SPY live on 1m off Alpaca beside five years of daily bars off Databento, each legend naming its source", url: "?view=desk", get tree() { return readmeData(); }, book: PAPER, settings: { "taji.bar": "closed" }, width: 1120, height: 700 },
);

// The README's clip (`clip.ts`), 1440×900: Robinhood Agentic linked, SPY live off it on four panes, and the agent's supply
// zone and sell limit, approved. Its scenes are the clip's cuts.
const CLIP_RH = "robinhood_live_00002";
/** Robinhood Agentic's live row bound, the only brokerage beside the sim row, its approvals on. */
const clipLink = (): Tree => ({
  ...emptyBook(CLIP_RH),
  link: linkWith({
    venues: { "robinhood-agentic": { provider: "robinhood-agentic", method: "oauth", source: "vault", sealed: { paper: false, live: true }, tier: null, plans: false } },
    accounts: [
      clone(ROWS[0]!),
      { ...PAPER_ROW, id: CLIP_RH, brokerage: "robinhood-agentic", alias: "Robinhood ····00002", arm: "live", live: true, tail: "00002", record: "robinhood-agentic", kind: "margin", approvals: true },
    ],
    data: { ...clone(root.link.data), databento: null },
  }),
  "data/coverage": {
    ...coverage,
    data: coverage.data.map((row) => ({ ...row, linked: ["robinhood-agentic", "yahoo", "edgar"].includes(row.provider) })),
    execution: coverage.execution.map((row) => ({ ...row, linked: row.venue === "robinhood-agentic" })),
  },
});
/** The live account holding 10 SPY long off 576.80, marked at `price`. */
function clipAccount(price: number): Tree {
  const basis = 576.8;
  const gain = (price - basis) * 10;
  return {
    [`trading/${CLIP_RH}/account`]: {
      ...(BASE["trading/taji_sim/account"] as object),
      account: CLIP_RH,
      arm: "live" as const,
      positions: [{ symbol: "SPY", net: "10", basis: basis.toFixed(2), venue_held: true, mark: price.toFixed(2), unrealized: gain.toFixed(2), pct: (((price - basis) / basis) * 100).toFixed(2), ticks: String(Math.round(gain * 10)), pnl_per_point: "10", tick: "0.01", desk_id: null }],
    },
  };
}
/** `readmePanes`' SPY, chain and book on one chart off Robinhood, the live account holding 10 SPY long. */
function clipDesk(): Tree {
  const tree = readmePanes();
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as Record<string, unknown>;
  const layout = tree[`desk/${DESK}/layout`] as LayoutNode;
  const quotes = tree["get/quotes"] as { parts: object[] };
  const rh = "robinhood-agentic";
  return {
    ...tree,
    ...clipLink(),
    ui: { ...(tree.ui as object), stage: "live" },
    "agent/adapters": AGENT_ON,
    [`desk/${DESK}/layout`]: { ...layout, panes: layout.panes.filter((pane) => pane.paneId === 1), layout: { kind: "tree", value: { root: stackOf([1]), focused: 1 } } },
    [`${chart}/series`]: { ...bars, source: rh },
    "data/liveness": { state: "live", last_tick_utc: NOW, upstreams: [{ provider: rh, symbol: "SPY", timeframe: "5m", state: "live", last_tick_utc: NOW }] },
    "get/depth": { ...(tree["get/depth"] as object), provider: rh },
    "get/trades": { ...(tree["get/trades"] as object), provider: rh },
    "get/quotes": { ...quotes, parts: quotes.parts.map((part) => ({ ...part, provider: rh })) },
    ...clipAccount(L_SPOT),
  };
}
/** SPY's hourly bars round the clock on weekdays, as Robinhood's 24-hour market trades it, to the 5m chart's last close. */
function clipHourly(): Record<string, unknown> {
  const weekend = (t: number) => [0, 6].includes(new Date((t - 4 * 3600) * 1000).getUTCDay());
  const rows = walk(120, 3600, L_SPOT, 3, 0.01, weekend);
  const by = L_SPOT - rows.at(-1)!.c;
  const shift = (p: number) => Number((p + by).toFixed(2));
  const hours = rows.map((row) => ({ ...row, o: shift(row.o), h: shift(row.h), l: shift(row.l), c: shift(row.c) }));
  const bars = clipDesk()[`desk/${DESK}/chart/1/series`] as Record<string, unknown>;
  return { ...bars, count: hours.length, extent: { first_utc: hours[0]!.t, last_utc: hours.at(-1)!.t }, rows: hours };
}
/** `clipDesk` as the clip's panes leave it: the Chart card added (SPY 1h), the Option chain dropped under the first chart
 *  and the Ladder right of the second, as `add_pane` placed them; `focused` the pane in focus (the ladder, last added). */
function clipPanes(focused = 6): Tree {
  const tree = clipDesk();
  const chart = (n: number) => `desk/${DESK}/chart/${n}`;
  const layout = tree[`desk/${DESK}/layout`] as LayoutNode;
  return {
    ...tree,
    [`desk/${DESK}/layout`]: {
      ...layout,
      chart_pane_id: 2,
      panes: [...layout.panes, { paneId: 2, kind: "chart", symbol: "SPY", timeframe: "1h" }, { paneId: 4, kind: "chain" }, { paneId: 6, kind: "ladder" }],
      layout: { kind: "tree", value: { root: splitOf(3, "row", 12, splitOf(5, "col", 12, stackOf([1]), stackOf([4])), splitOf(7, "row", 18, stackOf([2]), stackOf([6]))), focused } },
    },
    [`${chart(2)}/view`]: { ...(tree[`${chart(1)}/view`] as object), timeframe: "1h", visible_range: null },
    [`${chart(2)}/series`]: clipHourly(),
    [`${chart(2)}/objects`]: [],
  };
}
/** The agent's turn: its zone is the 5m chart's latest swing high today (no bar from three before it on goes higher, and
 *  its low is above the last close: price has not come back into it), that bar's low to high drawn to the last bar; the
 *  sell limit at the zone's middle, parked for approval, then working; and its chat's frames. */
function clipAgent() {
  const chart = `desk/${DESK}/chart/1`;
  const rows = (clipDesk()[`${chart}/series`] as { rows: Row[] }).rows;
  const open = NOW - ((NOW - 4 * 3600) % 86_400) + 9.5 * 3600;
  const swing = rows.findLast((row, i) => row.t >= open && row.l > rows.at(-1)!.c && rows.slice(i - 3).every((one) => one.h <= row.h))!;
  const [low, high] = [swing.l, swing.h];
  const limit = ((low + high) / 2).toFixed(2);
  const id = "0199a1b2-0000-7000-8000-0000000c11a1";
  const at = new Date((swing.t - 4 * 3600) * 1000).toISOString().slice(11, 16);
  const order = equity("SPY", "Sell", "10", { Limit: limit });
  const body = { account: CLIP_RH, symbol: "SPY", side: "sell", qty: "10", type: "limit", limit };
  const act = `SPY · SELL · LIMIT ${limit} · 10 shares · DAY`;
  const preview = { venue: null, fill: { model: "last", verdict: "rests", price: null, bar_utc: NOW }, net: null, natural: null, payoff: null, contract: null, warnings: [] };
  return {
    zone: {
      [`${chart}/objects`]: [{ id, kind: "rectangle", node: `${chart}/objects/${id}` }],
      [`${chart}/objects/${id}`]: {
        label: "supply",
        primitive: { kind: "rectangle", payload: { a: { kind: "time_price", time: swing.t, price: high }, b: { kind: "time_price", time: rows.at(-1)!.t, price: low } } },
        style: { color: 0xffff5f8a, opacity: 1, width: 1, line_style: "solid" },
      },
    } as Tree,
    approval: { approvals: [parked("01a1d1b3-aa55-76d7-a9a4-0000000c11a2", "orders/equity/place", body, CLIP_RH, act, preview, { session: AGENT_SESSION, agent: "claude", name: "Claude Code" }, "Approvals are on for this live account.", clipStakes(limit, act))] } as Tree,
    working: { [`trading/${CLIP_RH}/orders`]: [ours("0199a1b2-0000-7000-8000-0000000c11a3", order, "Acked", limit, { account: CLIP_RH, live: true, intent: { source: AGENT, kind: order } })] } as Tree,
    frames: [
      spoken("Find the nearest supply zone on SPY and place a limit to sell my 10 shares there."),
      call("t1", "mcp__taji__read", "pending"),
      call("t1", "mcp__taji__read", "completed"),
      call("t2", "mcp__taji__call", "pending"),
      call("t2", "mcp__taji__call", "completed"),
      call("t3", "mcp__taji__order", "pending"),
      call("t3", "mcp__taji__order", "completed"),
      chunk("agent_message_chunk", `Supply zone ${low.toFixed(2)}–${high.toFixed(2)}, the ${at} swing high on 5m. Your limit to sell 10 SPY at ${limit} is working on Robinhood.`),
      ["done", { stopReason: "end_turn" }],
    ] as [string, unknown][],
  };
}
let clipAgentBuilt: ReturnType<typeof clipAgent> | undefined;
export const clipAgentOf = () => (clipAgentBuilt ??= clipAgent());
/** The clip's tick `i`, one price for every pane: SPY a few cents about its last close (581.07 to 581.39, tick 0 the close),
 *  the book about it with each level's size moving a few hundred, a print at it, its day, the chain priced off it, and the
 *  position's mark and P&L. */
export function clipTick(i: number) {
  const price = Number((L_SPOT + Math.round(10 * Math.sin(i * 1.3) + 6 * Math.sin(i * 0.47)) / 100).toFixed(2));
  const book = bookAbout("SPY", "equity", price, "100", (k) => 100 * (1 + ((k * 7 + i * 3) % 11)));
  const depth = (book["get/depth"] as { rows: Record<string, unknown>[] }).rows;
  const [bid, ask] = [depth.find((row) => row.side === "bid")!, depth.find((row) => row.side === "ask")!];
  const ns = String((NOW + i + 1) * 1e9);
  return {
    price,
    depth,
    print: { symbol: "SPY", price: String(price), size: String(1 + ((i * 7) % 9)), exchange: null, conditions: [], ts_event: ns, ts_init: ns, delayed: false },
    day: { last: String(price), bid: bid.price as string, ask: ask.price as string, bid_size: bid.size as string, ask_size: ask.size as string },
    chain: { [chainPath("equity:SPY")]: optionsChain("SPY", price, L_EXPIRIES, Array.from({ length: 61 }, (_, k) => 550 + k)) },
    account: clipAccount(price),
  };
}
const CLIP = { url: "?view=desk", book: CLIP_RH, focus: true as const, width: 1440, height: 900, settings: { ...DOCK_SHOWN, "taji.bar": "closed", "taji.composer.hide": true, "taji.agent.adapter": "claude" } };
const clipAgentTree = (): Tree => ({ ...clipPanes(), [`agent/chats/${DESK}`]: [{ ...barChat(1, "claude", "Supply zone on SPY", 60), session: AGENT_SESSION }], voice: [OPENAI_VOICE] });
const CLIP_AGENT_SCENE = {
  ...CLIP,
  settings: { ...CLIP.settings, ...VOICE_KEPT, "taji.agent.at": { x: 16, y: 288 }, "taji.agent.size": { w: 450, h: 552 } },
  chats: { [DESK]: { session: AGENT_SESSION, frames: [] } },
  voice: [READY],
};
/** SPY's daily bars over twenty years to the 5m chart's last close: log-linear between made-up turns with a few percent of daily noise. */
function clipDaily(): Tree {
  const tree = clipDesk();
  const chart = `desk/${DESK}/chart/1`;
  const bars = tree[`${chart}/series`] as Record<string, unknown>;
  const layout = tree[`desk/${DESK}/layout`] as LayoutNode;
  const turns: [number, number][] = [[2006.75, 100], [2007.75, 120], [2008.75, 60], [2009.25, 70], [2010.25, 90], [2011.5, 110], [2012, 95], [2014, 140], [2015.5, 160], [2016, 145], [2018, 210], [2019, 180], [2020, 250], [2020.25, 170], [2022, 350], [2022.75, 260], [2024, 350], [2025, 450], [2025.25, 380], [2026, 500], [2026.25, 480], [2026.75, L_SPOT]];
  const weekend = (t: number) => [0, 6].includes(new Date(t * 1000).getUTCDay());
  const days = walk(5220, 86_400, 1, 1, 0.01, weekend);
  const hash = (i: number) => Math.sin(i * 12.9898) * 43_758.5453 - Math.floor(Math.sin(i * 12.9898) * 43_758.5453);
  const closes = days.map((day, i) => {
    const year = 1970 + day.t / (365.25 * 86_400);
    const k = Math.max(1, turns.findIndex(([at]) => at >= year));
    const [[y0, p0], [y1, p1]] = [turns[k - 1]!, turns[k]!];
    return Math.exp(Math.log(p0) + (Math.log(p1) - Math.log(p0)) * Math.min(1, Math.max(0, (year - y0) / (y1 - y0)))) * (1 + 0.02 * (hash(i) - 0.5));
  });
  // The last 120 closes eased onto the live price.
  const fit = L_SPOT / closes.at(-1)! - 1;
  const eased = closes.map((c, i) => (i < days.length - 120 ? c : c * (1 + (fit * (i - (days.length - 120))) / 119)));
  const rows: Row[] = days.map((day, i) => {
    const [o, c] = [eased[i - 1] ?? eased[i]!, eased[i]!];
    const [h, l] = [Math.max(o, c) * (1 + 0.004 * hash(i + 7)), Math.min(o, c) * (1 - 0.004 * hash(i + 11))];
    const at = (p: number) => Number(p.toFixed(2));
    return { t: day.t + 4 * 3600, o: at(o), h: at(h), l: at(l), c: at(c), v: 52_000_000 + Math.round(hash(i + 3) * 40_000_000) };
  });
  const shown = rows.slice(-1008);
  return {
    ...tree,
    [`desk/${DESK}/layout`]: { ...layout, panes: [{ paneId: 1, kind: "chart", symbol: "SPY", timeframe: "D" }] },
    [`${chart}/view`]: {
      ...(tree[`${chart}/view`] as object),
      timeframe: "D",
      bar_count: rows.length,
      visible_range: { start_utc: shown[0]!.t, end_utc: rows.at(-1)!.t },
      price_range: { low: String(Math.min(...shown.map((r) => r.l))), high: String(Math.max(...shown.map((r) => r.h))) },
    },
    [`${chart}/series`]: { ...bars, count: rows.length, extent: { first_utc: rows[0]!.t, last_utc: rows.at(-1)!.t }, rows },
    "data/liveness": { state: "live", last_tick_utc: NOW, upstreams: [{ provider: "robinhood-agentic", symbol: "SPY", timeframe: "D", state: "live", last_tick_utc: NOW }] },
  };
}
/** The backtest turn: the agent's SMA 200 on the daily chart and its alert at that average's last value (a price level, which
 *  the chart draws; an alert on the plot itself draws none), and its chat's frames. */
function clipBacktest() {
  const tree = clipDaily();
  const chart = `desk/${DESK}/chart/1`;
  const rows = (tree[`${chart}/series`] as { rows: Row[] }).rows;
  const id = "0199a1b2-0000-7000-8000-0000000c12a1";
  const bound = boundScene(() => [{ id, name: "MA", definition: indicator("sma").id, params: { period: 200 }, color: null, series: [{ name: "SMA", kind: "line", v: sma(rows, 200) }] }], tree);
  const name = "SPY closes above SMA 200";
  // The alert reads the average itself (`price` an indicator's plot, `of` absent: the price), as `AlertCondition` takes it.
  const plot: Kind = { indicator: { name: "sma@1", params: { period: 200 }, plot: "sma", title: "SMA 200 close" } };
  const tool = (call: string, route: string, input: object, answer: object): [string, unknown][] => {
    const _meta = { claudeCode: { toolName: route.startsWith("get/") ? "mcp__taji__read" : "mcp__taji__call" } };
    return [
      acp({ sessionUpdate: "tool_call", toolCallId: call, title: _meta.claudeCode.toolName, status: "pending", rawInput: { route, ...input }, _meta }),
      acp({ sessionUpdate: "tool_call_update", toolCallId: call, status: "completed", content: [{ type: "content", content: { type: "text", text: JSON.stringify(answer) } }], _meta }),
    ];
  };
  return {
    // What the mock's `add_indicator` binds for SMA 200: the entry `boundScene` draws, its id the kernel's to mint.
    binds: { [indicator("sma").id]: (({ id: _, ...entry }) => entry)((bound[`${chart}/series`] as { indicators: Indicator[] }).indicators[0]!) },
    alert: { [`desk/${DESK}/watches`]: [alertRow("0199a1b2-0000-7000-8000-0000000c12a2", "SPY", "crosses_up", plot, { name, interval: "D", spot: L_SPOT, source: "robinhood-agentic", message: defaultMessage("SPY", "crosses_up", plot, null, { interval: "D" }) })] } as Tree,
    // The Alerts pane beside the chart, the one place the window lists an alert that reads a plot: it draws no line on the plot.
    pane: { [`desk/${DESK}/layout`]: besideChart(tree, ["alerts"], 15)[`desk/${DESK}/layout`] } as Tree,
    say: (text: string) => chunk("agent_message_chunk", text),
    ask: "Backtest buying SPY when it closes back above its 200-day average, over the last 20 years. Then watch for the next one.",
    lead: "Reading SPY's daily bars with `at` and `store_only: true`, so each read is as of that day and no signal sees a later close.",
    answer:
      "**A small edge, and not a reliable one.** Over 2006 to 2026 SPY closed back above its 200-day average 41 times. Twenty trading days later it was up a median 1.1%, against 0.9% for any day. These are my estimates from daily closes.\n\n| 20 days after | Reclaim | Any day |\n|---|---|---|\n| Signals | 41 | 5,030 |\n| Median return | +1.1% | +0.9% |\n| Hit rate | 64% | 66% |\n| Worst 20-day return | -21.4% | -33.7% |\n\nThe gap is 0.2 points over 41 overlapping signals: small, and not significant on its own.",
    tail: "I added SMA 200 to your daily chart, set an alert for when SPY closes back above it, and opened your alerts beside the chart. I'll tell you on the next reclaim.",
    calls: {
      read: tool("t1", "get/bars", { query: { symbols: "equity:SPY", timeframe: "D", from: "2006-09-30", at: "2026-09-30", store_only: true } }, { meta: { timeframe: "D", source: "robinhood-agentic" }, rows: "5,220" }),
      sma: tool("t2", `verb/desk/${DESK}/chart/1/add_indicator`, { body: { definition: "sma@1", params: { period: 200 } } }, { id }),
      alert: tool("t3", `verb/desk/${DESK}/watches/add`, { body: { symbol: "equity:SPY", when: "crosses_up", price: plot, interval: "D", name } }, { node: `desk/${DESK}/watches` }),
      pane: tool("t4", `verb/desk/${DESK}/layout/add_pane`, { body: { kind: "alerts" } }, { node: `desk/${DESK}/layout`, pane_ids: [2] }),
    },
    tree,
  };
}
let clipBacktestBuilt: ReturnType<typeof clipBacktest> | undefined;
export const clipBacktestOf = () => (clipBacktestBuilt ??= clipBacktest());
SCENES.push(
  { id: "clip-link", title: "The clip's first cut: Connections with nothing linked, Robinhood Agentic's brief a Link away", url: "?view=connections", get tree() { return { ...NOTHING_LINKED, flows: robinhoodAgenticFlow(), voice: [OPENAI_VOICE] }; }, width: 1440, height: 900 },
  { id: "clip-linked", title: "The clip's Connections past the sign-in: Robinhood Agentic linked, its live account bound", url: "?view=connections&provider=robinhood-agentic", get tree() { return { ...NOTHING_LINKED, ...clipLink(), voice: [OPENAI_VOICE] }; }, width: 1440, height: 900 },
  { id: "clip-desk", title: "The clip's desk: SPY 5m live off Robinhood Agentic, 10 SPY held on its live account, All panes a press away", ...CLIP, get tree() { return clipDesk(); }, get timeframes() { return { "1h": clipHourly() as BarsNode }; } },
  {
    id: "clip-agent",
    title: "The clip's agent: the four panes, the composer hidden behind the orb, OpenAI's voice linked and ready",
    ...CLIP_AGENT_SCENE,
    get tree() { return clipAgentTree(); },
  },
  {
    id: "clip-voiced",
    title: "clip-agent with the conversation shown and voice on, as the clip's agent turn reloads it (`?frames=`)",
    ...CLIP_AGENT_SCENE,
    get tree() { return clipAgentTree(); },
    settings: { ...CLIP_AGENT_SCENE.settings, "taji.agent": "float" },
    ...VOICE_ON,
  },
  {
    id: "clip-backtest",
    title: "The backtest clip's desk: one live SPY daily chart over twenty years, the agent's float open on an empty chat",
    ...CLIP,
    get tree() { return { ...clipBacktestOf().tree, [`agent/chats/${DESK}`]: [{ ...barChat(2, "claude", "SPY 200-day backtest", 60), session: AGENT_SESSION }] }; },
    settings: { ...CLIP.settings, "taji.agent": "float", "taji.agent.at": { x: 16, y: 288 }, "taji.agent.size": { w: 450, h: 552 } },
    chats: { [DESK]: { session: AGENT_SESSION, frames: [] } },
    get binds() { return clipBacktestOf().binds; },
  },
  {
    id: "clip-phone",
    title: "The clip's Remote Control: the same desk on the phone as the order waits, Needs you · 1 on the chip, the zone on its chart",
    url: "?view=desk",
    book: CLIP_RH,
    // The phone opens on the focused pane: the 5m chart, where the zone is.
    get tree() { return { ...clipAgentTree(), ...clipAgentOf().zone, ...clipAgentOf().approval, [`desk/${DESK}/layout`]: clipPanes(1)[`desk/${DESK}/layout`] }; },
    get chats() { return { [DESK]: { session: AGENT_SESSION, frames: clipAgentOf().frames.slice(0, 6) } }; },
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
    press: ["Not now"],
  },
);

const SITE_RH = "robinhood_4417";
/** The landing film's book: a Robinhood account (Taji's paper ledger trading as it) holding the paper desk's money, no orders, and the link naming it. */
const SITE_BOOK = {
  id: SITE_RH,
  tree: {
    ...emptyBook(SITE_RH),
    [`trading/${SITE_RH}/account`]: { ...(deskScene("paper", 0)[`trading/${PAPER}/account`] as object), account: SITE_RH },
    link: linkWith({
      venues: { ...clone(root.link.venues), "robinhood-agentic": { ...ALPACA, provider: "robinhood-agentic" } },
      accounts: [clone(ROWS[0]!), { ...PAPER_ROW, id: SITE_RH, brokerage: "robinhood-agentic", alias: "Robinhood ····4417", tail: "4417", record: "robinhood-agentic", classes: ["equity", "option", "future", "future_option"] }],
    }),
  },
};
SCENES.push(...siteScenes({ futures: futuresScene(), footprint: footprintScene(FOOT_READ), quote: quoteBody, start: started("claude"), book: SITE_BOOK }));
/** `FOOT_PLUGIN` with the absorption layer and product the landing film shows. */
const SITE_FLOW_PLUGIN = pluginRow("taji-orderflow", {
  layers: [...FOOT_PLUGIN.layers.map((one) => one.id), "taji-orderflow.absorption"],
  products: [...FOOT_PLUGIN.products.map((one) => one.product), "taji-orderflow.absorption"],
});
const SITE_LEVELS = { desk: SCENES.find((one) => one.id === "site-desk-flow")!, layered: layersChart, bound: boundScene, plugins: [SITE_FLOW_PLUGIN, GEX_PLUGIN] };
SCENES.push(...siteLevelsScenes(SITE_LEVELS));
SCENES.push(...siteEdgeScenes({ desk: SCENES.find((one) => one.id === "site-tools-built")!, layered: layersChart }));
export const SITE_TRADE = siteTrade({ desk: SCENES.find((one) => one.id === "site-tools-built")!, levels: SITE_LEVELS, quote: quoteBody, alert: alertRow });
SCENES.push(...SITE_TRADE.scenes);

/** `tree` with the feature plugins listed after the build's, each layer's and pane's readiness the kernel's for the
 *  fixture's links or `over`'s, and their layers after `builtins` (the catalog's, else these) in its Desk's catalog. */
function withFeatures(tree: Tree, builtins: object[] = CATALOG, over: Parameters<typeof featureRows>[0] = {}): Tree {
  return { ...tree, plugins: [...pluginRows, ...featureRows(over)], [`desk/${DESK}/catalog`]: [...builtins, ...featureCatalog(over)] };
}
/** Five built-ins, so a scene's catalog shows its plugin groups without a scroll. */
const FEW_BUILTINS = CATALOG.filter((row) => ["bollinger", "ema", "rsi", "sma", "vwap"].includes(row.indicator.name));
const READY_AAPL = walk(78, 300, 228, 1.6, 0.01);
const READY_CALL = walk(120, 86_400, 6.4, 2.1, 0.01);
/** Liquidity bound on AAPL 5m, where nothing linked serves equities' order book live: its read refused as the kernel words it. */
const readyLegend = (): Tree =>
  withFeatures(
    layersChart(
      [{ id: "0199a1b2-0000-7000-8000-0000000007a1", layer: "taji-orderflow.liquidity", name: "Liquidity", product: "taji-orderflow.depth", query: "symbols=equity:AAPL", style: {} }],
      [],
      {},
      { symbol: "AAPL", timeframe: "5m", rows: READY_AAPL, spec: EQUITY },
    ),
  );
/** The sector map beside AAPL 5m with SSGA, which alone serves index members, linked and its data turned off. */
const sectorsOff = (): Tree => {
  const tree = besideChart(canvasScene(stackOf([1]), [AAPL_5M], 1), ["taji-sectors.map"]);
  return withFeatures({ ...tree, link: { ...(tree.link as LinkNode), data: dataOff("ssga") } }, CATALOG, SSGA_OFF_READINESS);
};
/** The sheet's plugin reads over `NOTHING_LINKED`: the feature plugins installed (`held`), or Order flow offered. */
const sheetOf = (held: boolean): Tree => featureSheet(held);
const NOT_SERVED_DEPTH = { status: 501, body: { error: "not_served", product: "depth", class: "equity", skipped: [], reason: "no linked provider serves depth" } };
const SSGA_OFF = { status: 501, body: { error: "not_served", product: "constituents", class: "index", skipped: [{ provider: "ssga", reason: "ssga data is off: turn it on in Connections" }], reason: "ssga: ssga data is off: turn it on in Connections" } };

SCENES.push(
  {
    id: "readiness-catalog-equity",
    title: "Indicators on AAPL 5m with Alpaca, Yahoo and SSGA linked: the plugin layers under Plugins, the seven ready first, then Liquidity, Best bid and ask and Book, each naming the providers with an order book and a Link",
    url: "?view=desk",
    get tree() { return withFeatures(chartScene("AAPL", "5m", READY_AAPL, EQUITY, []), FEW_BUILTINS); },
    book: PAPER,
    press: ["Indicators"],
    height: 1000,
    // Up from no row lights the last, Liquidity, and scrolls the list to it.
    key: "ArrowUp",
  },
  {
    id: "readiness-catalog-future",
    title: "Indicators on ESZ26 5m: Prints and Footprint and the order book layers all needing a link, each in the kernel's words, and the five layers that read no futures folded under Not for futures",
    url: "?view=desk",
    get tree() { return withFeatures(chartScene("ESZ26", "5m", walk(78, 300, 6030, 6, 0.25), { ...EQUITY, class: "future", tick: 0.25, multiplier: 50 }, []), FEW_BUILTINS); },
    book: PAPER,
    press: ["Indicators"],
    height: 1000,
  },
  {
    id: "readiness-catalog-option",
    title: "Indicators on the AAPL 17 Oct 25 190 call: no plugin layer reads options, so all ten are under Not for options, unfolded, each greyed with its reason as its tip",
    url: "?view=desk",
    get tree() { return withFeatures(chartScene(CALL_190, "5m", walk(78, 300, 6.4, 0.6, 0.01), OPTION_SPEC, []), FEW_BUILTINS); },
    book: PAPER,
    press: ["Indicators", "Not for options"],
    height: 1000,
  },
  {
    id: "readiness-legend",
    title: "Liquidity bound on AAPL 5m with no order book linked: its legend row's ! opened on the kernel's Needs order book on equities: link the five providers that serve one",
    url: "?view=desk",
    get tree() { return readyLegend(); },
    book: PAPER,
    unread: { "get/taji-orderflow.depth": NOT_SERVED_DEPTH },
    width: 960,
    height: 600,
    press: ["What Liquidity needs"],
  },
  {
    id: "readiness-style-footprint",
    title: "The bar style menu on the AAPL 190 call's daily chart: Volume footprint disabled, its tip saying the footprint draws on equities, futures and crypto",
    url: "?view=desk",
    get tree() { return withFeatures(chartScene(CALL_190, "D", READY_CALL, OPTION_SPEC, [])); },
    book: PAPER,
    width: 960,
    height: 860,
    press: ["Bar's style"],
  },
  {
    id: "readiness-connections",
    title: "Connections filtered on Schwab, unlinked, on Equities: beside the orders it adds, the plugin features it readies: Liquidity, Best bid and ask, Book",
    url: "?view=connections&provider=schwab&class=equity",
    get tree() { return withFeatures(CONNECTIONS); },
    height: 1100,
  },
  {
    id: "readiness-link-brief",
    title: "The Schwab brief: after the orders and data it adds, the plugin features it readies: Liquidity, Best bid and ask, Book on equities",
    url: "?form=schwab",
    get tree() { return withFeatures({ ...BASE, flows: schwabFlow(0) }); },
  },
  {
    id: "readiness-pane-sectors",
    title: "The sector map with SSGA's data turned off: Needs index members on indexes: turn on SSGA, in place of the kernel's refusal",
    url: "?view=desk",
    get tree() { return sectorsOff(); },
    unread: { "get/constituents": SSGA_OFF },
    plugin: () => import("../../../plugins/taji-sectors/ui/plugin"),
    book: PAPER,
  },
  {
    id: "readiness-plugins-installed",
    title: "Plugins in the sheet with no order book linked: Order flow installed says in the kernel's words that its order book layers need a link on equities, with Link, Dark pool is ready on equities, Brief and Echo (off) say nothing new",
    url: "sheet/?form=plugins",
    get tree() { return { ...NOTHING_LINKED, ...sheetOf(true) }; },
  },
  {
    id: "readiness-plugins-consent",
    title: "Order flow's consent page with no order book linked: What it needs, a line per class in the kernel's words: the order book layers needing a link on equities, futures and crypto, with Link, above the kernel's lines",
    url: "sheet/?form=install&target=taji-orderflow",
    get tree() { return { ...NOTHING_LINKED, ...sheetOf(false) }; },
  },
);

const STAT_HISTORY = statsHistory(NOW);
const STAT_PANES = statsPanes(`desk/${DESK}/chart/1`, STAT_HISTORY);
const STATS_LINKED = { url: "?view=desk", book: PAPER, width: 1440, height: 900 };
/** `tree` with SPY's chain priced off the strip's IV. */
const statsChain = (tree: Tree): Tree => ({ ...tree, [chainPath("equity:SPY")]: optionsChain("SPY", L_SPOT, L_EXPIRIES, Array.from({ length: 61 }, (_, i) => 550 + i), true, SPY_SMILE) });
SCENES.push(
  {
    id: "optstats-strip-ready",
    title: "SPY's chain with IBKR linked: the head's strip under the underlying, IV 15%, IV Rank 25, IV Pctl 40, HV 12%, P/C Vol 1.33, P/C OI 1.5, Opt Vol and OI in millions, via Interactive Brokers at 10:42 AM",
    ...STATS_LINKED,
    get tree() { return statsStrip(statsChain(legendScene()), coverage, "ready"); },
  },
  {
    id: "optstats-strip-mixed",
    title: "SPY's chain with Alpaca and IBKR linked: Alpaca's volumes and P/C Vol, IBKR's IV, ranks, HV and open interest, each tip naming its own provider, via Alpaca and Interactive Brokers",
    ...STATS_LINKED,
    get tree() { return statsStrip(statsChain(legendScene()), coverage, "mixed"); },
  },
  {
    id: "optstats-strip-mixed-tip",
    title: "The mixed strip's IV hovered: its tip defines it and says Stated by Interactive Brokers",
    ...STATS_LINKED,
    get tree() { return statsStrip(statsChain(legendScene()), coverage, "mixed"); },
    hover: '[data-eid="options.stat"][data-stat="iv"]',
  },
  {
    id: "optstats-strip-partial",
    title: "SPY's chain with Massive linked, which serves open interest alone: OI and P/C OI shown, the IV, HV and volume cells —, each tip naming who serves it",
    ...STATS_LINKED,
    get tree() { return statsStrip(statsChain(legendScene()), coverage, "partial"); },
  },
  {
    id: "optstats-strip-none",
    title: "SPY's chain with no linked provider serving option statistics: the strip is the kernel's Needs option statistics on equities sentence with its Link",
    ...STATS_LINKED,
    get tree() { return statsStrip(statsChain(legendScene()), coverage, "none"); },
  },
  {
    id: "optstats-strip-narrow",
    title: "The ready strip in a 360px Options pane beside the chart: its pairs wrap, the source on its own line",
    url: "?view=desk",
    book: PAPER,
    width: 1290,
    get tree() { return statsStrip(besideChart(statsChain(chartScene("SPY", "5m", spotWalk(), EQUITY, [])), ["chain"], 15), coverage, "ready"); },
  },
  {
    id: "optstats-chart",
    title: "SPY daily over a year: IV rank off Interactive Brokers and put/call volume off Alpaca, each its lower pane, each legend naming its provider off the stream's `provider` metadata",
    url: "?view=desk",
    book: PAPER,
    width: 1440,
    height: 900,
    get tree() { return { ...chartScene("SPY", "D", STAT_HISTORY.rows, EQUITY, STAT_PANES.indicators), ...STAT_PANES.nodes }; },
  },
  {
    id: "optstats-catalog",
    title: "Indicators on SPY daily, searched for implied volatility: the three Volatility scripts with the readiness the kernel serves, Implied volatility and IV percentile needing IBKR, IV rank served by no provider",
    url: "?view=desk",
    book: PAPER,
    height: 1000,
    get tree() { return chartScene("SPY", "D", STAT_HISTORY.rows, EQUITY, []); },
    click: { at: '[data-eid="w.1.indicators"]' },
    enter: { selector: '[data-eid="indicators.input"]', text: "implied volatility" },
  },
  {
    id: "optstats-catalog-volume",
    title: "Indicators on SPY daily, searched for put/call: Put/call ratio under Volume with the readiness the kernel serves",
    url: "?view=desk",
    book: PAPER,
    height: 1000,
    get tree() { return chartScene("SPY", "D", STAT_HISTORY.rows, EQUITY, []); },
    click: { at: '[data-eid="w.1.indicators"]' },
    enter: { selector: '[data-eid="indicators.input"]', text: "put/call" },
  },
);

/** Indicators on AAPL 5m with the Desk's verdict on each row: most untested, the simple average tested, its sentence too long for the row. */
const REACH_CATALOG = CATALOG.filter((row) => ["accdist", "bollinger", "ema", "macd", "rsi", "sma", "vwap"].includes(row.indicator.name)).map((row) => ({
  ...row,
  badge:
    row.indicator.name === "sma"
      ? { tested: true, study: "reach-study", at_utc: 1_700_000_000, text: "tested on AAPL, MSFT, NVDA, crosses above the 50-bar mean: Close above its 20-bar mean: 61% up over 5 bars against 52% for any bar, 214 signals" }
      : { tested: false, study: null, at_utc: null, text: "untested" },
}));
SCENES.push({
  id: "reach-catalog",
  title: "Indicators on AAPL 5m: each row's badge after its title, untested in muted caption text, the simple average's tested sentence cut with an ellipsis",
  url: "?view=desk",
  get tree() { return { ...chartScene("AAPL", "5m", READY_AAPL, EQUITY, []), [`desk/${DESK}/catalog`]: REACH_CATALOG }; },
  book: PAPER,
  press: ["Indicators"],
});

/** `approvalsScene`'s live buy alone, staged after the agent read two Desk customs: one untested, one a study tested. */
function reachApproval(): Tree {
  const tree = approvalsScene();
  const read = (name: string, badge: { tested: boolean; study: string | null; at_utc: number | null; text: string }) => ({ origin: "yours", name, badge, lead: `Read ${name}, written on this desk: `, said: `Read ${name}, written on this desk: ${badge.text}`, reach: null });
  const [buy] = tree.approvals as Record<string, unknown>[];
  const origin = [
    read("tilt_20@2", { tested: false, study: null, at_utc: null, text: "untested" }),
    read("gap_fill@1", { tested: true, study: "reach-gap", at_utc: NOW - 86_400, text: "tested on equity:TUSK, equity:QRV, equity:HDX, gap_fill@1 Crossing 0.00: up 34 of 52 times; any 5 days, 27 of 52: more often than usual" }),
  ];
  return { ...tree, "agent/adapters": AGENT_ON, approvals: [{ ...buy, origin }] };
}

/** `approvalsScene`'s live buy alone, staged after the agent read two written plugins' products: a source whose second version added a host, and a backend reaching none. */
function writtenApproval(): Tree {
  const tree = approvalsScene();
  const lead = (name: string) => `Read ${name}, written on this machine: `;
  const reach = "Reaches a.example.com, b.example.com. New in levels@2: b.example.com.";
  const [buy] = tree.approvals as Record<string, unknown>[];
  const origin = [
    { origin: "yours", name: "levels@2", badge: null, lead: lead("levels@2"), said: `${lead("levels@2")}${reach.slice(0, -1)}`, reach },
    { origin: "yours", name: "calc@1", badge: null, lead: lead("calc@1"), said: "Read calc@1, written on this machine", reach: null },
  ];
  return { ...tree, "agent/adapters": AGENT_ON, approvals: [{ ...buy, origin }] };
}
SCENES.push(
  {
    id: "reach-approval",
    title: "The live AAPL buy's card: under its why, two captions in the why's type, Read tilt_20@2, written on this desk: untested, and gap_fill@1's tested sentence cut with an ellipsis; Decline and Place order where they were",
    url: "?view=desk",
    get tree() { return reachApproval(); },
  },
  {
    id: "reach-approval-written",
    title: "The live AAPL buy's card after the agent read two written plugins: under its why, Read levels@2, written on this machine: and the hosts it reaches, b.example.com new in @2; then Read calc@1, written on this machine, reaching none; no badge on either",
    url: "?view=desk",
    get tree() { return writtenApproval(); },
  },
  {
    id: "reach-approval-phone",
    title: "The approval's deep link on the phone: the live AAPL buy's sheet, under its why the two origin lines, the tested one wrapping whole, Place order over Decline",
    url: `?view=desk&approve=${APPROVED}`,
    get tree() { return reachApproval(); },
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
  },
);

// The wire fixture's list carries a product column (Call wall) and a tool column (Movers · Gap); AAPL alone has a cell in each.
SCENES.push(
  {
    id: "reach-watchlist",
    title: "The Watchlist beside ES.c.0: Call wall and Movers · Gap after the figures, AAPL's 240 and 10, every other row empty under them",
    url: "?view=desk",
    get tree() { return besideChart(watchlistScene(), ["watchlist"], 12); },
    book: PAPER,
  },
  {
    id: "reach-watchlist-phone",
    title: "The Watchlist's settings on the phone: under the figures' boxes, Remove Call wall and Remove Movers · Gap, each a 44px row",
    ...PHONE_WATCH, get tree() { return paneFront(besideChart(watchlistScene(), ["watchlist"]), "watchlist"); },
    press: ["Not now", "Watchlist settings"],
  },
);

/** The chart beside a docked `taji.card` holding `run`, its study as the desk serves it. */
const cardScene = (run: typeof ABOVE): Tree => ({
  ...canvasScene(splitOf(10, "row", 13, stackOf([1]), stackOf([2])), [AAPL_5M, { paneId: 2, kind: "taji.card", props: { study: run.id }, title: run.card!.rows[0]!.lead }], 2),
  [`desk/${DESK}/studies/${run.id}`]: run,
});

SCENES.push(
  {
    id: "stock-card",
    title: "A path study's card beside the chart, over the floor: the lead and the horizon in counts beside the base rate, the 10th to 90th and 25th to 75th bands with the median line, today's place, the end returns in 1% bins beside the base's outline with the median marked and the EV in percent, the fixed line at the foot",
    url: "?view=desk",
    book: PAPER,
    height: 1400,
    get tree() { return cardScene(ABOVE); },
  },
  {
    id: "stock-card-narrowed",
    title: "A narrowed study's card: the accent line over the lead says Only where net gamma is above 0",
    url: "?view=desk",
    book: PAPER,
    get tree() { return cardScene({ ...ABOVE, card: { ...ABOVE.card!, narrowed: "Only where net gamma is above 0" } }); },
  },
  {
    id: "stock-card-net",
    title: "A sided study's card where quotes were read: the EV cell's second line, the edge net of the quoted spread over the 52 of 64 periods a quote was read for",
    url: "?view=desk",
    book: PAPER,
    height: 1400,
    get tree() { return cardScene({
      ...ABOVE,
      card: {
        ...ABOVE.card!,
        rows: ABOVE.card!.rows.map((row) => ({ ...row, edge: row.edge && { ...row.edge, net: { n: 52, wins: 31, points: 2.61, usd: 261, ret: row.edge.ret - 0.0012, spread: 0.0012 } } })),
      },
    }); },
  },
  {
    id: "stock-card-v2",
    title: "A real path study's v2 card (the wire fixture's desk-study): the head's hits as dots beside the base's, the verdict and the first split's chips, the paths and the moves in price-unit bins beside the base outline, what moves the odds, the most similar days and today against them",
    url: "?view=desk",
    book: PAPER,
    height: 3000,
    // JSON imports widen string literals; the kernel's own test holds the fixture to the route's type.
    get tree() { return cardScene(deskStudy as unknown as typeof ABOVE); },
  },
  {
    id: "stock-card-floor",
    title: "A path study's card under the floor: the kernel's sentence naming the 23 periods, no bands and no distribution, each case drawn and listed singly, a symbol not measured with the providers tried",
    url: "?view=desk",
    book: PAPER,
    height: 1600,
    get tree() { return cardScene(UNDER); },
  },
  {
    id: "stock-card-stated",
    title: "A kept path study's card over rows a networked source stated the times of: the kernel's sentence that Taji cannot check those times leads, then the count since Keep",
    url: "?view=desk",
    book: PAPER,
    height: 1400,
    get tree() { return cardScene(STATED); },
  },
  {
    id: "stock-card-recorded",
    title: "A path study's card over history the recorder began: the kernel's sentence 'Recorded history starts on 2026-03-02.' right under the span line, the detail line's counts on their own line",
    url: "?view=desk",
    book: PAPER,
    height: 1400,
    get tree() { return cardScene({ ...ABOVE, card: { ...ABOVE.card!, recorded_from: "Recorded history starts on 2026-03-02." } }); },
  },
  {
    id: "stock-card-implied",
    title: "An earnings card: each case's options-implied move as ±4.1% beside its return, blank where none is held, and the kernel's sentence naming how many reports are held under where recorded history starts",
    url: "?view=desk",
    book: PAPER,
    height: 1600,
    get tree() { return cardScene({
      ...UNDER,
      card: {
        ...UNDER.card!,
        recorded_from: "Recorded history starts on 2026-03-02.",
        implied_moves: "Implied moves: held for 2 of 23 reports. Option chains are recorded from 2026-03-02.",
        rows: UNDER.card!.rows.map((row) =>
          row.finding.state === "insufficient" ? { ...row, finding: { ...row.finding, cases: row.finding.cases.map((one, i, all) => (i >= all.length - 2 ? { ...one, implied: 0.041 } : one)) } } : row,
        ),
      },
    }); },
  },
  {
    id: "stock-card-scroll",
    title: "A path study's card in a short pane: its body scrolls, and the card is a tab stop so a key can scroll it",
    url: "?view=desk",
    book: PAPER,
    height: 500,
    get tree() { return cardScene(ABOVE); },
  },
);

/** The chart with four answers in no layout, opened a few minutes apart: the stored table, the under-the-floor card, the
 *  table again under another title, then the path card, opened and focused last, so shown. */
const answersScene = (): Tree => {
  const tree = canvasScene(stackOf([1]), [AAPL_5M], 1);
  const layout = tree[`desk/${DESK}/layout`] as LayoutNode;
  const table = { source: { table: STOCK_TABLE.id }, columns: [], sort: { column: "pe", dir: "asc" } };
  const answers = (
    [
      [10, "taji.table", table, STOCK_TABLE.title],
      [11, "taji.card", { study: UNDER.id }, UNDER.card!.rows[0]!.lead],
      [12, "taji.table", { ...table, sort: { column: "change", dir: "desc" } }, "Movers today: biggest change first"],
      [13, "taji.card", { study: ABOVE.id }, ABOVE.card!.rows[0]!.lead],
    ] as const
  ).map(([pane_id, kind, props, title], i) => ({ pane_id, kind, props, title, chat: null, at_utc: NOW - 600 + i * 120, last_focus_utc: NOW - 600 + i * 120, lease: null }));
  return {
    ...tree,
    [`desk/${DESK}/tables/${STOCK_TABLE.id}`]: STOCK_TABLE,
    [`desk/${DESK}/studies/${ABOVE.id}`]: ABOVE,
    [`desk/${DESK}/studies/${UNDER.id}`]: UNDER,
    [`desk/${DESK}/layout`]: { ...layout, answers, shown: 13 },
  };
};

SCENES.push(
  {
    id: "answers-strip",
    title: "Four answers over the chart: the strip of chips in the order they opened, the path card's chip current and its frame open under it on the popup's glass, Collapse, Keep and Dismiss in its head",
    url: "?view=desk",
    book: PAPER,
    get tree() { return answersScene(); },
  },
  {
    id: "answers-phone",
    title: "The answers on the phone: their chips after the chart's in the strip, the path card's tapped and open in a sheet at half, Dismiss and Keep at its foot",
    url: "?view=desk",
    get tree() { return answersScene(); },
    book: PAPER,
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
    press: ["Not now"],
    click: { at: '[data-eid="ph.answer.13"]' },
  },
);

/** AAPL's 1m session to NOW, opened at 13:30 UTC on a gap up from a 184.10 prior close. */
const GAP_BARS = walk(376, 60, 187, 1.6, 0.01);
const GAP_OPEN = GAP_BARS[0]!.t;
/** A gap-day study on AAPL from the first minute's close to 388 minutes on, over the floor: at each offset the past days'
 *  returns at the 10th, 25th, 50th, 75th and 90th percentiles, partly filling into the close. */
const GAP_QUANTILES = Array.from({ length: 389 }, (_, k) => [-1.28, -0.67, 0, 0.67, 1.28].map((z) => Math.round((-0.002 * (k / 388) + z * 0.005 * Math.sqrt(k / 388)) * 10_000) / 10_000));
const GAP: typeof ABOVE = {
  ...ABOVE,
  id: "st-gap",
  spec: { ...ABOVE.spec, events: { ...ABOVE.spec.events, timeframe: "1m" }, measure: { path: { span: [0, 388] } }, horizons: "session" },
  card: {
    ...ABOVE.card!,
    timeframe: "1m",
    bar: "minute",
    rows: [
      {
        ...ABOVE.card!.rows[0]!,
        horizon: "session",
        lead: "filled 23 of 64 times; any day, 18 of 64",
        paths: { ...ABOVE.card!.rows[0]!.paths!, span: [0, 388], quantiles: GAP_QUANTILES, today: { symbol: "equity:AAPL", at: GAP_OPEN, offset: 375, price: GAP_BARS[0]!.c, ret: GAP_BARS.at(-1)!.c / GAP_BARS[0]!.c - 1, through_utc: GAP_BARS.at(-1)!.t, percentile: 0.58 } },
      },
    ],
  },
};
/** Each offset's band row, priced off the entry and dated a minute apart from it, into the right margin past NOW, with its 64
 *  lines on the quantiles' own model (line j at z = −2 + 4j/63) and how many of them lie within its p25–p75. */
const GAP_PATHS = GAP_QUANTILES.map((at, k) => {
  const [p10, p25, median, p75, p90] = at.map((q) => Math.round(GAP_BARS[0]!.c * (1 + q) * 100) / 100) as [number, number, number, number, number];
  const lines = Array.from({ length: 64 }, (_, j) => GAP_BARS[0]!.c * (1 - 0.002 * (k / 388) + (-2 + (4 * j) / 63) * 0.005 * Math.sqrt(k / 388)));
  const inside = lines.filter((line) => line >= p25 && line <= p75).length;
  return { ts_utc: GAP_OPEN + k * 60, p10, p25, median, p75, p90, n: 64, inside, lines, near: 0, knowable_utc: GAP_OPEN + 60 };
});
const GAP_SESSION = { ts_utc: GAP_OPEN, open: 186.2, prior_close: 184.1, prior_high: 185.7, prior_low: 182.9, week_high: 186.9, week_low: 181.2, month_high: 188.3, month_low: 178.4, swing_above: 188.05, swing_below: 183.5, knowable_utc: GAP_OPEN + 60 };

/** AAPL 1m under the gap-day card, shown, its lease drawing the path bands and the session levels on chart 1. */
const answersBands = (): Tree => {
  const tree = chartScene("AAPL", "1m", GAP_BARS, EQUITY, []);
  const layout = tree[`desk/${DESK}/layout`] as LayoutNode;
  const lease = {
    chart: 1,
    symbol: "equity:AAPL",
    layers: [
      { definition: "taji.path_bands", params: { study: GAP.id }, read: { product: "taji.paths", query: `study=${GAP.id}` } },
      { definition: "taji.session_levels", params: {}, read: { product: "taji.sessions", query: "" } },
    ],
  };
  const answers = [{ pane_id: 13, kind: "taji.card", props: { study: GAP.id }, title: "Gap day: AAPL", chat: null, at_utc: NOW - 120, last_focus_utc: NOW - 120, lease }];
  return {
    ...tree,
    plugins: [...((tree.plugins as unknown[] | undefined) ?? []), pluginRows.find((p) => p.id === "taji")!],
    "get/taji.paths": { rows: GAP_PATHS },
    "get/taji.sessions": { rows: [GAP_SESSION] },
    [`desk/${DESK}/studies/${GAP.id}`]: GAP,
    [`desk/${DESK}/layout`]: { ...layout, answers, shown: 13 },
  };
};

SCENES.push({
  id: "answers-bands",
  title: "A gap-day card shown over AAPL 1m and collapsed to its chip: its lease draws the path bands, stepped into the right margin with each label ending in its count, and the session levels named in words",
  url: "?view=desk",
  book: PAPER,
  width: 1440,
  height: 900,
  get tree() { return answersBands(); },
  click: { at: '[data-eid="answers.chip.13"]' },
});

/** The Desk's catalog as the Catalog page reads it: the wire fixture's rows, a plugin's pane, and a custom and a playbook
 *  written on the desk. The plugin, its pane and the desk's own rows are synthetic. */
function catalogPage(): Tree {
  const flow = {
    id: "acme-flow.tape",
    kind: "pane",
    title: "Flow tape",
    about: "Each print of the chart's symbol as it trades, sized by its notional.",
    origin: "plugin",
    plugin: "acme-flow",
    version: "0.3.0",
    needs: [{ product: "trades", span: "live" }],
    uses: [],
    readiness: [{ class: "equity", missing: [{ product: "trades", providers: ["databento", "ibkr"], span: "live" }], sentence: "Needs trades on equities: link Databento or Interactive Brokers", short: "Needs a source · Databento, Interactive Brokers" }],
  };
  const plugin = { id: "acme-flow", kind: "plugin", title: "Acme Flow", about: "", origin: "plugin", plugin: "acme-flow", version: "0.3.0", needs: [], uses: [], readiness: [] };
  const custom = { ...customRow("tilt", "Tilt", { length: { type: "integer", default: 20, minimum: 2, maximum: 200 } }, [{ name: "tilt", title: "Tilt", kind: "line", color: "" }], "subplot"), uses: [], badge: { tested: false, text: "untested", study: null, at_utc: null } };
  const playbook = { id: "opening-fade", kind: "playbook", title: "Opening fade", about: "Does a gap this size fill by the close?", origin: "yours", desk: false, needs: [{ product: "bars", span: "history" }], uses: [], readiness: [{ class: "equity", missing: [], sentence: "Ready: bars from Yahoo Finance", short: "Ready · Yahoo Finance" }] };
  return { ...deskScene("paper", 0), [`desk/${DESK}/catalog`]: [...(WIRE_CATALOG.rows as object[]), flow, plugin, custom, playbook] };
}

SCENES.push(
  {
    id: "desk-catalog",
    title: "The Catalog page on Panes: the search over the kinds' tabs, each pane's name over what it is, where it is from (Acme Flow's tape a plugin's), the kernel's sentence on equities and its Add",
    url: "?view=catalog",
    get tree() { return catalogPage(); },
    book: PAPER,
    width: 1440,
    height: 1100,
  },
  {
    id: "catalog-indicators-uncompiled",
    title: "The Catalog page on Indicators scrolled to its end: Tilt and broken_ma written on this desk, broken_ma's seated @2 did not compile, so it is titled by its name, says @2 did not compile, each From its versions' trigger",
    url: "?view=catalog",
    get tree() { return (() => {
      const tree = catalogPage();
      // As `catalog.rs`'s `custom_row` lists a seated version held on no manifest: its bare name for id and title, its `about` why.
      const broken = { id: "broken_ma", kind: "indicator", title: "broken_ma", about: "@2 did not compile", origin: "yours", needs: [], uses: [], readiness: [] };
      return { ...tree, [`desk/${DESK}/catalog`]: [...(tree[`desk/${DESK}/catalog`] as object[]), broken], [`desk/${DESK}/indicators/broken_ma/versions`]: customVersions(2, [true, false]) };
    })(); },
    book: PAPER,
    width: 1440,
    height: 1100,
    tab: "Indicators",
    scroll: { selector: ".cat-main", top: 1e6 },
  },
  {
    id: "desk-catalog-phone",
    title: "The Catalog page on the phone: the same search, tabs and table, each row stacked as a card with its 44px Add",
    url: "?view=catalog",
    get tree() { return catalogPage(); },
    book: PAPER,
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
    press: ["Not now"],
  },
);

/** `desks/new`'s `dry` plan of the earnings-season desk: its six panes, then its table and study, in the order the kernel
 *  serves them. The providers asked and the gaps are synthetic. */
const EARNINGS_PLAN = (() => {
  type Item = components["schemas"]["RecipeItem"];
  const need = (product: string, span: string, asks: string[], would: string[] = []) => ({ asks, class: "equity", need: { product, span }, would });
  const item = (path: string, kind: Item["kind"], id: string, title: string, state: Item["state"], sentence: string, needs: Item["needs"] = []): Item => ({ path, kind, id, title, state, needs, sentence });
  const items = [
    item("layouts[0].pane[0]", "pane", "chart", "Chart", "ready", "Ready: bars from Yahoo Finance", [need("bars", "history", ["yahoo"])]),
    item("layouts[0].pane[1]", "pane", "taji.table", "Table", "ready", "Ready"),
    item("layouts[0].pane[2]", "pane", "taji.card", "Card", "not_built", "Not built: this pane is not installed"),
    item("layouts[0].pane[3]", "pane", "calendar", "Calendar", "ready", "Ready: earnings and economic calendar from Yahoo Finance", [need("earnings", "history", ["yahoo"]), need("economic", "history", ["yahoo"])]),
    item("layouts[0].pane[4]", "pane", "chain", "Option chain", "no_data", "Needs option chains on equities: link Alpaca or TradeStation", [need("chains", "now", [], ["alpaca", "tradestation"])]),
    item("layouts[0].pane[5]", "pane", "watchlist", "Watchlist", "ready", "Ready: quotes from Yahoo Finance", [need("quotes", "live", ["yahoo"])]),
    item("tools.t", "tool", "t", "Table", "no_data", "Needs option statistics on equities: link Databento or Massive", [need("bars", "history", ["yahoo"]), need("statistics", "now", [], ["databento", "massive"])]),
    item("tools.record", "tool", "record", "Study record", "ready", "Ready: bars and earnings from Yahoo Finance", [need("bars", "history", ["yahoo"]), need("earnings", "history", ["yahoo"])]),
  ];
  return { desk: null, path: null, recipe: null, items, text: null } satisfies components["schemas"]["DeskFounded"];
})();

SCENES.push(
  {
    id: "desk-plan",
    title: "Build desk on Earnings season: the requirements sheet over the Catalog, its name, the count line and each item's state and sentence, Build desk enabled with gaps",
    url: "?view=catalog",
    get tree() { return catalogPage(); },
    book: PAPER,
    width: 1440,
    height: 900,
    answers: { "desks/new": { status: 200, body: EARNINGS_PLAN } },
    press: ["Playbooks", "Build desk from Earnings season"],
  },
  {
    id: "desk-plan-phone",
    title: "The requirements sheet on the phone: the kit's sheet hugging the name, the count, each item stacked as a card and the 44px Build desk",
    url: "?view=catalog",
    get tree() { return catalogPage(); },
    book: PAPER,
    width: 390,
    height: 844,
    touch: true,
    phone: { booted: true },
    answers: { "desks/new": { status: 200, body: EARNINGS_PLAN } },
    press: ["Not now", "Playbooks", "Build desk from Earnings season"],
  },
  (() => {
    const target = `${DESK}/trend/orb`;
    const form = {
      lines: [
        { n: 1, text: "Taji sim (taji_sim), sim; on desk Opening range" },
        { n: 2, text: "Runs in trend's own process" },
        { n: 2, text: "trend 0.1.0 (sha256:6c0f2a1d9b7e4c3a)" },
        { n: 3, text: "At most $1000 an order, 10 shares or contracts an order, 0 futures an order, 2 orders a minute" },
        { n: 3, text: "Only AAPL: at most 10 held" },
        { n: 4, text: "Only in regular trading hours" },
        { n: 4, text: "Until you disarm it" },
        { n: 4, text: "While Taji is not running, an entry resting at the venue can fill; only exits the venue holds protect it until Taji starts again" },
        { n: 5, text: "Capital: $2,500" },
        { n: 6, text: "Reads bars, quotes" },
        { n: 7, text: "Places equity market, limit orders" },
        { n: 8, text: "No network access" },
        { n: 9, text: "Parameters: window_min = 5, stop_atr = 1.5" },
      ],
      says: "Trades the 5-minute opening range breakout on AAPL during regular hours.\nEnters on a close above the opening range high with a 1.5 ATR stop.",
      digest: "6c0f2a1d9b7e4c3a8f5d2e1b0a9c8d7e6f5a4b3c2d1e0f9a8b7c6d5e4f3a2b1c",
      by_hand: false,
      refusals: [],
    } satisfies components["schemas"]["StrategyForm"];
    return {
      id: "sheet-arm",
      title: "Strategy arm consent: the kernel's numbered lines, the Arm button, then the plugin's own words below it",
      url: `sheet/?form=arm&target=${target}`,
      get tree() { return { ...BASE, [`strategies/${target}/arm`]: form }; },
      replies: { [`strategies/${target}/arm`]: { key: `seat:${target}`, state: "armed", digest: form.digest } },
    };
  })(),
  ...(() => {
    const form = {
      plugin: "trend",
      publisher: "Acme Quant",
      version: "0.1.0",
      sha256: "6c0f2a1d9b7e4c3a8f5d2e1b0a9c8d7e6f5a4b3c2d1e0f9a8b7c6d5e4f3a2b1c",
      live: false,
      lines: ["trend may place orders on a live account by itself, until you turn it off", "An update to trend, or another publisher's package, ends this opt-in"],
      digest: "7d1b3e2a4c5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2e3f4a5b6c7d8e9f0a1b",
      refusals: [],
    } satisfies components["schemas"]["PluginLive"];
    return [
      {
        id: "sheet-live",
        title: "Live opt-in: the kernel's lines, the red LIVE mark and Turn on live trading",
        url: "sheet/?form=live&target=trend",
        get tree() { return { ...BASE, "plugins/trend/live": form }; },
        replies: { "plugins/live": { id: "trend", live: true } },
      },
      {
        id: "sheet-live-on",
        title: "Live opt-in, opted in: Turn off live trading",
        url: "sheet/?form=live&target=trend",
        get tree() { return { ...BASE, "plugins/trend/live": { ...form, live: true } }; },
        replies: { "plugins/live": { id: "trend", live: false } },
      },
    ];
  })(),
  {
    id: "sheet-resume",
    title: "Strategy resume: the held row's key, who holds it and why, one Resume",
    url: `sheet/?form=resume&target=${DESK}/trend/gap`,
    get tree() { return { ...BASE, strategies: { rows: [AUTO_ARMED, AUTO_HELD] } }; },
    replies: { [`strategies/${DESK}/trend/gap/resume`]: { key: AUTO_HELD.key, state: "armed", released: [], lifted: ["crashed"], conditions: [], source: null } },
  },
);

// A scene's getters (its tree, its timeframes where they cost a build) run on their first read, once, the tree then
// itemized: a page builds only the scene it picks. A set (`?tree=`) replaces the field.
for (const scene of SCENES) {
  for (const [key, { get, value }] of Object.entries(Object.getOwnPropertyDescriptors(scene))) {
    if (!get && key !== "tree") continue;
    let field: unknown;
    let built = false;
    Object.defineProperty(scene, key, {
      get: () => {
        if (built) return field;
        [field, built] = [get ? get.call(scene) : value, true];
        if (key === "tree") itemizeTree(field as Tree);
        return field;
      },
      set: (next: unknown) => void ([field, built] = [next, true]),
      enumerable: true,
      configurable: true,
    });
  }
  if (scene.edited) itemizeTree(scene.edited);
  if (scene.created) itemizeTree(scene.created);
  for (const frame of scene.frames ?? []) if (frame.set) itemizeTree(frame.set);
}
