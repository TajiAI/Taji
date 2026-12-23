// The page's walk: headed Chrome against a live kernel, playing the agent with
// the wire while asserting on what the DOM says. Every assertion is DOM text or
// a `data-*` the page publishes — no pixel diffs, only a non-blank colour count.
// Screenshots are for the reviewer's eye, never a gate.
//
//   bun ui/walk/walk.ts <base url> <token> <desk id> <out dir>
import { isDeepStrictEqual } from "node:util";
import { tableFromIPC } from "apache-arrow";
import { chromium, type Browser, type Locator, type Page, type Response, type Route, type WebSocketRoute } from "playwright-core";
import { caps, CLASSES, drawn, providers, venuesOf, type CoverageNode, type PluginKind } from "../src/connections/model";
import { dataSheet } from "../src/connections/data";
import type { Coverage } from "../src/data/model";
import type { FreshRow } from "@taji/kit/connections/fresh";
import { feedLines } from "@taji/kit/chart/feed";
import { intervalWords } from "../../plugins/chart/ui/gesture";
import { type Indicator, type ValuesRead } from "../../plugins/chart/ui/marks";
import { intervalWord } from "@taji/kit/chart/interval";
import { strokeOf } from "../../plugins/chart/ui/objects";
import { nowPath, type CalendarNode } from "../../plugins/chart/ui/sessions";
import { order } from "@taji/kit/book/trades";
import { deviceName } from "../src/link/device";
import type { FormsNode } from "../src/link/forms";
import type { FlowsNode } from "../src/link/flows";
import { setProviders, type Provider } from "@taji/kit/link/forms";
import type { AccountRow, LinkNode } from "@taji/plugin";
// Not `@taji/plugin/test`: loading that entry installs the fake `/ws/market`, and the walk dials the real one.
import { bookAccount } from "@taji/plugin/state/account";
import { barsFromArrow } from "@taji/plugin/state/data";
import { type Session, sessionWord } from "@taji/kit/state/item";
import { barRows } from "@taji/plugin/test/rows";
import { bookRead } from "../mock/app/tradingBook";
import { policyNoise } from "./noise";
import { distinctColours, NOT_BLANK } from "./pixels";
import { until } from "./until";
import { fetched, within } from "./within";

const [base, token, desk, out] = process.argv.slice(2) as [string, string, string, string];
/** An indicator row of `read/catalog?kind=indicator`, as the walk binds it. */
type IndicatorRow = { id: string; indicator: { defaults: Record<string, unknown>; pane: string } };
const headers = { "x-taji-token": token, "content-type": "application/json" };
/** The chart pane the walk drives: the boot desk's pane 1, then from step 11 the four-pane layout's first (`drive`). */
let driven = 1;
let chart = `desk/${desk}/chart/1`;
const drive = (pane: number) => {
  driven = pane;
  chart = `desk/${desk}/chart/${pane}`;
};

let failed = 0;
/** The last step to report: a wait that gives out is named after it. */
let last = "none yet";
const pass = (step: string, saw: string) => {
  last = step;
  console.log(`PASS ${step} (${saw})`);
};
const fail = (step: string, want: string, saw: string) => {
  last = step;
  console.log(`FAIL ${step}: expected ${want}, got ${saw}`);
  failed = 1;
};
const is = (step: string, want: unknown, saw: unknown) =>
  String(want) === String(saw) ? pass(step, String(saw)) : fail(step, String(want), String(saw));

const post = async (path: string, body: unknown) => {
  const answer = await fetched(`POST /verb/${path} after ${last}`, `${base}/verb/${path}`, { method: "POST", headers, body: JSON.stringify(body) });
  return { status: answer.status, body: (await answer.json().catch(() => null)) as never };
};
const read = async (path: string) => (await fetched(`GET /read/${path} after ${last}`, `${base}/read/${path}`, { headers })).json();
/** The `plugins` node, its names filled as the page fills them (`followPlugins`), so a provider's label is the one the page shows. */
const pluginKinds = async () => {
  const kinds = (await read("plugins")) as PluginKind[];
  setProviders(kinds as Provider[]);
  return kinds;
};
const nap = (ms: number) => new Promise((wake) => setTimeout(wake, ms));

type Values = ValuesRead;
/** Every binding's outputs off `GET /get/indicators`, one entry an output; the extent is the longest binding's rows. */
const valuesOf = async (chart: string): Promise<Values> => {
  const bound = (await read(`${chart}/indicators`)) as { id: string }[];
  const indicators: Indicator[] = [];
  let times: number[] = [];
  for (const { id } of bound) {
    const answer = await fetched(`GET /get/indicators after ${last}`, `${base}/get/indicators?chart=${chart}&binding=${id}`, { headers });
    if (!answer.ok) continue;
    const table = tableFromIPC(new Uint8Array(await answer.arrayBuffer()));
    const start = table.getChild("start_dt")!;
    // arrow-js reads a timestamp as epoch milliseconds.
    const t = Array.from({ length: table.numRows }, (_, i) => (start.get(i) as number) / 1000);
    if (t.length > times.length) times = t;
    // A field carrying `of` is a palette slot of another output (`indicators.rs`), never a value the page reads.
    for (const field of table.schema.fields.filter((one) => one.name !== "start_dt" && !one.metadata.has("of"))) {
      const column = table.getChild(field.name)!;
      indicators.push({ id, name: field.name, v: Array.from({ length: table.numRows }, (_, i) => (column.get(i) as number | null) ?? null) });
    }
  }
  return { count: times.length, first_utc: times[0] ?? null, last_utc: times.at(-1) ?? null, indicators };
};
type Bar = { t: number; o: number; h: number; l: number; c: number; v: number };
type Frame = { header: { type: string; history?: boolean; [key: string]: unknown }; arrow: Uint8Array };
/**
 * The pane's pair on `/ws/market`, as the pane subscribes to it (s4: the chart's bars come off this
 * socket, not a node): every frame heard until `enough` says so, or `quiet` ms pass with none. `quiet` null waits on
 * `enough` alone, 60 s only a hang guard.
 */
async function market(chart: string, enough: (frames: Frame[]) => boolean, quiet: number | null = 1500): Promise<Frame[]> {
  const view = (await read(`${chart}/view`)) as { symbol: string; timeframe: string; adjust_dividends?: boolean; session?: Session | null };
  const ws = new WebSocket(`${base.replace(/^http/, "ws")}/ws/market`);
  ws.binaryType = "arraybuffer";
  const frames: Frame[] = [];
  return new Promise((done, refused) => {
    const end = (error?: Error) => {
      clearTimeout(lull);
      clearTimeout(cap);
      ws.close();
      error ? refused(error) : done(frames);
    };
    let lull = setTimeout(() => {}, 0);
    const cap =
      quiet === null
        ? setTimeout(() => end(new Error(`no frame it waits on in 60 s (${frames.length} heard)`)), 60_000)
        : setTimeout(() => (frames.length > 0 ? end() : end(new Error("no frame in 10 s"))), 10_000);
    ws.onopen = () => ws.send(JSON.stringify({ type: "auth", token }));
    ws.onmessage = ({ data }) => {
      const length = new DataView(data as ArrayBuffer).getUint32(0, true);
      const header = JSON.parse(new TextDecoder().decode(new Uint8Array(data as ArrayBuffer, 4, length)));
      const adjustment = view.adjust_dividends ? { adjustment: "split-dividend-spinoff" } : {};
      if (header.type === "hello") ws.send(JSON.stringify({ type: "stream", id: "walk", product: "bars", symbols: [view.symbol], timeframe: view.timeframe, ...sessionWord(view.symbol, view.session ?? undefined), ...adjustment }));
      if (header.type === "hello") return;
      frames.push({ header, arrow: new Uint8Array(data as ArrayBuffer, 4 + length) });
      if (enough(frames)) return end();
      clearTimeout(lull);
      if (quiet !== null) lull = setTimeout(() => end(), quiet);
    };
  });
}
/** The pane's rows, held as `state/chart.ts` holds its pair's: a history frame replaces them, an older chunk goes in front, a live row replaces its `t`. */
async function rowsOf(chart: string): Promise<Bar[]> {
  let rows: Bar[] = [];
  for (const { header, arrow } of await market(chart, () => false)) {
    if (header.type !== "rows" || arrow.length === 0) continue;
    const frame = barsFromArrow(tableFromIPC(arrow));
    if (header.history === true) {
      const first = rows[0]?.t;
      rows = first !== undefined && frame.length > 0 && frame.at(-1)!.t < first ? [...frame, ...rows] : frame;
      continue;
    }
    for (const bar of frame) {
      const at = rows.findLastIndex((one) => one.t <= bar.t);
      if (at >= 0 && rows[at]!.t === bar.t) rows[at] = bar;
      else rows.splice(at + 1, 0, bar);
    }
  }
  return rows;
}
/** The pane's pair's first `status` frame off `/ws/market`, as the pane hears it. */
async function statusOf(chart: string): Promise<{ liveness: string | null; session: string | null; adjusted: boolean | null }> {
  const frames = await market(chart, (heard) => heard.some((one) => one.header.type === "status"), null);
  const status = frames.find((one) => one.header.type === "status");
  if (!status) throw new Error("no status frame");
  return status.header as never;
}

/** Everything is read through one pane in the canvas's flat layer, which is the page's own unit. */
const tile = (page: Page, pane = driven) => page.locator(`[data-eid="grid"] > [data-eid="pane"][data-pane-id="${pane}"]`);
/** The pane's chart canvas: a symbol switch's particle morph mounts a second canvas (`.morph-gl`) beside it. */
const face = (page: Page, pane = driven) => tile(page, pane).locator("canvas[data-bars]");
/** The book pane in the layout: the desk's own, else one a slice added. */
let bookPane: number | undefined;
/**
 * The chart at its full height: the book pane `openTrading` held takes part of it, and in the four-pane grid the
 * order lines and their chips then sit under the legend, which clips its rows to the pane.
 */
async function closeTrading(page: Page) {
  if (bookPane === undefined) return;
  await post(`desk/${desk}/layout/close_pane`, { pane_id: bookPane });
  bookPane = undefined;
  await page.locator('[data-eid="trading"]').waitFor({ state: "detached", timeout: 5000 }).catch(() => {});
  await nap(600);
}
/**
 * The ticket's door on the chart: the axis + at the last close (with the pointer on the axis it stands there), its limit
 * row, which stages a limit there. `low`: first the price axis wheeled out about its foot,
 * so every price, the last's too, lands in the plot's lower half: the line's chips clear of the legend's Buy and Sell, room
 * above for a take, wherever the bars and the slices before left the last close.
 */
async function stageByAxis(page: Page, pane = driven, low = false) {
  await closeTrading(page);
  const at = tile(page, pane);
  const axis = (await at.locator(".axis-p").boundingBox())!;
  if (low) {
    await page.mouse.move(axis.x + axis.width / 2, axis.y + axis.height * 0.85, { steps: 4 });
    for (const _ of Array.from({ length: 8 })) await page.mouse.wheel(0, 100);
    await nap(300);
    const legend = (await at.locator('[data-eid="pane.legend"]').boundingBox())!;
    const last = (await at.locator('[data-eid="pane.last"]').boundingBox())!;
    is("t1 the last sits in the plot's lower half", true, last.y > legend.y + legend.height && last.y > axis.y + axis.height / 2);
  }
  // The last-price line is drawn on the canvas; its axis tag sits on it.
  const tag = (await at.locator('[data-eid="pane.last"]').boundingBox())!;
  await page.mouse.move(axis.x + axis.width / 2, tag.y + tag.height / 2 + 24, { steps: 4 });
  // Onto the + by the pointer: the + rides the crosshair, and an
  // actionability check reads the canvas under it as covering it.
  const plus = (await at.locator('[data-eid="ch.axis.plus"]').boundingBox())!;
  await page.mouse.move(plus.x + plus.width / 2, plus.y + plus.height / 2, { steps: 4 });
  await page.mouse.click(plus.x + plus.width / 2, plus.y + plus.height / 2);
  // The menu is portalled to the body, out of the pane.
  await page.locator('[data-eid="ch.axis.menu.limit"]').click();
}
const attr = (page: Page, name: string, pane = driven) => face(page, pane).getAttribute(name);
const num = async (page: Page, name: string, pane = driven) => Number(await attr(page, name, pane));

/** The canvas as it is composited, sampled on a grid and counted off-page. */
const colours = (page: Page, pane = driven) => coloursOf(page, face(page, pane));

async function coloursOf(page: Page, at: Locator): Promise<number> {
  // The pane's own colours: the toast stack floats over the chart's top right and comes and goes on its own timers.
  // Hidden through the CSSOM, which the page's CSP allows; a screenshot's `style` is an inline sheet it refuses.
  const notices = (hidden: boolean) =>
    page.evaluate((hidden) => document.querySelector<HTMLElement>('[data-eid="notices"]')?.style.setProperty("visibility", hidden ? "hidden" : ""), hidden);
  await notices(true);
  const shot = await at.screenshot().finally(() => notices(false));
  const sampled = await page.evaluate(async (data: string) => {
    // Decoded here, not fetched: the page's CSP keeps `connect-src` to its own origin.
    const blob = new Blob([Uint8Array.from(atob(data), (c) => c.charCodeAt(0))], { type: "image/png" });
    const bitmap = await createImageBitmap(blob);
    const surface = new OffscreenCanvas(bitmap.width, bitmap.height);
    const ctx = surface.getContext("2d") as OffscreenCanvasRenderingContext2D;
    ctx.drawImage(bitmap, 0, 0);
    const pixels = ctx.getImageData(0, 0, surface.width, surface.height).data;
    const step = Math.max(1, Math.floor(Math.sqrt(bitmap.width * bitmap.height) / 90));
    const grid: number[] = [];
    for (let y = 0; y < bitmap.height; y += step) {
      for (let x = 0; x < bitmap.width; x += step) {
        const i = (y * bitmap.width + x) * 4;
        grid.push(pixels[i]!, pixels[i + 1]!, pixels[i + 2]!, pixels[i + 3]!);
      }
    }
    return grid;
  }, shot.toString("base64"));
  return distinctColours(sampled);
}

async function notBlank(page: Page, step: string, pane = driven) {
  const seen = await colours(page, pane);
  if (seen > NOT_BLANK) pass(`${step} — the canvas is not blank`, `${seen} colours`);
  else fail(`${step} — the canvas is not blank`, `more than ${NOT_BLANK} colours`, `${seen}`);
}

let shots = 0;
const shoot = async (page: Page, step: string) =>
  page.screenshot({ path: `${out}/${String(++shots).padStart(2, "0")}-${step}.png` });

/**
 * One frame at deviceScaleFactor 2 — an 8 px swatch's corners, a 1 px chip
 * border and the watch dots cannot be judged at 1×. Its own page, because the
 * scale is fixed when the context is made.
 */
async function crisp(browser: Browser, step: string, aim: (page: Page) => Promise<Locator>) {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 });
  await ready(page, await opening(false));
  const at = await aim(page);
  await nap(500);
  await at.screenshot({ path: `${out}/${String(++shots).padStart(2, "0")}-${step}.png` });
  await page.close();
}

/** The pane whose legend shows `symbol` (its symbol button's `data-symbol`), by the id the page publishes; `null` for none. */
const paneShowing = (page: Page, symbol: string) =>
  page.evaluate((want) => {
    const shown = [...document.querySelectorAll('[data-eid="pane"]')].find(
      (held) => held.querySelector('[data-eid="pane.legend.symbol"]')?.getAttribute("data-symbol") === want,
    );
    return shown?.getAttribute("data-pane-id") ?? null;
  }, symbol);

/**
 * `ui/open`'s one-time URL, which is the only way into the page, on `view`: the desk by default, since a kernel holding
 * only the desk it opened on is a first run (`shell/first.ts`) and `?view=desk` is the door past it.
 */
async function opening(gl: boolean, view = "desk"): Promise<string> {
  const answer = await post("ui/open", gl ? { gl: true } : {});
  return `${(answer.body as { url: string }).url}&view=${view}`;
}

async function ready(page: Page, url: string) {
  page.on("pageerror", (e) => console.log(`  pageerror: ${e.message}\n${(e.stack ?? "").split("\n").slice(1, 4).join("\n")}`));
  await page.goto(url, { waitUntil: "domcontentloaded" });
  await page.waitForSelector("canvas[data-backend]", { timeout: 30_000 });
  await until(async () => ((await num(page, "data-bars")) > 0 ? true : null));
  await nap(800); // one frame after the last read, so the shot has the marks
}

/**
 * The book pane in the layout, on Everything with its body showing: the desk's own (the boot desk holds one), else one
 * added. Its scope is kept in the kernel's settings across loads (`book/panel.ts`), so Everything is clicked only while
 * the charted symbol's scope is picked.
 */
async function openTrading(page: Page) {
  const held = page.locator('[data-eid="pane"][data-kind="book"]');
  if ((await held.count()) > 0) bookPane = Number(await held.first().getAttribute("data-pane-id"));
  else {
    const added = await post(`desk/${desk}/layout/add_pane`, { kind: "book" });
    bookPane = ((added.body as { pane_ids?: number[] } | null)?.pane_ids ?? [])[0];
  }
  const panel = page.locator('[data-eid="trading"]');
  await panel.waitFor({ timeout: 10_000 });
  const scope = page.locator('[data-eid="trading.scope"]');
  if ((await scope.count()) > 0 && (await scope.getAttribute("data-scope")) !== "everything") await scope.getByRole("radio", { name: "Everything" }).click();
}

/** The book's tab `word`: in its bar, else in the ⋯ menu a narrow pane folds it into (`Trading.tsx` `bookTabs`). */
async function bookTab(page: Page, word: string) {
  const tab = page.locator('[data-eid="trading"]').getByRole("tab", { name: new RegExp(`^${word}( \\d+)?$`) });
  if ((await tab.count()) > 0) return tab.click();
  await page.locator('[data-eid="trading.more"]').click();
  await page.getByRole("menuitem", { name: new RegExp(`^${word}`) }).click();
}

/** A pane of `kind` in view, by id: the popup asked of the kernel unless the layout already draws one. */
async function paneTo(page: Page, kind: string): Promise<number> {
  const pane = page.locator(`[data-eid="pane"][data-kind="${kind}"]`);
  if ((await pane.count()) === 0) await post(`desk/${desk}/layout/popup`, { kind });
  await pane.first().waitFor({ timeout: 10_000 });
  return Number(await pane.first().getAttribute("data-pane-id"));
}

/**
 * A narrow pane's legend (`chart.css`, under 520px): one strip of the symbol, its status and a swatch per binding,
 * the OHLC a line of its own under it and Buy and Sell another. The swatches off the symbol's line.
 */
const oneStrip = (pane: Locator) =>
  pane.locator('[data-eid="pane.legend"]').evaluate((el) => {
    const symbol = el.querySelector('[data-eid="pane.legend.symbol"]')!.getBoundingClientRect();
    const swatches = [...el.querySelectorAll(".lg-ind .r")].map((row) => row.getBoundingClientRect()).filter((r) => r.width > 0 && r.height > 0);
    return { swatches: swatches.length, off: swatches.filter((r) => r.top >= symbol.bottom || r.bottom <= symbol.top).length };
  });

/** A figure as the page prints it (`1,234.50`, `−0.25`, `+376.00 USD`, `47.01 M`), as a number; `null` for none. */
function figure(text: string): number {
  const bare = text.replace(/USD|,|\s/g, "").replace(/\u2212/g, "-");
  const m = /^([+-]?\d+(?:\.\d+)?)([KMB])?$/.exec(bare);
  return m ? Number(m[1]) * ({ K: 1e3, M: 1e6, B: 1e9 }[m[2] ?? ""] ?? 1) : NaN;
}
/** Equal to what the page's rounding can print: two decimals, or three digits behind a K, M or B. */
const close = (shown: number, value: number) => Math.abs(shown - value) <= Math.max(0.0051, Math.abs(value) >= 1e4 ? Math.abs(value) * 0.006 : 0);

/** The device the kernel probed, by name: the seal act is the device's; null, it seals by the password alone. */
const device = async () => deviceName((await read("link")) as LinkNode);

/** The middle of the price axis the page itself drew: a level sure to be seen. */
const visiblePrice = (page: Page) =>
  page.evaluate((pane) => {
    const ticks = [...document.querySelectorAll(`[data-pane-id="${pane}"] .axis-p .tk`)].map((el) => Number(el.textContent));
    return Number(ticks[Math.floor(ticks.length / 2)]!.toFixed(2));
  }, driven);

type TreeNode = { split?: { a: TreeNode; b: TreeNode }; stack?: { panes: number[] } };
const treePaneCount = (node: TreeNode): number =>
  node.stack ? node.stack.panes.length : node.split ? treePaneCount(node.split.a) + treePaneCount(node.split.b) : 0;

/** The kernel's own focused pane. */
const focusedPane = async (): Promise<number | null> => {
  const layout = (await read(`desk/${desk}/layout`)) as {
    layout: { kind: string; value?: { root: TreeNode; focused: number } };
  };
  return layout.layout.value?.focused ?? null;
};

const treePanes = async (): Promise<number> => {
  const layout = (await read(`desk/${desk}/layout`)) as { layout: { value?: { root: TreeNode } } };
  return layout.layout.value ? treePaneCount(layout.layout.value.root) : 0;
};

/** Every CSP violation a page reports, Trusted Types' included, heard from page load on; the walk ends on none.
 *  Also records the last 40 focusin / aria-hidden changes in the page to diagnose "Blocked aria-hidden" console warnings. */
const violations: string[] = [];
function watchCsp(browser: Browser) {
  const open = browser.newPage.bind(browser);
  browser.newPage = async (options) => {
    const page = await open(options);
    await page.exposeFunction("cspViolation", (saw: string) => violations.push(`${page.url()}: ${saw}`));
    await page.addInitScript(() => {
      document.addEventListener(
        "securitypolicyviolation",
        (e) => (window as unknown as { cspViolation(saw: string): void }).cspViolation(`${e.effectiveDirective} ${e.blockedURI} ${e.sample}`),
        true,
      );
      type AriaEvent = { t: number; what: string; eid?: string; class?: string; stack?: string[] };
      const ring: AriaEvent[] = [];
      const push = (entry: AriaEvent) => {
        ring.push(entry);
        if (ring.length > 40) ring.shift();
      };
      const targetOf = (el: unknown) => {
        if (!(el instanceof Element)) return { class: String(el) };
        const eid = el.getAttribute("data-eid") ?? undefined;
        const cls = typeof el.className === "string" && el.className.trim() ? el.className.trim() : el.id ? `#${el.id}` : el.tagName.toLowerCase();
        return { ...(eid ? { eid } : {}), class: cls };
      };
      (window as unknown as { __ariaRing?: AriaEvent[] }).__ariaRing = ring;
      document.addEventListener(
        "focusin",
        (e) =>
          push({
            t: performance.now(),
            what: "focusin",
            ...targetOf(e.target),
            stack: (new Error().stack ?? "").split("\n").slice(0, 6),
          }),
        true,
      );
      new MutationObserver((list) => {
        for (const m of list) {
          if (m.type !== "attributes" || m.attributeName !== "aria-hidden") continue;
          const now = m.target instanceof Element ? m.target.getAttribute("aria-hidden") : null;
          push({ t: performance.now(), what: `aria-hidden=${now}`, ...targetOf(m.target) });
        }
      }).observe(document, { subtree: true, attributes: true, attributeFilter: ["aria-hidden"] });
    });
    page.on("console", (said) => {
      if (!said.text().includes("Blocked aria-hidden")) return;
      void page
        .evaluate(() => (window as unknown as { __ariaRing?: unknown[] }).__ariaRing ?? [])
        .then((ring) => console.log(`  aria-hidden ring (${page.url()}): ${JSON.stringify(ring)}`))
        .catch((e: unknown) => console.log(`  aria-hidden ring (${page.url()}): unreadable (${String(e)})`));
    });
    return page;
  };
}

/**
 * The backend this machine's Chrome offers: `webgpu` where it hands out an adapter, else `webgl2`
 * (a Linux box with no WebGPU). Every backend check expects it, so a machine with WebGPU still
 * proves the WebGPU path. Recorded in `<out>/backend` for the window's walk. The same probe records
 * the Permissions-Policy features this Chrome knows (`FEATURES`).
 */
let GPU: "webgpu" | "webgl2" = "webgpu";
let FEATURES: string[] = [];
async function offered(browser: Browser): Promise<"webgpu" | "webgl2"> {
  const probe = await browser.newPage();
  await probe.goto(`${base}/`);
  const adapter = await within(
    probe.evaluate(async () => {
      const gpu = (navigator as unknown as { gpu?: { requestAdapter(): Promise<object | null> } }).gpu;
      return !!(await gpu?.requestAdapter().catch(() => null));
    }),
    15_000,
    "0 the WebGPU adapter probe",
  );
  FEATURES = await probe.evaluate(() => (document as unknown as { featurePolicy?: { features(): string[] } }).featurePolicy?.features() ?? []);
  await probe.close();
  return adapter ? "webgpu" : "webgl2";
}
/** Chrome's own words when it has no WebGPU adapter, and three.js falling back: allowed then, and only then. */
const NO_WEBGPU = ["No available adapters.", "THREE.WebGPURenderer: WebGPU is not available, running under WebGL2 backend."];
/** The browser's words about a capability it lacks: no WebGPU adapter, or no Web Bluetooth for the header to deny. */
const browserNoise = (text: string) => (GPU === "webgl2" && NO_WEBGPU.includes(text)) || policyNoise(text, FEATURES);

/** A flow's rail stands first on the steps of the user's own: Next past each to step `to` of `of`, where its key is. */
const nextTo = async (one: Page, to: number, of = to) => {
  for (let n = 2; n <= to; n++) {
    await one.locator('[data-eid="link.sheet.next"]').click();
    await one.locator('[data-eid="link.sheet"]').getByText(`Step ${n} of ${of}`).waitFor({ timeout: 10_000 });
  }
};

const main = async () => {
  const browser: Browser = await chromium.launch({ channel: "chrome", headless: false });
  const found = await offered(browser);
  // WebGL2 is accepted where WebGPU is not to be had: a Linux box, or a run that says so (`WALK_GPU=webgl2`).
  // Anywhere else a Chrome with no adapter is a failure, and the checks stay on webgpu.
  const excused = process.platform === "linux" || process.env.WALK_GPU === "webgl2";
  GPU = found === "webgpu" || !excused ? "webgpu" : "webgl2";
  if (found !== "webgpu" && !excused) fail("0 this machine's Chrome offers WebGPU", "a WebGPU adapter (WALK_GPU=webgl2 to accept WebGL2)", `none on ${process.platform}`);
  await Bun.write(`${out}/backend`, GPU);
  console.log(`NOTE this machine's Chrome offers ${found}${GPU === "webgpu" ? "" : ` (no WebGPU adapter, ${process.platform === "linux" ? "Linux" : "WALK_GPU=webgl2"}): the backend checks expect webgl2`}`);
  if (!FEATURES.includes("bluetooth")) console.log("NOTE this machine's Chrome has no Web Bluetooth: its warning that the Permissions-Policy header names an unrecognized 'bluetooth' is excused");
  watchCsp(browser);
  // Each `WALK_ONLY=` slice runs under the watchdog the whole walk's slices do (`SLICE_MS`).
  // `WALK_ONLY=echo`: twenty rounds of `add_annotation` timed to `data-hlines` change, each line deleted.
  if (process.env.WALK_ONLY === "echo") {
    await slices(browser, [["echo", sliceEcho]]);
    await browser.close();
    return;
  }
  // `WALK_ONLY=fits`: the Connections fit alone, on this kernel's vault opened if it is not.
  if (process.env.WALK_ONLY === "fits") {
    await slices(browser, [["fits", sliceFits]]);
    await browser.close();
    return;
  }
  // `WALK_ONLY=ticket`: the ticket's t steps alone.
  if (process.env.WALK_ONLY === "ticket") {
    await slices(browser, [["ticket", sliceT]]);
    await browser.close();
    return;
  }
  // `WALK_ONLY=stage`: the stage, strip and axis steps alone.
  if (process.env.WALK_ONLY === "stage") {
    await slices(browser, [["stage", sliceStage]]);
    await browser.close();
    return;
  }
  // `WALK_ONLY=connections`: the Connections page alone.
  if (process.env.WALK_ONLY === "connections") {
    await slices(browser, [["connections", sliceConnections]]);
    await browser.close();
    return;
  }
  // `WALK_ONLY=link`: the link sheet's vault steps alone.
  if (process.env.WALK_ONLY === "link") {
    await slices(browser, [["link", sliceLink]]);
    await browser.close();
    return;
  }
  // `WALK_ONLY=first`: the first run alone.
  if (process.env.WALK_ONLY === "first") {
    await slices(browser, [["first", sliceFirst]]);
    await browser.close();
    return;
  }
  // `WALK_ONLY=<slice>`: one of `SLICES` alone, on whatever the kernel holds.
  const only = SLICES.filter(([name]) => name === process.env.WALK_ONLY);
  if (only.length) {
    await slices(browser, only);
    await browser.close();
    return;
  }
  // `WALK_FROM=<slice>`: that slice and every one after it, skipping the page's own steps.
  const resume = SLICES.findIndex(([name]) => name === process.env.WALK_FROM);
  if (process.env.WALK_FROM) {
    // A partial walk proves nothing whole: it never exits 0.
    console.log(`PARTIAL WALK_FROM=${process.env.WALK_FROM}: the page's own steps and the slices before it were not walked`);
    failed = 1;
    if (resume < 0) throw new Error(`WALK_FROM names no slice: ${SLICES.map(([name]) => name).join(", ")}`);
    await slices(browser, SLICES.slice(resume));
    await browser.close();
    return;
  }
  const page = await browser.newPage({ viewport: { width: 1280, height: 760 } });

  // ── 1. the page loads, on WebGPU, with bars ────────────────────────────────
  const url = await opening(false);
  await ready(page, url);
  is(`1 loads on ${GPU}`, GPU, await attr(page, "data-backend"));
  is("1 the address bar kept no nonce", `${base}/app/`, page.url());
  const bars = await num(page, "data-bars");
  bars > 0 ? pass("1 data-bars", `${bars}`) : fail("1 data-bars", "more than 0", `${bars}`);
  await notBlank(page, "1");
  // The faces are embedded in the binary, so they resolve with no network. Geist Mono loads only
  // when a code or key face is drawn, so both are asked for here rather than checked as already loaded.
  is(
    "1 both faces load from the bundle",
    "Geist + Geist Mono",
    await page.evaluate(async () => {
      const face = async (family: string) => ((await document.fonts.load(`12px "${family}"`)).length > 0 ? family : `no ${family}`);
      return [await face("Geist"), await face("Geist Mono")].join(" + ");
    }),
  );
  await shoot(page, "loaded");
  await page.evaluate(() => ((window as unknown as { walk: number }).walk = 1));

  // ── 2. an agent's set_timeframe, followed with no reload ───────────────────
  for (const [timeframe, step] of [
    ["1h", "2 set_timeframe 1h"],
    ["D", "2 back to D"],
  ] as const) {
    const before = await num(page, "data-bars");
    is(`${step} accepted`, 200, (await post(`${chart}/set_timeframe`, { pane_id: driven, timeframe })).status);
    const moved = await until(async () => {
      const now = await num(page, "data-bars");
      return now > 0 && now !== before ? now : null;
    });
    const legend = () => tile(page).locator('[data-eid="pane.legend.interval"]').textContent();
    is(`${step} the legend`, intervalWord(timeframe), (await until(async () => ((await legend()) === intervalWord(timeframe) ? intervalWord(timeframe) : null), 8000)) ?? (await legend()));
    moved === null
      ? fail(`${step} data-bars`, `not ${before} and more than 0`, String(await num(page, "data-bars")))
      : pass(`${step} data-bars`, `${before} → ${moved}`);
    await nap(700);
    await notBlank(page, step);
    await shoot(page, `timeframe-${timeframe}`);
  }

  // ── 2b. the chart's keys: a bare digit typed on the plot is a timeframe, ⌘⇧T the symbol ─
  const meta = () => tile(page).locator('[data-eid="pane.legend.interval"]').textContent();
  // A bare digit acts only where the plot has focus (WCAG 2.1.4, `keys.ts`): focused as Tab or a click would.
  await tile(page).locator(".chart").focus();
  await page.keyboard.press("5");
  await page.keyboard.press("Enter");
  const five = await until(async () => ((await meta()) === "5m" ? "5m" : null), 8000);
  is("2b press 5, Enter → the legend reads 5m", "5m", five ?? (await meta()));
  await post(`${chart}/set_timeframe`, { pane_id: driven, timeframe: "D" });
  await until(async () => ((await meta()) === intervalWord("D") && (await num(page, "data-bars")) > 0 ? true : null));
  await page.keyboard.press("ControlOrMeta+Shift+T");
  is(
    "2b ⌘⇧T opens the symbol search, its field focused",
    "search.input",
    await page.evaluate(() => document.activeElement?.getAttribute("data-eid") ?? document.activeElement?.tagName),
  );
  await page.keyboard.press("Escape"); // the search closes

  // ── 3. an agent's set_symbol ───────────────────────────────────────────────
  const symbol = "MSFT";
  // The legend's title may be the listing's name; its symbol button publishes the ticker it shows.
  const sym = async () => (await tile(page).locator('[data-eid="pane.legend.symbol"]').getAttribute("data-symbol")) ?? "";
  const before = await num(page, "data-bars");
  const answer = await post(`${chart}/set_symbol`, { pane_id: driven, symbol: `equity:${symbol}` });
  if (answer.status !== 200) {
    console.log(`SKIP 3 set_symbol ${symbol}: the kernel answered ${answer.status} ${JSON.stringify(answer.body)}`);
  } else {
    const moved = await until(async () => {
      const now = await num(page, "data-bars");
      return now > 0 && (now !== before || (await sym()) === symbol) ? now : null;
    });
    is("3 set_symbol the legend", symbol, await sym());
    moved === null ? fail("3 set_symbol data-bars", "more than 0", "0") : pass("3 set_symbol data-bars", `${moved}`);
    await nap(700);
    await notBlank(page, "3 set_symbol");
    await shoot(page, `symbol-${symbol}`);
  }

  // ── 4. an agent's annotation, drawn with no reload ─────────────────────────
  const price = await visiblePrice(page);
  is(
    "4 add_annotation accepted",
    200,
    (
      await post(`${chart}/add_annotation`, {
        pane_id: driven,
        primitive: { kind: "horizontal", payload: { anchor: { kind: "price_only", price } } },
        style: { color: "#dad2c4", opacity: 1, width: "medium", line_style: "solid" },
        scope: { kind: "desk" },
      })
    ).status,
  );
  const drawn = await until(async () => ((await num(page, "data-hlines")) === 1 ? true : null));
  is("4 data-hlines", 1, drawn === null ? await num(page, "data-hlines") : 1);
  is("4 the page never reloaded", 1, await page.evaluate(() => (window as unknown as { walk?: number }).walk));
  await shoot(page, "annotation");

  // ── 5. the user drags it, and the kernel holds the new price ───────────────
  const objects = (await read(`${chart}/objects`)) as { id: string; kind: string }[];
  const id = objects.find((o) => o.kind === "horizontal")?.id ?? "";
  const priceOf = async () =>
    ((await read(`${chart}/objects/${id}`)) as { primitive?: { payload?: { anchor?: { price?: number } } } }).primitive
      ?.payload?.anchor?.price;
  const was = await priceOf();
  // `data-hline-y` is the level's own y inside the chart box, which is exactly
  // what the page's hit test compares against — no guessing off the axis.
  const box = (await tile(page).locator(".chart").boundingBox())!;
  const y = box.y + (await num(page, "data-hline-y"));
  const x = box.x + box.width / 2;
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x, y - 80, { steps: 25 });
  await shoot(page, "dragging");
  await page.mouse.up();
  const now = await until(async () => {
    const seen = await priceOf();
    return seen !== undefined && seen !== was ? seen : null;
  });
  now === null
    ? fail("5 the drag committed", `a price other than ${was}`, String(await priceOf()))
    : pass("5 the drag committed", `${was} → ${now}`);
  await shoot(page, "dropped");

  // ── 6. the page's own pan and wheel zoom ───────────────────────────────────
  const label = () => tile(page).locator(".axis-t .tk").first().textContent();
  const firstLabel = await label();
  const level = await num(page, "data-hline-y");
  const panY = box.y + (level > box.height / 2 ? 60 : box.height - 80);
  await page.mouse.move(x + 260, panY);
  await page.mouse.down();
  await page.mouse.move(x - 200, panY, { steps: 20 });
  await page.mouse.up();
  await page.mouse.move(x, box.y + box.height / 2);
  await page.mouse.wheel(0, -500);
  const panned = await until(async () => ((await label()) !== firstLabel ? await label() : null), 8000);
  panned === null
    ? fail("6 pan and zoom moved the index axis", `a label other than ${firstLabel}`, String(firstLabel))
    : pass("6 pan and zoom moved the index axis", `${firstLabel} → ${panned}`);
  await shoot(page, "panned-zoomed");

  // ── 6b. pan into the right margin until the last bar is at the left edge ───
  for (const _ of [1, 2, 3]) {
    await page.mouse.move(box.x + box.width - 120, panY);
    await page.mouse.down();
    await page.mouse.move(box.x + 20, panY, { steps: 20 });
    await page.mouse.up();
  }
  await nap(2500); // past SETTLE, the commit and the kernel's reread
  const lastX = await num(page, "data-last-x");
  const barW = await num(page, "data-bar-w");
  Math.abs(lastX) <= barW
    ? pass("6b the last bar holds at the left edge after the settle", `x ${lastX}, bar ${barW}`)
    : fail("6b the last bar holds at the left edge after the settle", `|x| ≤ ${barW}`, `x ${lastX}`);
  await shoot(page, "right-margin");

  // ── 7. the forced WebGL2 page ──────────────────────────────────────────────
  const gl = await browser.newPage({ viewport: { width: 1280, height: 760 } });
  await ready(gl, await opening(true));
  is("7 the gl page", "webgl2", await attr(gl, "data-backend"));
  await nap(700);
  await notBlank(gl, "7 the gl page");
  await shoot(gl, "webgl2");
  await gl.close();

  // ── 9. the frame: every permanent surface ──────
  await page.setViewportSize({ width: 1440, height: 900 });
  await nap(400);
  for (const eid of [
    "side",
    "toolbar",
    "toolbar.symbol",
    "w.1.interval",
    "toolbar.book",
    "toolbar.layouts",
    "strip",
    "grid",
    "pane",
    "pane.legend",
    "bottom",
    "bottom.zone",
    "bottom.clock",
    "dock",
    "side.account",
  ]) {
    const seen = await page.locator(`[data-eid="${eid}"]`).first().isVisible();
    is(`9 ${eid} is on the page`, true, seen);
  }
  is("9 a desk is on the left bar", true, await page.locator('[data-eid^="side.desk."][data-open]').first().isVisible());
  is("9 the chart names its backend", GPU, await page.locator('[data-eid="pane"] canvas[data-backend]').first().getAttribute("data-backend"));
  await shoot(page, "shell");

  // ── 9c. the book chip's routed row (its `data-account`) is the sim row on a keyless kernel ────
  const pick = page.locator('[data-eid="toolbar.book"]');
  is("9c the book is the sim row on a keyless kernel", "taji_sim", await pick.getAttribute("data-account"));

  // ── 9b. a pane with nothing to draw says why, in the kernel's words ───────
  is("9b set_symbol ZZZZ accepted", 200, (await post(`${chart}/set_symbol`, { pane_id: driven, symbol: "equity:ZZZZ" })).status);
  // The reason is the kernel's own `status` frame's (keyless, the hub's refusal), whatever its words.
  // The kernel's words name a class, not the symbol: the pane's legend names ZZZZ, so the words are ZZZZ's, not the last symbol's.
  const status = (await statusOf(chart)) as { error?: string | null; code?: string | null };
  const reason = status.error ?? null;
  const said = reason
    ? await until(async () => {
        const words = await tile(page).locator('[data-eid="state.pane.dead"]').textContent().catch(() => null);
        return words?.includes(feedLines(reason, status.code, "ZZZZ")[0]!) && (await paneShowing(page, "ZZZZ")) === String(driven) ? words : null;
      })
    : null;
  said === null
    ? fail("9b the dead pane on ZZZZ names the kernel's reason", `ZZZZ's legend over text naming ${reason ?? "the status frame's error"}`, "nothing")
    : pass("9b the dead pane on ZZZZ names the kernel's reason", said);
  // No bars, no axis: 0.00–1.00 is not a price range the kernel ever answered.
  is("9b the dead pane draws no price axis", 0, await tile(page).locator(".axis-p .tk").count());
  is("9b the dead pane draws no time axis", 0, await tile(page).locator(".axis-t .tk").count());
  await shoot(page, "pane-dead");
  await post(`${chart}/set_symbol`, { pane_id: driven, symbol: `equity:${symbol}` });
  await until(async () => ((await num(page, "data-bars")) > 0 ? true : null));

  // ── 10 and 11. two panes, then four ───────────────────────────────────────
  // Two panes: `+` opens a layout on one chart and the gallery's Chart card adds a second beside it. Four: a layout of the
  // preset over the wire, as the agent opens one, since the gallery halves the focused pane and four in a row have no room.
  // A layout's panes are minted fresh, so each is read off the grid; the four-pane layout's first is the pane driven after.
  const gridPanes = () =>
    page.locator('[data-eid="grid"] > [data-eid="pane"]').evaluateAll((all) => all.map((one) => Number(one.getAttribute("data-pane-id"))).sort((a, b) => a - b));
  const choose = async (preset: string) => {
    if (preset === "quad_grid") return void (await post(`desk/${desk}/layouts/add`, { preset }));
    await page.locator('[data-eid="toolbar.layouts.add"]').click();
    // The dock opens by its key: focus in it holds it, where a pointer has 300 ms to reach it.
    await page.locator('[data-eid="dock.handle"]').press("ControlOrMeta+Alt+KeyB");
    await page.locator('[data-eid="dock"] .dock-app:focus').waitFor();
    await page.locator('[data-eid="dock.library"]').click();
    await page.locator('[data-eid="gallery.card.chart"]').click();
    await page.keyboard.press("Escape");
  };
  for (const [preset, want, step, shot] of [
    ["two_col", 2, "10 two panes", "grid-2"],
    ["quad_grid", 4, "11 four panes", "grid-4"],
  ] as const) {
    await choose(preset);
    const grew = await until(async () => {
      const panes = await page.locator('[data-eid="grid"] > [data-eid="pane"]').count();
      return (await treePanes()) >= 2 && panes === want ? panes : null;
    });
    is(`${step} on the page`, want, grew ?? (await page.locator('[data-eid="grid"] > [data-eid="pane"]').count()));
    await nap(1200);
    for (const pane of await gridPanes()) {
      is(`${step} pane ${pane} on ${GPU}`, GPU, await attr(page, "data-backend", pane));
      const drawn = await until(async () => ((await num(page, "data-bars", pane)) > 0 ? true : null));
      is(`${step} pane ${pane} has bars`, true, drawn ?? false);
      await notBlank(page, `${step} pane ${pane}`, pane);
    }
    await shoot(page, shot);
  }
  const quad = await gridPanes();
  drive(quad[0]!);

  // A pane panned into its right margin (as 6b) must re-frame on its data once a split squeezes it: the transform is in
  // pixels, so the same one is a different window in a smaller box. Asserted after the split has settled. Not the driven
  // pane, whose window the slices after read as the kernel framed it.
  const squeezed = quad[1]!;
  const wide = (await face(page, squeezed).boundingBox())!;
  const dragY = wide.y + wide.height * 0.7;
  for (const _ of [1, 2, 3]) {
    await page.mouse.move(wide.x + wide.width - 120, dragY);
    await page.mouse.down();
    await page.mouse.move(wide.x + 20, dragY, { steps: 20 });
    await page.mouse.up();
  }
  await nap(2500); // past SETTLE, the commit and the kernel's reread
  const split = await post(`desk/${desk}/layout/add_pane`, { kind: "chart", anchor_pane_id: squeezed, position: "right" });
  const squeezer = ((split.body as { pane_ids?: number[] } | null)?.pane_ids ?? [])[0];
  const narrower = await until(async () => ((await face(page, squeezed).boundingBox())!.width < wide.width * 0.75 ? true : null), 8000);
  is(`11 a split squeezes pane ${squeezed}`, true, narrower ?? false);
  await nap(1500);
  const reframed = await num(page, "data-bars", squeezed);
  reframed > 0 ? pass(`11 pane ${squeezed} still has its bars`, `${reframed}`) : fail(`11 pane ${squeezed} still has its bars`, "more than 0", `${reframed}`);
  await notBlank(page, `11 pane ${squeezed} after the squeeze`, squeezed);
  await shoot(page, "squeezed");
  await post(`desk/${desk}/layout/close_pane`, { pane_id: squeezer });
  await until(async () => ((await page.locator('[data-eid="grid"] > [data-eid="pane"]').count()) === quad.length ? true : null), 8000);

  // ── 13. the user focuses another pane ─────────────────────────────────────
  const was_focused = await focusedPane();
  const other = was_focused === quad.at(-1) ? driven : quad.at(-1)!;
  // Low on the plot: in a small pane the legend's strip, its OHLC line and its Buy and Sell row own the top-left
  // corner, and a press there is a control's, not the plot's.
  const plotAt = async (pane: number) => {
    const plot = (await tile(page, pane).locator(".plot").boundingBox())!;
    return { x: 40, y: Math.round(plot.height * 0.7) };
  };
  await tile(page, other).locator(".plot").click({ position: await plotAt(other) });
  const focused = await until(async () => ((await focusedPane()) === other ? true : null), 8000);
  is(`13 focus_pane moved to pane ${other}`, true, focused ?? false);
  const marked = await until(async () =>
    (await tile(page, other).getAttribute("data-active")) === "true" ? true : null,
  );
  is(`13 pane ${other} draws as active`, true, marked ?? false);
  // Back to the driven pane, the one the slices after drive through the toolbar (the focused chart's).
  if (other !== driven) {
    await tile(page).locator(".plot").click({ position: await plotAt(driven) });
    await until(async () => ((await focusedPane()) === driven ? true : null), 8000);
  }

  // ── 12. the agent's set_layout never closes a pane ──
  // The kernel's refusal is the agent's, verbatim on the wire.
  const shrink = await post(`desk/${desk}/layout/set_layout`, { preset: "single" });
  JSON.stringify(shrink.body).includes("would_close_user_panes")
    ? pass("12 set_layout refuses verbatim", `${shrink.status} ${JSON.stringify(shrink.body).slice(0, 60)}`)
    : fail("12 set_layout refuses verbatim", "a body naming would_close_user_panes", `${shrink.status} ${JSON.stringify(shrink.body)}`);
  is("12 the refusal shrank nothing", 4, (await read(`desk/${desk}/layout`) as { panes: unknown[] }).panes.length);

  // ── 8. a reload is the dead end that says how to open Taji again ─────────────────────────
  await page.reload({ waitUntil: "domcontentloaded" });
  const dead = (await page.locator(".empty").textContent()) ?? "";
  dead.includes("taji ui")
    ? pass("8 a reload says how to open Taji again", dead)
    : fail("8 a reload says how to open Taji again", "text naming taji ui", dead || "no .empty text");
  await shoot(page, "reloaded");
  await page.close();

  // ── 14. the reconnect reread, and a tick that writes one mark ─────────────
  await fourteen(browser);

  await slices(browser, SLICES);
  await browser.close();
};

/** The slices after the page's own steps, in the order they must run. */
const SLICES: [string, (browser: Browser) => Promise<void>][] = [
  // First: it stops the kernel, and what a stall leaves is rereads every later slice's page does anyway.
  ["stall", sliceStall],
  ["f", sliceF],
  ["e", sliceE],
  ["h", sliceH],
  ["t", sliceT],
  ["stage", sliceStage],
  ["p", sliceP],
  ["connections", sliceConnections],
  ["desk", sliceDesk],
  // Last: k7 buys at market on the sim row, and every table measured above is
  // measured on a book with no position of the walk's own making.
  ["k", sliceK],
  // After k: the link steps seal and lock this kernel's vault and post a bogus
  // key pair, and k's book is measured on a vault nobody has touched.
  ["link", sliceLink],
  // Last: it forgets the vault the link steps sealed.
  ["first", sliceFirst],
  // After every slice that holds the four panes: it closes three.
  // Last: it deletes every desk.
  ["nodesks", sliceNoDesks],
];
/** A slice still running after this long has hung: the walk names it and stops, never waits on it. */
const SLICE_MS = Number(process.env.WALK_SLICE_MS ?? 600_000);
async function slices(browser: Browser, run: typeof SLICES) {
  for (const [name, slice] of run) {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const hung = new Promise<"hung">((wake) => (timer = setTimeout(() => wake("hung"), SLICE_MS)));
    const how = await Promise.race([
      slice(browser).then(
        () => "done" as const,
        // A slice that throws fails by name and the rest still walk.
        (e: unknown) => fail(`slice ${name} threw`, "no throw", String(e)),
      ),
      hung,
    ]);
    clearTimeout(timer);
    if (how === "hung") throw new Error(`slice ${name} did not finish in ${SLICE_MS / 1000} s`);
  }
}

/** The Catalog's Earnings season built into a desk through the requirements sheet, with no agent. */
async function sliceDesk(browser: Browser) {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  page.on("pageerror", (e) => console.log(`  pageerror: ${e.message}\n${(e.stack ?? "").split("\n").slice(1, 4).join("\n")}`));
  const asked = { name: "Earnings season", playbook: { id: "earnings-season" } };
  const dry = (await post("desks/new", { ...asked, dry: true })).body as { recipe: unknown; items: { path: string; title: string; state: string; sentence: string }[] };
  await page.goto(`${await opening(false, "desk")}`, { waitUntil: "domcontentloaded" });
  await page.locator('[data-eid="side.catalog"]').click();
  await page.locator('[data-eid="catalog.tab.playbooks"]').click();
  await page.locator('[data-eid="catalog.build.earnings-season"]').click();
  const sheet = page.locator('[data-eid="plan"]');
  await sheet.waitFor({ timeout: 15_000 });
  const rows = sheet.locator('[data-eid^="plan.row."]');
  await until(async () => ((await rows.count()) === dry.items.length ? true : null), 15_000);
  is("d1 the sheet's rows are the dry answer's, in order", dry.items.map((item) => item.path).join(","), (
    await rows.evaluateAll((all) => all.map((one) => (one.getAttribute("data-eid") ?? "").replace("plan.row.", "")))
  ).join(","));
  is("d1 the count line is not empty", true, ((await sheet.locator('[data-eid="plan.count"]').textContent()) ?? "").trim().length > 0);
  await shoot(page, "desk-requirements");
  const before = ((await read("desks")) as { id: string }[]).map((row) => row.id);
  const answered = page.waitForResponse((answer) => answer.url().endsWith("/verb/desks/new") && !(answer.request().postData() ?? "").includes('"dry"'), { timeout: 15_000 });
  await sheet.locator('[data-eid="plan.build"]').click();
  const built = (await (await answered).json()) as { recipe: unknown };
  await page.locator('[data-eid="plan"]').waitFor({ state: "detached", timeout: 15_000 });
  is("d2 the sheet closes", 0, await page.locator('[data-eid="plan"]').count());
  const made = ((await read("desks")) as { id: string; name: string }[]).filter((row) => !before.includes(row.id));
  is("d2 one new desk, named Earnings season", "Earnings season", made.map((row) => row.name).join(","));
  const id = made[0]?.id ?? "none";
  const current = page.locator(`[data-eid="side.desk.${id}.name"][aria-current="true"]`);
  is("d2 the left bar's active desk is the new one", true, (await until(async () => ((await current.count()) === 1 ? true : null), 15_000)) ?? false);
  is("d2 the left bar names it Earnings season", "Earnings season", ((await current.textContent()) ?? "").trim());
  const layout = (await read(`desk/${id}/layout`)) as { panes: { state: string | null }[] };
  const panes = dry.items.filter((item) => /^layouts\[\d+\]\.pane\[\d+\]$/.test(item.path));
  is("d3 the layout lists the panes the recipe built", panes.length, layout.panes.length);
  is("d3 each pane has a state", "", layout.panes.filter((pane) => pane.state === null).length || "");
  // The same recipe as a value: JSON keys carry no order, so the texts may differ.
  const recipe = ((await read(`desk/${id}/recipe`)) as { recipe: unknown }).recipe;
  isDeepStrictEqual(built.recipe, recipe)
    ? pass("d4 the recipe read is what desks/new answered", JSON.stringify(recipe))
    : fail("d4 the recipe read is what desks/new answered", JSON.stringify(built.recipe), JSON.stringify(recipe));
  await nap(800);
  await shoot(page, "desk-built");
  await page.close();
  is(`d5 desk/${id}/delete`, 200, (await post(`desk/${id}/delete`, {})).status);
}

/** The desk's dead end: every desk deleted, the welcome gone on its own, the chart area draws the desk. */
async function sliceNoDesks(browser: Browser) {
  for (const row of (await read("desks")) as { id: string }[]) {
    is(`n1 desk/${row.id}/delete`, 200, (await post(`desk/${row.id}/delete`, {})).status);
  }
  is("n1 no desks", 0, ((await read("desks")) as unknown[]).length);
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  page.on("pageerror", (e) => console.log(`  pageerror: ${e.message}\n${(e.stack ?? "").split("\n").slice(1, 4).join("\n")}`));
  // A kernel with no desk and no venue is a first run with nothing linked, so no Continue: `?view=desk` is the walk's door past it.
  await page.goto(`${await opening(false, "desk")}`, { waitUntil: "domcontentloaded" });
  await page.waitForSelector('[data-eid="state.nodesk"]', { timeout: 15_000 });
  const art = page.locator('[data-eid="state.nodesk.art"][data-backend]');
  const drew = await until(async () => ((await art.count()) === 1 ? true : null), 10_000);
  is("n1 the chart area draws the desk", true, drew ?? false);
  is("n1 the desk has four parts", "4", await art.getAttribute("data-parts"));
  await nap(800);
  await shoot(page, "no-desks");
  await page.close();
}

/**
 * A page whose two sockets the walk owns: `/ws/live` dropped once, then deaf
 * until the walk drops it again, so a drawing framed meanwhile is heard only by
 * the reconnect's reread; and `/ws/market` answering the pane's subscription
 * with the pane's rows, then ticks of its choosing, which must reach the pane, and append a later
 * bar, a tick rebuilding nothing and the append once.
 */
async function fourteen(browser: Browser) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 760 } });
  let gap = true;
  let later = false;
  let asked: { symbols?: string[]; timeframe?: string; id?: string } = {};

  let opens = 0;
  let deaf: WebSocketRoute | null = null;
  const framed = (header: object, arrow: Uint8Array = new Uint8Array()) => {
    const json = Buffer.from(JSON.stringify(header));
    const length = Buffer.alloc(4);
    length.writeUInt32LE(json.length);
    return Buffer.concat([length, json, arrow]);
  };
  await page.routeWebSocket("**/ws/live", (ws) => {
    opens += 1;
    if (!gap) return void ws.connectToServer();
    // One open that ends at once, so the page's next real one is a RECONNECT.
    if (opens === 1) return void ws.close();
    // Then held open and silent: connected (its `hello`, a `resync`: the frames it held are lost), hearing nothing after.
    let authed = false;
    ws.onMessage(() => {
      if (authed) return;
      authed = true;
      ws.send(framed({ type: "hello", seq: 0, resync: true }));
    });
    deaf = ws;
  });

  const view = (await read(`${chart}/view`)) as { symbol: string; timeframe: string };
  const rows = await rowsOf(chart);
  const last = rows.at(-1)!;
  let market: WebSocketRoute | null = null;
  let seq = 0;
  const tick = () => {
    const t = later ? last.t + 86_400 : last.t;
    const c = last.c * 1.001;
    const bar = { symbol: view.symbol, timeframe: view.timeframe, t, o: last.o, h: Math.max(last.h, c), l: last.l, c, v: 1, closed: false };
    market?.send(framed({ type: "rows", seq: seq++, id: asked.id, history: false }, barRows([bar])));
  };
  await page.routeWebSocket("**/ws/market", (ws) => {
    market = ws;
    seq = 0;
    ws.onMessage((text) => {
      const ask = JSON.parse(String(text)) as { type: string; id?: string; product?: string; symbols?: string[]; timeframe?: string };
      if (ask.type === "auth") return void ws.send(framed({ type: "hello", seq: seq++ }));
      // The legend's and watchlist's quote streams share this socket, and the pane keeps the neighbouring intervals' bars
      // warm on it (`holdWarm`); the pane's own bars, the view's pair, are the one answered.
      if (ask.type !== "stream" || ask.product !== "bars" || ask.symbols?.[0] !== view.symbol || ask.timeframe !== view.timeframe) return;
      asked = ask;
      // The pane's rows come off this socket too: its history first, ending on the forming bar the ticks rewrite in place,
      // as a kernel's does while that bar's period is open. A forming frame never reopens a closed row (`applyBar`).
      const history = rows.map((row, i) => ({ symbol: view.symbol, timeframe: view.timeframe, ...row, closed: i < rows.length - 1 }));
      ws.send(framed({ type: "rows", seq: seq++, id: ask.id, history: true }, barRows(history)));
      tick();
    });
  });

  await ready(page, await opening(false));
  const hlines = await num(page, "data-hlines");
  await post(`${chart}/add_annotation`, {
    pane_id: driven,
    primitive: { kind: "horizontal", payload: { anchor: { kind: "price_only", price: await visiblePrice(page) } } },
    style: { color: "#dad2c4", opacity: 1, width: "medium", line_style: "solid" },
    scope: { kind: "desk" },
  });
  await nap(2500);
  is("14 a deaf page never heard the frame", hlines, await num(page, "data-hlines"));
  gap = false;
  await (deaf as WebSocketRoute | null)?.close(); // the held socket drops; the page retries onto the kernel's
  const reread = await until(async () => ((await num(page, "data-hlines")) === hlines + 1 ? true : null));
  is("14 the reconnect reread it", true, reread ?? false);

  // A `stream` names its `symbols` (`/ws/market`, s4), one per subscription here.
  is("14 the bar socket asks by wire", `${view.symbol} ${view.timeframe}`, `${asked.symbols?.join(",")} ${asked.timeframe}`);

  await nap(1000);
  const rebuilds = await num(page, "data-rebuilds");
  // A tick sent now, after the count is read: the load's own first tick would prove nothing.
  const ticks = await num(page, "data-ticks");
  tick();
  const ticked = await until(async () => ((await num(page, "data-ticks")) > ticks ? true : null));
  is("14 a live frame reached the pane", true, ticked ?? false);
  await nap(500);
  is("14 the tick rebuilt nothing", rebuilds, await num(page, "data-rebuilds"));

  const drawn = await num(page, "data-bars");
  later = true;
  tick();
  const grew = await until(async () => ((await num(page, "data-bars")) === drawn + 1 ? true : null));
  is("14 a later bar appended", true, grew ?? false);
  is("14 the append rebuilt once", rebuilds + 1, await num(page, "data-rebuilds"));
  await shoot(page, "tick");
  await page.close();
}


/**
 * The real page on the real kernel through a stall: `ui_walk.sh` hands the kernel's pid (`WALK_KERNEL_PID`), the walk
 * SIGSTOPs it for 25 s or more, the page's `DEAD_MS` of `/ws/live` silence (`socket.ts`), with a change queued on the kernel's
 * socket, then SIGCONTs. The page must reopen `/ws/live` carrying the last seq it heard as `since`, be answered by `paths`
 * and not `resync`, and show the change. Killing and restarting the kernel is not walked. The redial is counted when the
 * page creates the socket (CDP `Network.webSocketCreated`), not by Playwright's `websocket` event, which fires at the
 * handshake: Chrome sends one handshake at a time to an endpoint (RFC 6455 §4.1), so `/ws/market`'s redial, still
 * connecting to the stopped kernel, can hold `/ws/live`'s handshake until SIGCONT.
 */
async function sliceStall(browser: Browser) {
  const pid = Number(process.env.WALK_KERNEL_PID);
  if (!Number.isInteger(pid) || pid <= 0) return fail("s1 the walk owns the kernel's pid", "WALK_KERNEL_PID (ui_walk.sh sets it)", String(process.env.WALK_KERNEL_PID));
  const page = await browser.newPage({ viewport: { width: 1280, height: 760 } });
  type Open = { auth: { since?: number } | null; headers: { type: string; seq?: number; resync?: boolean; paths?: unknown }[] };
  const opens: Open[] = [];
  page.on("websocket", (ws) => {
    if (!ws.url().endsWith("/ws/live")) return;
    const one: Open = { auth: null, headers: [] };
    opens.push(one);
    ws.on("framesent", ({ payload }) => {
      if (typeof payload === "string" && one.auth === null) one.auth = JSON.parse(payload);
    });
    ws.on("framereceived", ({ payload }) => {
      if (typeof payload === "string") return;
      one.headers.push(JSON.parse(payload.subarray(4, 4 + payload.readUInt32LE(0)).toString()));
    });
  });
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Network.enable");
  let created = 0;
  cdp.on("Network.webSocketCreated", ({ url }) => {
    if (url.endsWith("/ws/live")) created++;
  });
  await ready(page, await opening(false));
  is("s1 the page holds one /ws/live", 1, opens.length);
  const hlines = await num(page, "data-hlines");
  const price = await visiblePrice(page);

  let queued: ReturnType<typeof fetched>;
  const stopped = Date.now();
  process.kill(pid, "SIGSTOP");
  try {
    // The kernel's socket takes the request while it is stopped; it is answered after SIGCONT.
    queued = fetched(`the change queued over the stall after ${last}`, `${base}/verb/${chart}/add_annotation`, {
      method: "POST",
      headers,
      body: JSON.stringify({
        pane_id: driven,
        primitive: { kind: "horizontal", payload: { anchor: { kind: "price_only", price } } },
        style: { color: "#dad2c4", opacity: 1, width: "medium", line_style: "solid" },
        scope: { kind: "desk" },
      }),
    }, 90_000);
    queued.catch(() => {});
    const dialled = await until(async () => (created >= 2 ? true : null), 45_000);
    // The last beat can precede SIGSTOP by 10 s, so the page may redial before the kernel has been stopped 25 s: held to 25 s regardless.
    const redialled = ((Date.now() - stopped) / 1000).toFixed(1);
    await nap(Math.max(0, 25_000 - (Date.now() - stopped)));
    const sent = opens.length >= 2 ? "inside the stall" : "held until SIGCONT";
    console.log(`NOTE the page redialled ${redialled} s after SIGSTOP, its handshake ${sent}`);
    is("s1 the page redialled /ws/live while the kernel was silent", true, dialled ?? false);
  } finally {
    process.kill(pid, "SIGCONT");
  }

  const heard = Math.max(...opens[0].headers.flatMap((header) => (header.seq === undefined ? [] : [header.seq])));
  const hello = await until(async () => opens[1]?.headers.find((header) => header.type === "hello") ?? null, 20_000);
  is("s1 the reopen asked since the last seq heard", heard, opens[1]?.auth?.since);
  is("s1 the hello answers with paths", true, Array.isArray(hello?.paths));
  is("s1 the hello does not resync", false, hello?.resync === true);
  const answer = await queued;
  is("s1 the queued change was answered", 200, answer.status);
  const shown = await until(async () => ((await num(page, "data-hlines")) === hlines + 1 ? true : null));
  is("s1 the page shows the change", true, shown ?? false);
  const id = ((await answer.json().catch(() => null)) as { node?: string } | null)?.node?.split("/").pop();
  if (id) await post(`${chart}/delete_object`, { id });
  await cdp.detach();
  await page.close();
}

// slice F — the trading panel and Notes: the empty states from
// the keyless kernel, the filled tables from this walk's own fixtures, because
// a sim book has no money, no orders and no fills to show.
import { cents, etDay, money, sentence } from "@taji/kit/book/rows";

const NOW = Math.floor(Date.now() / 1000);
const POSITIONS = [
  { symbol: "AMD", item: "equity:AMD", net: "500", basis: "212.40", venue_held: false, unconfirmed: false, mark: "213.10", unrealized: "350.00", day_pnl: "350.00", pct: "0.33", ticks: "70", pnl_per_point: "500", tick: "0.01", as_of: null, liveness: "live" },
  { symbol: "TSLA", item: "equity:TSLA", net: "-10", basis: "431.50", venue_held: true, unconfirmed: false, mark: "428.90", unrealized: "26.00", day_pnl: "26.00", pct: "0.60", ticks: "260", pnl_per_point: "-10", tick: "0.01", as_of: null, liveness: "live" },
];
const ACCOUNT = {
  account: "PA1EXAMPLE01",
  arm: "paper",
  positions: POSITIONS,
  halt: false,
  halt_reason: null,
  open_risk: "450.00",
  money: { cash: "62118.40", equity: "101482.35", buying_power: "187930.12", regt_buying_power: "187930.12", asof_utc: NOW },
  day: { since_utc: NOW - 21_600, fills: 4, realized: "120.00", unrealized: "376.00", pnl: "496.00", pct: "0.49" },
  clock: { is_open: true },
};
/**
 * `/ws/market` through to the kernel but for a positions stream, which `ACCOUNT`'s rows and day answer as the
 * kernel's view frames them; every frame renumbered, since the page drops a socket whose `seq` skips.
 */
async function heldPositions(page: Page) {
  await page.routeWebSocket("**/ws/market", (ws) => {
    const server = ws.connectToServer();
    let seq = 0;
    const out = (header: object, arrow: Buffer = Buffer.alloc(0)) => {
      const json = Buffer.from(JSON.stringify({ ...header, seq: seq++ }));
      const length = Buffer.alloc(4);
      length.writeUInt32LE(json.length);
      ws.send(Buffer.concat([length, json, arrow]));
    };
    server.onMessage((message) => {
      const bytes = Buffer.from(message as Buffer);
      const length = bytes.readUInt32LE(0);
      out(JSON.parse(bytes.subarray(4, 4 + length).toString()), bytes.subarray(4 + length));
    });
    ws.onMessage((message) => {
      const ask = JSON.parse(String(message)) as { type: string; id: string; product?: string; accounts?: string[] };
      if (ask.type !== "stream" || ask.product !== "positions") return server.send(message);
      const rows = (ask.accounts ?? []).flatMap((account) => [
        ...POSITIONS.map(({ venue_held: _, ...p }) => ({ id: `${account}/${p.symbol}`, body: { account, ...p } })),
        { id: `${account}/*`, body: { unrealized: ACCOUNT.day.unrealized, day: ACCOUNT.day } },
      ]);
      out({ type: "rows", id: ask.id, view: "positions", rows });
    });
  });
}
/**
 * The page's book reads (`trading/book` and its lists) answered off `ACCOUNT`, `ORDERS`, `FILLS` and `TRADES` as the kernel
 * builds them off an account's nodes (`mock/app/tradingBook.ts`), over this kernel's own link rows, and each account's own
 * nodes answered as they are.
 */
async function bookFixture(page: Page) {
  const link = await read("link");
  const nodes: Record<string, unknown> = { account: ACCOUNT, orders: ORDERS, fills: FILLS, trades: TRADES };
  // The trading panel reads each account's own nodes (`Trading.tsx`), the chart's symbol scope the book's.
  await page.route(/\/read\/trading\/[^/]+\/(account|orders|fills|trades)(\?|$)/, (route) => {
    const node = new URL(route.request().url()).pathname.split("/")[4]!;
    // The orders node is `{ rows }`, as the trades'.
    return route.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify(node === "orders" ? { rows: ORDERS } : nodes[node]) });
  });
  await page.route(/\/read\/trading\/book/, (route) => {
    const url = new URL(route.request().url());
    const answer = bookRead(url.pathname.replace(/^\/read\//, ""), url.searchParams, null, (path) => (path === "link" ? link : nodes[path.split("/")[2]!.split("?")[0]!]));
    return route.fulfill({ status: answer?.status ?? 404, contentType: "application/json", body: JSON.stringify(answer?.body ?? null) });
  });
}
/** A pair Taji holds, as an order row states its legs. */
const heldPair = (side: "BUY" | "SELL", take: string, stop: string) => [
  { adjust: null, exec: "LMT", leg: "take", price: take, side, tranche: null },
  { adjust: null, exec: "STP", leg: "stop", price: stop, side, tranche: null },
];
const ORDERS = [
  {
    intent_id: "i1",
    at_utc: NOW - 3600,
    intent: { kind: { Order: { instrument: { Equity: { symbol: "AMD" } }, side: "Sell", qty: "500", entry: { Limit: "214.20" }, tif: "Day" } } },
    state: "Working",
    line_state: "working",
    filled_qty: "0",
    limit_now: "214.20",
    stop_now: null,
    price_now: "214.20",
    resting_qty: "500",
    held: heldPair("BUY", "214.20", "211.50"),
    answer: null,
  },
  {
    intent_id: "i2",
    at_utc: NOW - 5400,
    intent: { kind: { Order: { instrument: { Equity: { symbol: "SPY" } }, side: "Buy", qty: "25", entry: { Limit: "660.00" }, exits: [{ qty: "25", take: "666.00", stop: { price: "655.00" } }], tif: "Gtc" } } },
    state: "Working",
    line_state: "working",
    filled_qty: "0",
    limit_now: "660.00",
    stop_now: null,
    price_now: "660.00",
    resting_qty: "25",
    held: heldPair("SELL", "666.00", "655.00"),
    answer: null,
  },
  {
    order_id: "v9",
    venue_held: true,
    symbol: "TSLA",
    side: "Sell",
    exec: "STP",
    price: "425.00",
    qty: "10",
    tif: "Day",
    state: "accepted",
    cancelable: true,
  },
];
const FILLS = [
  { id: "i0", instrument: { Equity: { symbol: "SPY" } }, leg: null, side: "Buy", qty: "25", price: "661.20", at: NOW - 7200, order_id: "o1", execution_id: "e1", fee: null, realized: null, source: "BrokerWire" },
  { id: "i0", instrument: { Equity: { symbol: "TSLA" } }, leg: null, side: "Sell", qty: "10", price: "431.50", at: NOW - 7000, order_id: "o2", execution_id: "e2", fee: null, realized: null, source: "ReconcilerDiscovery" },
  { id: "i1", instrument: { Equity: { symbol: "AMD" } }, leg: { role: "entry", tranche: null }, side: "Buy", qty: "500", price: "212.40", at: NOW - 3800, order_id: "o3", execution_id: "e3", fee: null, realized: null, source: "BrokerWire" },
  { id: "i1", instrument: { Equity: { symbol: "AMD" } }, leg: { role: "entry", tranche: null }, side: "Buy", qty: "100", price: "212.88", at: NOW - 3700, order_id: "o4", execution_id: "e4", fee: null, realized: null, source: "BrokerWire" },
];
/** `trades` over FILLS as the kernel pairs them, newest first: AMD's two buys one open trip at their average, SPY and TSLA one each. */
const TRADES = {
  rows: [
    { id: "e3", symbol: "AMD", instrument: { Equity: { symbol: "AMD" } }, side: "long", desk_id: null, qty: "600", entry_price: "212.48", exit_price: null, opened_at: NOW - 3800, closed_at: null, last_at: NOW - 3700, pnl: null, fees: null, return_pct: null, fills: ["e3", "e4"] },
    { id: "e2", symbol: "TSLA", instrument: { Equity: { symbol: "TSLA" } }, side: "short", desk_id: null, qty: "10", entry_price: "431.50", exit_price: null, opened_at: NOW - 7000, closed_at: null, last_at: NOW - 7000, pnl: null, fees: null, return_pct: null, fills: ["e2"] },
    { id: "e1", symbol: "SPY", instrument: { Equity: { symbol: "SPY" } }, side: "long", desk_id: null, qty: "25", entry_price: "661.20", exit_price: null, opened_at: NOW - 7200, closed_at: null, last_at: NOW - 7200, pnl: null, fees: null, return_pct: null, fills: ["e1"] },
  ],
  rows_total: 3,
};
const ET_WALL = new Intl.DateTimeFormat("en-US", {
  timeZone: "America/New_York",
  hour12: false,
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
});
/** Seconds since ET midnight, off the zone `etDay` groups by. */
const intoDay = (at: number) => {
  const [h, m, s] = ET_WALL.format(new Date(at * 1000)).split(":").map(Number) as [number, number, number];
  return (h % 24) * 3600 + m * 60 + s;
};
/**
 * The instant whose ET wall clock is `hour:minute`, `back` ET days ago. One
 * correction pass, so the two DST days land on the clock asked for as well.
 */
function etAt(back: number, hour: number, minute: number): number {
  const want = hour * 3600 + minute * 60;
  const guess = NOW - intoDay(NOW) + want - back * 86_400;
  return guess + (want - intoDay(guess));
}
// Anchored to ET midnight, never to `now`: three notes yesterday and two today
// make exactly two day groups whatever the clock reads when the walk runs.
const NOTES = [
  { at_utc: etAt(1, 10, 0), author: "claude-code", text: "data/hub: databento upstream dead; alpaca took AMD 1m" },
  { at_utc: etAt(1, 11, 0), author: "user", text: "no adds after 11:00" },
  { at_utc: etAt(1, 15, 0), author: "seat:breakout", text: "filled BUY 500 AMD 212.40" },
  { at_utc: etAt(0, 9, 30), author: "seat:breakout", text: "stop moved to 212.40 after +1R" },
  { at_utc: Math.max(etAt(0, 9, 45), NOW - 60), author: "claude-code", text: "range set: 211.52–212.38" },
];

async function sliceF(browser: Browser) {
  const json = (route: Route, body: unknown) =>
    route.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify(body) });
  const panelPage = async () => browser.newPage({ viewport: { width: 1440, height: 900 } });
  const open = async (page: Page, tab: string) => {
    await ready(page, await opening(false));
    return paneTo(page, tab);
  };
  const text = async (page: Page, selector: string) =>
    // A short wait: `until` polls it, and Playwright's own 30 s per read would stretch a miss to minutes.
    ((await page.locator(selector).first().textContent({ timeout: 1000 }).catch(() => null)) ?? "").trim();

  // ── f1. the sim book, from the kernel itself ──────────────────────────────
  const link = (await read("link")) as { accounts: { id: string; bound: boolean }[] };
  const sim = link.accounts.find((row) => row.bound)!;
  const book = (await read(`trading/${sim.id}/account`)) as { money: { equity: string } | null; positions: unknown[] };
  console.log(`  f1 the sim book answered money: ${book.money === null ? "null" : JSON.stringify(book.money)}`);
  const wanted = money(book.money?.equity ?? null);

  const trading = async (page: Page) => {
    await ready(page, await opening(false));
    await openTrading(page);
  };
  const one = await panelPage();
  await trading(one);
  const figure = await until(async () => {
    const said = await text(one, '[data-eid="trading.money"] .tp-ro-i:nth-child(2) .tp-v');
    return said === "" ? null : said;
  });
  is("f1 the equity figure is the kernel's own", wanted, figure);
  for (const name of ["Positions", "Orders", "Order history", "Trade history"]) {
    await bookTab(one, name);
    is(`f1 ${name} is empty`, "There is no trading data here yet", await text(one, '[data-eid="trading"] .tp-empty'));
  }
  await shoot(one, "trading-sim");
  await one.close();

  // ── f2. the panel with two positions, three working orders and fills ─────
  const filled = await panelPage();
  await bookFixture(filled);
  await heldPositions(filled);
  await trading(filled);
  // The tab is kept in the kernel's settings as the mode is (`book/panel.ts`): f1 left it on Trade history.
  await bookTab(filled, "Positions");
  const rows = filled.locator('[data-eid="trading"] tbody tr');
  const counted = await until(async () => ((await rows.count()) === 2 ? true : null));
  is("f2 two positions", true, counted ?? false);
  is("f2 the first position's quantity", "500", await text(filled, '[data-eid="trading"] tbody td:nth-child(4)'));
  await bookTab(filled, "Orders");
  is("f2 three orders, all working", "Working 3", await text(filled, '.tp-sub:nth-child(2)'));
  await bookTab(filled, "Trade history");
  is("f2 three open trades, an entry each", 3, await rows.count());
  is("f2 the newest entry is first, at the kernel's average", "212.48", await text(filled, '[data-eid="trading"] tbody td:nth-child(7)'));
  is("f2 unrealized PnL is the kernel's pushed total", cents(ACCOUNT.day.unrealized, true), await text(filled, '[data-eid="trading.money"] .tp-ro-i:nth-child(4) .tp-pnl').then((t) => t.replace(" USD", "")));
  await shoot(filled, "trading-filled");
  await filled.close();

  // ── f4. notes: the walk's own note, then a feed over two days ─────────────
  is("f4 notes/add accepted", 200, (await post(`desk/${desk}/notes/add`, { text: "the walk was here", author: "walk" })).status);
  const mine = await panelPage();
  await open(mine, "notes");
  const note = mine.locator(".note").filter({ hasText: "the walk was here" });
  const wrote = await until(async () => ((await note.count()) === 1 ? true : null));
  is("f4 the note is in the feed", true, wrote ?? false);
  is("f4 the author wears the other glyph", "◆ walk", (await note.locator(".au").textContent())?.trim());
  is("f4 the day header is today in ET", etDay(NOW), await text(mine, '[data-eid="notes"] .notes-day'));
  await shoot(mine, "notes-walk");
  await mine.close();

  const feed = await panelPage();
  await feed.route("**/read/desk/*/notes", (route) => json(route, NOTES));
  const notes = await open(feed, "notes");
  const days = feed.locator('[data-eid="notes"] .notes-day');
  const grouped = await until(async () => ((await days.count()) === 2 ? true : null));
  is("f4 five notes make two days", true, grouped ?? false);
  is("f4 the newest day is first", etDay(NOTES[4]!.at_utc), (await days.first().textContent())?.trim());
  for (const [where, glyph] of [
    [3, "▲ seat:breakout"],
    [4, "◆ claude-code"],
    [1, "● user"],
  ] as const) {
    const row = feed.locator(".note").filter({ hasText: NOTES[where]!.text });
    is(`f4 ${NOTES[where]!.author} by glyph`, glyph, (await row.locator(".au").textContent())?.trim());
  }
  await shoot(feed, "notes-feed");
  await feed.close();
  // The popup floats over every later page's book: closed, it intercepts none of their clicks.
  await post(`desk/${desk}/layout/close_pane`, { pane_id: notes });
}

// slice E — the chart pane: the legend's readout, every bound series, volume,
// the crosshair, the two controls, the range the kernel holds, every object
// kind, and fills as trade marks.

async function sliceE(browser: Browser) {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  await ready(page, await opening(false));
  const pane = tile(page);
  const mark = (name: string) => pane.locator(".chart").getAttribute(name);
  const viewOf = async () => (await read(`${chart}/view`)) as { symbol: string; timeframe: string };
  const two = (n: number) => n.toFixed(2);

  // ── e1. the legend reads the last row, and the kernel's own liveness word ──
  const last = (await rowsOf(chart)).at(-1)!;
  const ohlc = await pane.locator(".lg-ohlc b").allTextContents();
  is(
    "e1 the legend's OHLC is the last row",
    [last.o, last.h, last.l, last.c].map(two).join(" "),
    ohlc.slice(0, 4).join(" "),
  );
  const chip = ((await pane.locator('[data-eid="pane.legend.liveness"] .words').textContent()) ?? "").trim();
  // In session a feed that streams nothing reads `Not live · as of <time>` (Legend.tsx); else the kernel's word.
  const liveness = (await statusOf(chart)).liveness ?? "";
  is("e1 the liveness chip is the kernel's word", liveness === "historical" && /^Not live · as of \d/.test(chip) ? chip : sentence(liveness), chip);
  await shoot(page, "e1-ohlc");

  // ── e2. a second indicator: EVERY bound series is drawn and read out ───────
  const bound = (await read(`${chart}/indicators`)) as { definition: { id: string } }[];
  const catalogue = (await read("catalog?kind=indicator")) as { rows: IndicatorRow[] };
  const second = catalogue.rows.find((entry) => !bound.some((b) => b.definition.id === entry.id))!;
  is(
    "e2 a second indicator binds",
    200,
    (await post(`${chart}/add_indicator`, { pane_id: driven, definition: second.id, params: second.indicator.defaults })).status,
  );
  // One row per binding, its outputs' values side by side (`Legend.tsx`), in the strip it draws in.
  const rows = pane.locator(".lg-ind .r");
  const after = await until(async () => {
    const reply = await valuesOf(chart);
    const bindings = ((await read(`${chart}/indicators`)) as unknown[]).length;
    return bindings === bound.length + 1 && (await rows.count()) === bindings ? { reply, bindings } : null;
  });
  if (after === null) {
    fail("e2 the legend draws one row per binding", "a row per bound indicator", `${await rows.count()} rows`);
  } else {
    pass("e2 the legend draws one row per binding", `${after.bindings} rows`);
    // Each binding's row reads its outputs' last values, `get/indicators`' by the binding's id.
    const bindings = (await read(`${chart}/indicators`)) as { id: string; definition: { source: string } }[];
    for (const { id, definition } of bindings) {
      const want = after.reply.indicators.filter((one) => one.id === id).map((one) => one.v.at(-1)).filter((v): v is number => typeof v === "number");
      const shown = await pane.locator(`.lg-ind .r[data-id="${id}"] .iv`).evaluateAll((all) =>
        all.filter((iv) => (iv as HTMLElement).style.display !== "none").map((iv) => (iv.textContent ?? "").trim()).filter((text) => text !== "—"),
      );
      const printed = shown.map(figure);
      const same = want.length > 0 && printed.length === want.length && want.every((v, n) => close(printed[n]!, v));
      same
        ? pass(`e2 ${definition.source} reads the node's last values`, shown.join(" "))
        : fail(`e2 ${definition.source} reads the node's last values`, want.map((v) => v.toFixed(2)).join(" ") || "a value", shown.join(" ") || "none");
    }
    // An output with no value at all (SMA's Bollinger bands with Smoothing off) is not drawn (`marks.ts` `withValues`).
    is("e2 data-series", after.reply.indicators.filter((one) => one.v.some((v) => typeof v === "number")).length, await num(page, "data-series"));
  }

  // ── e3. the volume histogram ──────────────────────────────────────────────
  is("e3 one volume bar a candle", await num(page, "data-bars"), await num(page, "data-volume"));
  await notBlank(page, "e3 volume");
  await shoot(page, "e3-volume");

  // ── e4. the crosshair, its two tags, and the readout that follows it ──────
  const e4Probe = async () => {
    const seen = await page.evaluate(
      ([x, y, chart]) => {
        const under = document.elementFromPoint(x, y);
        const name = (el: Element | null) =>
          el ? `${el.tagName.toLowerCase()}${el.getAttribute("data-eid") ? `[data-eid=${el.getAttribute("data-eid")}]` : ""}${typeof el.className === "string" && el.className ? `.${el.className.trim().split(/\s+/).join(".")}` : ""}` : "nothing";
        return { under: name(under), inPlot: !!chart && !!under && (chart as Element).contains(under), same: !!chart && (chart as Element).isConnected };
      },
      [aim.x, aim.y, plot] as const,
    );
    console.log(
      `  e4 probe: data-cross-i ${await mark("data-cross-i")}, data-dragging ${await mark("data-dragging")}, under the pointer ${seen.under} (${seen.inPlot ? "inside" : "outside"} the plot), the plot ${seen.same ? "is the same node" : "remounted"}`,
    );
  };
  const box = (await pane.locator(".chart").boundingBox())!;
  const aim = { x: box.x + box.width * 0.45, y: box.y + box.height * 0.5 };
  await page.mouse.move(aim.x, aim.y);
  const plot = await pane.locator(".chart").elementHandle();
  const at = await until(async () => {
    const seen = Number(await mark("data-cross-i"));
    return seen >= 0 ? seen : null;
  }, 6000);
  if (at === null) {
    fail("e4 the crosshair names the bar under the pointer", "data-cross-i of 0 or more", String(await mark("data-cross-i")));
  } else {
    pass("e4 the crosshair names the bar under the pointer", `bar ${at}`);
    // Over the axis + (`chart.css`: `.pane:has(.axcross:not(.off)) .xtag.p`), the price tag is the +'s own.
    // `.axcross.off` is opacity 0, which Playwright counts as visible: only a shown + stands in for the tag.
    const priceTag = (await pane.locator(".xtag.p").isVisible()) || (await pane.locator('.axcross:not(.off) [data-eid="ch.axis.cross"]').isVisible());
    const timeTag = await pane.locator(".xtag.t").isVisible();
    is("e4 the price tag is drawn", true, priceTag);
    is("e4 the time tag is drawn", true, timeTag);
    // A still pointer that loses its hover names its cause: what lies under it, and whether the plot remounted.
    if (!priceTag || !timeTag) await e4Probe();
    const hovered = (await rowsOf(chart))[at]!;
    const legend = await pane.locator(".lg-ohlc b").first().textContent();
    is("e4 the legend reads the hovered bar", two(hovered.o), legend);
    if (legend !== two(hovered.o) && priceTag && timeTag) await e4Probe();
    await shoot(page, "e4-crosshair");
  }
  await page.mouse.move(box.x + box.width / 2, box.y - 30);
  const cleared = await until(async () => ((await mark("data-cross-i")) === "-1" ? true : null), 6000);
  is("e4 the crosshair clears off the plot", true, cleared ?? false);

  // ── e5. the chart head's interval menu ─────────────────────────────────────
  const took = async (word: string) => until(async () => ((await viewOf()).timeframe === word ? true : null), 5000);
  for (const [word, step] of [
    ["1h", "e5 the interval menu sets 1h"],
    ["D", "e5 and takes it back to D"],
  ] as const) {
    await page.locator(`[data-eid="w.${driven}.interval"]`).click();
    await page.getByRole("menuitemradio", { name: intervalWords(word), exact: true }).click();
    (await took(word)) ? pass(step, word) : fail(step, `the view on ${word}`, JSON.stringify(await viewOf()));
    // The interval menu closes on its pick, as the style menu's (`closeOnClick`).
    const shut = await until(async () => ((await page.locator(`[data-eid="w.${driven}.interval"]`).getAttribute("aria-expanded")) === "false" ? true : null), 2000);
    is(`${step}: the menu closes on its pick`, true, shut ?? false);
    if (!shut) await page.keyboard.press("Escape");
    await until(async () => ((await num(page, "data-bars")) > 0 ? true : null), 10_000);
  }
  await nap(600);
  await shoot(page, "e5-timeframe");

  // ── e6. the symbol control ────────────────────────────────────────────────
  await page.locator('[data-eid="toolbar.symbol"]').click();
  const input = page.locator('[data-eid="search.input"]');
  await input.fill("AAPL");
  await input.press("Enter");
  const swapped = await until(async () => {
    const seen = await viewOf();
    return seen.symbol === "equity:AAPL" && (await num(page, "data-bars")) > 0 ? seen.symbol : null;
  });
  is("e6 the symbol control sets AAPL", "equity:AAPL", swapped ?? (await viewOf()).symbol);
  await nap(700);
  await shoot(page, "e6-symbol");

  // ── e7. a settled gesture commits the range to the kernel ─────────────────
  const asked: { from: number; to: number }[] = [];
  await page.route("**/set_visible_range", async (route) => {
    asked.push(route.request().postDataJSON() as { from: number; to: number });
    await route.continue();
  });
  const extent = (await valuesOf(chart)) as { first_utc: number; last_utc: number };
  const level = await num(page, "data-hline-y");
  // A drag on the legend, whose rows (one per binding since e2) reach well into the plot's top, or on the line pans nothing:
  // the drags run along the middle of the widest band of plot clear of both, wherever the bars put the line.
  const legend = (await pane.locator('[data-eid="pane.legend"]').boundingBox())!;
  const top = legend.y + legend.height;
  const bottom = box.y + box.height;
  const line = box.y + level;
  const [from, to] = line > top && line < bottom ? (line - top > bottom - line ? [top, line] : [line, bottom]) : [top, bottom];
  const panY = (from + to) / 2;
  // A press on an event badge (`pane.event`, which stacks up from the plot's floor to wherever the live events fall) is the badge's, not a pan:
  // the press starts at the nearest x with no badge under it.
  const drag = async (from: number, to: number) => {
    const free = await page.evaluate(
      ([x, y]) => {
        for (const step of [0, 1, -1, 2, -2, 3, -3, 4, -4, 5, -5, 6, -6]) {
          if (!document.elementFromPoint(x! + step * 16, y!)?.closest('[data-eid="pane.event"]')) return step * 16;
        }
        return null;
      },
      [from, panY],
    );
    if (free === null) throw new Error(`e7 no x within 96 px of ${from} is clear of an event badge`);
    to += free;
    from += free;
    await page.mouse.move(from, panY);
    await page.mouse.down();
    await page.mouse.move(to, panY, { steps: 20 });
    await page.mouse.up();
  };
  const posted = page.waitForRequest((request) => request.url().endsWith("/set_visible_range"), { timeout: 60_000 }).catch(() => null);
  await drag(box.x + box.width * 0.7, box.x + box.width * 0.7 - 200);
  await posted;
  const committed = asked.at(-1);
  if (!committed) {
    fail("e7 a settled pan commits the range", "one set_visible_range", "no POST");
  } else {
    committed.from < committed.to
      ? pass("e7 the committed range is ordered", `${committed.from} → ${committed.to}`)
      : fail("e7 the committed range is ordered", "start before end", JSON.stringify(committed));
    is(
      "e7 the committed range is inside the extent",
      true,
      committed.from >= extent.first_utc && committed.to <= extent.last_utc,
    );
    const status = (await until(async () => (await mark("data-range-status")) || null, 60_000)) ?? "";
    ["200", "202"].includes(status)
      ? pass("e7 the kernel took it", status)
      : fail("e7 the kernel took it", "200 or 202", status || "nothing");
  }
  await shoot(page, "e7-range");

  // ── e8. panned past the first bar, the page asks for older history ────────
  // The extent is whatever e7's load left, not what it started at: the ask that
  // counts is one behind the bars the pane is holding NOW.
  const behind = (await valuesOf(chart)) as { first_utc: number; last_utc: number };
  // The window e7 left is as wide as the walk's earlier steps zoomed it (a few bars in the full walk), more drags than any cap from the
  // last bar to the first: the agent frames the pane on the first 60 bars, as the pane follows the kernel's range, and the drags start there.
  const oldest = await rowsOf(chart);
  await post(`${chart}/set_visible_range`, { pane_id: driven, from: oldest[0]!.t, to: oldest[Math.min(59, oldest.length - 1)]!.t });
  await nap(1500);
  const seen = asked.length;
  // Drags rightward until an ask lands behind the first bar it holds: how many is the bars it holds over the
  // pane's width (one full window of empty is all the page allows past it). `panY` keeps off the level.
  for (let n = 0; n < 12 && !asked.slice(seen).some((one) => one.from < behind.first_utc); n++) {
    await drag(box.x + box.width * 0.1, box.x + box.width * 0.95);
    await nap(1500);
  }
  const older = asked.slice(seen).find((one) => one.from < behind.first_utc);
  if (older) {
    pass("e8 the page asked behind the extent", `${older.from} < ${behind.first_utc}`);
  } else {
    // An earlier step may have loaded the history behind the extent already: the pane then holds more bars than the
    // kernel's pair's own window starting at it, and no older ask is owed.
    const held = await num(page, "data-bars");
    held > oldest.length
      ? pass("e8 the pane already holds the bars behind the extent, so the page asks none", `${held} bars held over the window's ${oldest.length} from ${oldest[0]!.t}`)
      : fail("e8 the page asked behind the extent", `a start before ${behind.first_utc}, or the bars behind it held`, `${JSON.stringify(asked.slice(seen))}, ${held} bars held of ${oldest.length}, first ${oldest[0]!.t}`);
  }
  const status = (await mark("data-range-status")) ?? "";
  if (status === "202") {
    const grew = await until(async () => ((await mark("data-loading")) === "false" ? await num(page, "data-bars") : null), 13_000);
    grew === null ? fail("e8 the loading cap cleared", "data-loading false", "still true") : pass("e8 the loading cap cleared", `${grew} bars`);
  } else if (status === "200") {
    // This kernel serves deeper history off the store in the same breath.
    pass("e8 the kernel loaded the older window", `200, ${await num(page, "data-bars")} bars`);
  } else if (status === "409") {
    pass("e8 the keyless kernel has no deeper history, or a load was in flight", "409");
  } else {
    fail("e8 the older-bars ask", "200, 202 or 409", status || "nothing");
  }
  await shoot(page, "e8-older");

  // the kernel frames the window; the page follows it back to the last 200 bars
  const loaded = await rowsOf(chart);
  await post(`${chart}/set_visible_range`, {
    pane_id: driven,
    from: loaded[Math.max(0, loaded.length - 200)]!.t,
    to: loaded.at(-1)!.t,
  });
  await until(async () => ((await num(page, "data-bars")) > 0 ? true : null));
  await nap(1000);

  // ── e9. every object kind the kernel serves, in its own style ─────────────
  const drawnOn = await rowsOf(chart);
  const a = drawnOn[Math.max(0, drawnOn.length - 60)]!;
  const b = drawnOn.at(-10)!;
  const anchor = (row: Bar, price: number) => ({ kind: "time_price", time: row.t, price });
  await post(`${chart}/add_annotation`, {
    pane_id: driven,
    primitive: {
      kind: "trendline",
      payload: { a: anchor(a, a.c), b: anchor(b, b.c), extend_left: false, extend_right: true },
    },
    style: { color: "#5fb8d9", opacity: 0.9, width: "medium", line_style: "dashed" },
    scope: { kind: "desk" },
  });
  await post(`${chart}/add_annotation`, {
    pane_id: driven,
    primitive: { kind: "rectangle", payload: { a: anchor(a, a.l), b: anchor(b, b.h) } },
    style: { color: "#b9a3f2", opacity: 1, width: "thin", line_style: "solid" },
    scope: { kind: "desk" },
  });
  await post(`${chart}/add_annotation`, {
    pane_id: driven,
    primitive: { kind: "horizontal", payload: { anchor: { kind: "price_only", price: Number(two(b.c)) } } },
    style: { color: "#dad2c4", opacity: 1, width: "medium", line_style: "solid" },
    label: "walk level",
    scope: { kind: "desk" },
  });
  const held = await until(async () => {
    const all = (await read(`${chart}/objects`)) as unknown[];
    return (await num(page, "data-objects")) === all.length ? all.length : null;
  });
  held === null
    ? fail("e9 every object the kernel holds is drawn", "data-objects equal to the node", String(await num(page, "data-objects")))
    : pass("e9 every object the kernel holds is drawn", `${held} objects`);
  is("e9 no kind went unrecognised", "0", await attr(page, "data-objects-unknown"));
  is("e9 the labelled object carries its chip", "walk level", await pane.locator(".orderline .lb").first().textContent());
  await notBlank(page, "e9 objects");
  await shoot(page, "e9-objects");

  // ── e10. fills as trade marks, off a stubbed journal ──────────────────────
  // The view's symbol is typed (`equity:AAPL`), a fill's instrument names the bare symbol.
  const symbolNow = (await viewOf()).symbol.replace(/^equity:/, "");
  const seed = drawnOn.at(-3)!;
  const marks = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  await marks.route("**/read/trading/*/fills", (route) =>
    route.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify([
        {
          id: "00000000-0000-0000-0000-000000000000",
          instrument: { Equity: { symbol: symbolNow } },
          leg: null,
          side: "Buy",
          qty: "140",
          price: String(seed.c),
          at: seed.t,
          order_id: "o1",
          execution_id: "e1",
          fee: null,
          realized: null,
          source: "BrokerWire",
        },
      ]),
    }),
  );
  await ready(marks, await opening(false));
  const drew = await until(async () =>
    (await tile(marks).locator(".chart").getAttribute("data-trades")) === "1" ? true : null,
  );
  is("e10 the stubbed fill draws one trade mark", true, drew ?? false);
  const label = ((await tile(marks).locator(".tm-buy .tm-l").first().textContent()) ?? "").trim();
  is("e10 the mark's label names the fill", true, /^\S+ @ \S+$/.test(label));
  await shoot(marks, "e10-trades");
  await marks.close();
  is("e10 a pane with no fills draws none", "0", await mark("data-trades"));

  // ── e12. the kernel's chart styles and figures: Renko on its box, Heikin Ashi, the profile ─
  const timeBars = await num(page, "data-bars");
  is("e12 Renko is set", 200, (await post(`${chart}/set_view`, { style: "renko" })).status);
  const sized = await until(async () => {
    const view = (await read(`${chart}/view`)) as { box_size: string | null; box_method: string | null };
    return view.box_size !== null ? view : null;
  });
  is("e12 the kernel sizes the box on its ATR", "atr", sized?.box_method ?? "no box");
  const title = pane.locator(".lg-ohlc > span:first-child > i");
  is("e12 the legend's title is the kernel's box", `Renko [ATR(14), ${sized?.box_size}]`, await until(async () => ((await title.textContent()) ?? "").startsWith("Renko") ? await title.textContent() : null));
  const bricks = await until(async () => ((await num(page, "data-bars")) !== timeBars ? await num(page, "data-bars") : null));
  bricks !== null && bricks > 0 ? pass("e12 the bricks are the kernel's styled rows", `${bricks} bricks over ${timeBars} bars`) : fail("e12 the bricks are the kernel's styled rows", "bricks", String(bricks));
  await notBlank(page, "e12 renko");
  await shoot(page, "e12-renko");
  is("e12 Heikin Ashi is set", 200, (await post(`${chart}/set_view`, { style: "heikin" })).status);
  is("e12 Heikin Ashi draws a bar a bar", timeBars, await until(async () => ((await num(page, "data-bars")) === timeBars && (await pane.locator(".lg-ohlc i").first().textContent())?.startsWith("HA") ? timeBars : null)));
  await notBlank(page, "e12 heikin");
  await shoot(page, "e12-heikin");
  is("e12 Volume Profile on candles", 200, (await post(`${chart}/set_view`, { style: "candles", profile: true })).status);
  const poc = await until(async () => (await pane.locator(".plot").getAttribute("data-profile-poc")) || null);
  poc !== null ? pass("e12 the profile is the kernel's", `POC ${poc}`) : fail("e12 the profile is the kernel's", "a POC", "none");
  await shoot(page, "e12-profile");
  is("e12 the profile off", 200, (await post(`${chart}/set_view`, { profile: false })).status);

  // ── e11. the scene, for a reviewer's eye ──────────────────────────────────
  await shoot(page, "e11-scene");
  // e2's second binding goes with the slice: the catalog's first unbound entry draws in its own strip (Accum/dist),
  // which left the main plot short under t's axis wheel and sl1 drag, s3's + and p1's legend.
  const seconds = ((await read(`${chart}/indicators`)) as { id: string; definition: { id: string } }[]).filter((one) => one.definition.id === second.id);
  for (const one of seconds) is("e the second indicator is removed", 200, (await post(`${chart}/remove_indicator`, { id: one.id })).status);
  await page.close();
}

// slice H — the acts in the panels: Cancel, behind the shared
// confirm. Every refusal here is the kernel's own; nothing leaves for a venue.
async function sliceH(browser: Browser) {
  const json = (route: Route, body: unknown, status = 200) =>
    route.fulfill({ status, contentType: "application/json", body: JSON.stringify(body) });
  const link = (await read("link")) as { accounts: { id: string; bound: boolean }[] };
  const sim = link.accounts.find((row) => row.bound)!;
  const focused = (page: Page) => page.evaluate(() => document.activeElement?.getAttribute("data-eid") ?? null);
  const panelPage = async () => browser.newPage({ viewport: { width: 1440, height: 900 } });

  // ── h5. Cancel, on a stubbed working book ─────────────────────────────────
  const book = await panelPage();
  const cancels: string[] = [];
  book.on("request", (one) => {
    if (/\/orders\/[^/]+\/cancel$/.test(one.url())) cancels.push(one.url());
  });
  await bookFixture(book);
  await heldPositions(book);
  await ready(book, await opening(false));
  await openTrading(book);
  await book.getByRole("tab", { name: /^Orders \d+$/ }).click();
  const orders = book.locator('[data-eid="trading"] tbody tr');
  const drawn = await until(async () => ((await orders.count()) === 3 ? true : null));
  is("h5 three orders", true, drawn ?? false);
  is("h5 every working line offers Cancel", 3, await book.locator('[data-eid="trading"] [aria-label^="Cancel "]').count());
  is("h5 no send control with no ticket", 0, await book.locator(".tk-commit").count());

  const cancelConfirm = book.locator('[data-eid="trading.confirm"]');
  await book.getByRole("button", { name: "Cancel AMD sell" }).click();
  const named = await until(async () => cancelConfirm.locator(".num").first().textContent().catch(() => null));
  is("h5 the confirm names the order", "AMD / Sell Limit 500 @ 214.20", (named ?? "").trim());
  const safeHere = await until(async () => ((await focused(book)) === "trading.confirm.keep" ? true : null), 6000);
  is("h5 the confirm focuses Keep order", true, safeHere ?? false);
  await book.locator('[data-eid="trading.confirm.keep"]').click();
  const closed = await until(async () => ((await cancelConfirm.count()) === 0 ? true : null));
  is("h5 Keep closed it", true, closed ?? false);
  is("h5 Keep asked no cancel", 0, cancels.length);

  await book.getByRole("button", { name: "Cancel AMD sell" }).click();
  await book.locator('[data-eid="trading.confirm.confirm"]').click();
  const answer = await until(async () => book.locator('[data-eid="notice"] .nt-words').first().textContent().catch(() => null));
  is("h5 the kernel's own words for an id it never held", `no order i1 on ${sim.id}`, (answer ?? "").trim());

  await book.route("**/verb/trading/*/orders/v9/cancel", (route) => json(route, { node: "x" }, 202));
  await book.getByRole("button", { name: "Cancel TSLA sell" }).click();
  await book.locator('[data-eid="trading.confirm.confirm"]').click();
  const sent = await until(async () => (cancels.at(-1)?.endsWith("/orders/v9/cancel") ? true : null));
  is("h5 it went to the venue row's own id", true, sent ?? false);
  await shoot(book, "trading-cancel");
  await book.close();
}

// slice P — the polish gate: crispness against the device pixel grid, the one
// glass holding its own content, the table gutters and the type floor. Every
// number here is measured in the page; the shots are still only for the eye.

/** The marks' own colours, off the tokens the canvas was cleared with. */
const rgb = (hex: string): [number, number, number] => [
  Number.parseInt(hex.slice(1, 3), 16),
  Number.parseInt(hex.slice(3, 5), 16),
  Number.parseInt(hex.slice(5, 7), 16),
];

/**
 * A snapped mark has hard edges: sample the tallest runs of pure up/down colour
 * and look at the pixels beside them. A neighbour that is neither the mark nor
 * the ground but a mix of the two is an edge straddling a device pixel.
 */
async function crispness(page: Page, pane = driven): Promise<{ columns: number; blends: number; worst: string }> {
  const shot = (await face(page, pane).screenshot()).toString("base64");
  // What the legend paints in the marks' own colours sits over them in a small pane, a blend by design beside a column:
  // its OHLC line (measured: a down day's red `(` by a red volume column). No column is read inside it. As fractions of
  // the canvas, which the shot may scale.
  const canvas = (await face(page, pane).boundingBox())!;
  const keys = (await tile(page, pane).locator(".lg-ohlc").evaluateAll((els) =>
    els.map((el) => el.getBoundingClientRect()).filter((r) => r.width > 0 && r.height > 0).map((r) => [r.left, r.top, r.right, r.bottom]),
  )).map(([l, t, r, b]) => [(l! - canvas.x) / canvas.width, (t! - canvas.y) / canvas.height, (r! - canvas.x) / canvas.width, (b! - canvas.y) / canvas.height]);
  const tokens = await page.evaluate(() => {
    const style = getComputedStyle(document.documentElement);
    return ["--up", "--down", "--ground"].map((name) => style.getPropertyValue(name).trim());
  });
  const shades = tokens.map(rgb);
  return page.evaluate(
    async ({ data, marks, keys }) => {
      // Decoded here, not fetched: the page's CSP keeps `connect-src` to its own origin.
      const blob = new Blob([Uint8Array.from(atob(data), (c) => c.charCodeAt(0))], { type: "image/png" });
      const bitmap = await createImageBitmap(blob);
      const surface = new OffscreenCanvas(bitmap.width, bitmap.height);
      const ctx = surface.getContext("2d") as OffscreenCanvasRenderingContext2D;
      ctx.drawImage(bitmap, 0, 0);
      const { width, height } = bitmap;
      const px = ctx.getImageData(0, 0, width, height).data;
      const at = (x: number, y: number): [number, number, number] => {
        const i = (y * width + x) * 4;
        return [px[i]!, px[i + 1]!, px[i + 2]!];
      };
      const { up, down, ground } = marks;
      const near = (c: number[], t: number[]) => Math.hypot(c[0]! - t[0]!, c[1]! - t[1]!, c[2]! - t[2]!) < 9;
      const isMark = (c: number[]) => near(c, up) || near(c, down);
      // On the line from the ground to a mark, and at neither end: a half-lit edge.
      const isBlend = (c: number[]) =>
        [up, down].some((m) => {
          const d = [m[0]! - ground[0]!, m[1]! - ground[1]!, m[2]! - ground[2]!];
          const v = [c[0]! - ground[0]!, c[1]! - ground[1]!, c[2]! - ground[2]!];
          const len = d[0]! ** 2 + d[1]! ** 2 + d[2]! ** 2;
          const t = (v[0]! * d[0]! + v[1]! * d[1]! + v[2]! * d[2]!) / len;
          if (t <= 0.15 || t >= 0.85) return false;
          const off = [v[0]! - t * d[0]!, v[1]! - t * d[1]!, v[2]! - t * d[2]!];
          return Math.hypot(off[0]!, off[1]!, off[2]!) < 10;
        });
      // The volume band owns the bottom fifth: alpha over the ground is a blend
      // by design, so the marks are read above it.
      const floor = Math.floor(height * 0.75);
      const covered = (x: number, y: number) =>
        keys.some(([l, t, r, b]) => x >= l! * width - 2 && x <= r! * width + 2 && y >= t! * height - 2 && y <= b! * height + 2);
      const runs: { x: number; y: number; run: number }[] = [];
      for (let x = 1; x < width - 1; x++) {
        let run = 0;
        let best = { x, y: 0, run: 0 };
        for (let y = 0; y < floor; y++) {
          run = isMark(at(x, y)) && !covered(x, y) ? run + 1 : 0;
          if (run > best.run) best = { x, y: y - Math.floor(run / 2), run };
        }
        if (best.run >= 6) runs.push(best);
      }
      runs.sort((a, b) => b.run - a.run);
      const columns = runs.slice(0, 24);
      let blends = 0;
      let worst = "";
      let judged = 0;
      for (const column of columns) {
        if ([-2, -1, 1, 2].every((dx) => [-2, -1, 0, 1, 2].some((dy) => covered(column.x + dx, column.y + dy)))) continue;
        judged += 1;
        for (const dx of [-2, -1, 1, 2]) {
          const x = column.x + dx;
          const c = at(x, column.y);
          // A blend that does not run down the column is something crossing it:
          // a body's own top or bottom edge (y is a price, and is not snapped),
          // or the last-price line, which is the mark's colour at half opacity.
          if ([-2, -1, 0, 1, 2].some((dy) => covered(x, column.y + dy))) continue;
          if (![-2, -1, 0, 1, 2].every((dy) => isBlend(at(x, column.y + dy)))) continue;
          blends += 1;
          worst ||= `x=${x} y=${column.y} rgb(${c.join(",")})`;
        }
      }
      return { columns: judged, blends, worst };
    },
    { data: shot, marks: { up: shades[0]!, down: shades[1]!, ground: shades[2]! }, keys },
  );
}

/** Every element whose own text carries a word or a number, and how big it is set. */
const typeFloor = (page: Page) =>
  page.evaluate(() => {
    let smallest = { size: 99, words: "" };
    for (const el of document.querySelectorAll<HTMLElement>("body *")) {
      const own = [...el.childNodes]
        .filter((node) => node.nodeType === 3)
        .map((node) => node.textContent ?? "")
        .join("");
      // A bare glyph — the liveness dot, a fill's arrow — is a mark, not type.
      if (!/[A-Za-z0-9]/.test(own)) continue;
      if (el.offsetParent === null && el.tagName !== "BODY") continue;
      // The ticket's USD after a figure is 9px, below the floor by design (tokens.css `--fs-unit`): staged on the sim row since s4, the ticket is open.
      if (el.tagName === "SMALL" && el.closest(".tk-info-r, .tk-beside")) continue;
      const size = Number.parseFloat(getComputedStyle(el).fontSize);
      if (size === 0) continue; // draws no glyph at all: a name for the machine
      if (size < smallest.size) smallest = { size, words: own.trim().slice(0, 24) };
    }
    return smallest;
  });

async function sliceP(browser: Browser) {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  await ready(page, await opening(false));
  const pane = tile(page);
  await closeTrading(page);
  // A Notes pane docked beside the chart narrows it under the legend's 520 px strip (`chart.css`); p1's strip is that narrow pane's.
  const docked = await post(`desk/${desk}/layout/add_pane`, { kind: "notes", anchor_pane_id: driven, position: "right" });
  const notesPane = ((docked.body as { pane_ids?: number[] } | null)?.pane_ids ?? [])[0];
  await page.locator(`[data-eid="pane"][data-pane-id="${notesPane}"]`).waitFor({ timeout: 10_000 });
  // The slices before this one pan and zoom the chart (e7's drags, t's wheel) and the page holds every bar the store has: p6 judges
  // columns of candles, so the kernel frames the pane on its last 40 bars (a few pixels each in the four-pane canvas), which the pane follows.
  const framed = await rowsOf(chart);
  await post(`${chart}/set_visible_range`, { pane_id: driven, from: framed[Math.max(0, framed.length - 40)]!.t, to: framed.at(-1)!.t });
  await nap(1500);

  // ── p1. four indicators, and nothing of the legend outside its own rim ────
  const bound = (await read(`${chart}/indicators`)) as { definition: { id: string } }[];
  // Overlays only: the catalog runs by name, its first entries strips (accdist, adr, adx), and three
  // strips leave the main plot too short for its own legend.
  const catalogue = ((await read("catalog?kind=indicator")) as { rows: IndicatorRow[] }).rows.filter((entry) => entry.indicator.pane === "overlay");
  // A binding a legend row (its outputs side by side), so bindings are what is counted.
  const seriesOf = async () => ((await read(`${chart}/indicators`)) as unknown[]).length;
  const want = Math.min(4, catalogue.length);
  for (const entry of catalogue) {
    if ((await seriesOf()) >= want) break;
    if (bound.some((one) => one.definition.id === entry.id)) continue;
    await post(`${chart}/add_indicator`, { pane_id: driven, definition: entry.id, params: entry.indicator.defaults });
  }
  const drawn = await until(async () => ((await pane.locator(".lg-ind .r").count()) >= want ? true : null));
  is(`p1 the legend draws ${want} indicators`, true, drawn ?? false);
  const held = await pane.locator('[data-eid="pane.legend"]').evaluate((el) => {
    const box = el.getBoundingClientRect();
    const out = [...el.children]
      .map((child) => child.getBoundingClientRect())
      .filter((r) => r.width > 0 && r.height > 0) // display:none and display:contents have no box
      .filter((r) => r.bottom > box.bottom + 0.5 || r.right > box.right + 0.5 || r.top < box.top - 0.5);
    return { over: out.length, clipped: el.scrollHeight - el.clientHeight, height: Math.round(box.height) };
  });
  held.over === 0 && held.clipped <= 1
    ? pass("p1 every legend line is inside the legend", `${held.height}px tall, nothing clipped`)
    : fail("p1 every legend line is inside the legend", "no row past the rim", JSON.stringify(held));
  const wide = (await pane.boundingBox())!;
  const strip = await oneStrip(pane);
  strip.swatches > 0 && strip.off === 0
    ? pass("p1 the four-pane legend's symbol and swatches are one strip", `${Math.round(wide.width)}px pane, ${strip.swatches} swatches on the symbol's line`)
    : fail("p1 the four-pane legend's symbol and swatches are one strip", "every swatch on the symbol's line", `${strip.off} of ${strip.swatches} off it in a ${Math.round(wide.width)}px pane`);
  await shoot(page, "p1-legend-four");

  // ── p3. the panel's column gutters ────────────────────────────────────────
  await openTrading(page);
  await until(async () => ((await page.locator("thead th").count()) > 0 ? true : null));
  const gutter = await page.evaluate(() => {
    // The gutter is what the two paddings hold apart: where a header is wider
    // than its own column it bleeds into it, and that is the column's width.
    const inner = (el: Element) => {
      const box = el.getBoundingClientRect();
      const style = getComputedStyle(el);
      return { left: box.left + Number.parseFloat(style.paddingLeft), right: box.right - Number.parseFloat(style.paddingRight) };
    };
    let worst = { gap: 99, pair: "" };
    for (const head of document.querySelectorAll("thead tr")) {
      const cells = [...head.children];
      for (let n = 0; n + 1 < cells.length; n++) {
        const gap = inner(cells[n + 1]!).left - inner(cells[n]!).right;
        if (gap < worst.gap) worst = { gap, pair: `${cells[n]!.textContent} | ${cells[n + 1]!.textContent}` };
      }
    }
    return worst;
  });
  gutter.gap >= 8
    ? pass("p3 no two headers fuse", `${gutter.gap.toFixed(1)}px between ${gutter.pair}`)
    : fail("p3 no two headers fuse", "8px or more between headers", `${gutter.gap.toFixed(1)}px at ${gutter.pair}`);

  // ── p7. the panel's tables hold their values whole ────────────────────────
  // The trading panel under the chart shows one tab's table at a time: each is measured in turn.
  const book = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  await bookFixture(book);
  await heldPositions(book);
  await ready(book, await opening(false));
  await openTrading(book);
  const TABLES = [["positions", "Positions"], ["orders", "Orders"], ["trades", "Trade history"]] as const;
  /** Each of the panel's tables, its tab picked, as `measure` reads it off the table on show. */
  const eachTable = async <T,>(measure: (sec: string) => T[]): Promise<T[]> => {
    const all: T[] = [];
    for (const [sec, word] of TABLES) {
      await bookTab(book, word);
      const held = await until(async () => ((await book.locator('[data-eid="trading"] tbody tr').count()) > 0 ? true : null), 5_000);
      if (!held) fail(`p7 the ${sec} tab holds rows`, "the stubbed book's rows", "none");
      all.push(...(await book.evaluate(measure, sec)));
    }
    return all;
  };
  const cells = await eachTable((sec) => {
    const host = document.querySelector('[data-eid="trading"] .tp-table');
    const heads = [...(host?.querySelectorAll("thead th") ?? [])].map((th) => (th.textContent ?? "").trim());
    return [...(host?.querySelectorAll("tbody tr") ?? [])].flatMap((row) =>
      [...row.children].map((td, n) => ({
        sec,
        col: heads[n] ?? String(n),
        text: (td.textContent ?? "").trim(),
        over: Math.round((td.scrollWidth - td.clientWidth) * 10) / 10,
      })),
    );
  });
  const cut = cells.filter((cell) => cell.over > 0.5);
  cut.length === 0 && cells.length > 0
    ? pass("p7 no cell is cut in the panel's tables", `${cells.length} cells whole`)
    : fail(
        "p7 no cell is cut in the panel's tables",
        "every value inside its column",
        cut.map((cell) => `${cell.sec} ${cell.col}="${cell.text}" over by ${cell.over}px`).join("; ") || "no cell",
      );
  const prices = cells.filter((cell) => cell.col === "Price" && cell.text !== "—" && cell.text !== "");
  const priced = prices.filter((cell) => /^\d[\d,]*\.\d{2}$/.test(cell.text));
  priced.length === prices.length && prices.length > 0
    ? pass("p7 every price shows its cents", priced.map((cell) => cell.text).join(" "))
    : fail("p7 every price shows its cents", "two decimals on every price", prices.map((cell) => cell.text).join(" ") || "no price cell");
  // A `td` is no scroll container in Chrome, so `scrollWidth` never grows on a
  // clipped cell: the ink's own box against the cell's content box is the check.
  const positionInk = async () => {
    await book.locator('[data-eid="trading"] .tp-tab[data-tab="positions"]').click();
    await nap(200);
    return book.evaluate(() => {
      const seen: { col: string; text: string; ink: number; room: number }[] = [];
      const host = document.querySelector('[data-eid="trading"] .tp-table');
      const heads = [...(host?.querySelectorAll("thead th") ?? [])].map((th) => (th.textContent ?? "").trim());
      for (const row of host?.querySelectorAll("tbody tr") ?? []) {
        [...row.children].forEach((td, n) => {
          const range = document.createRange();
          range.selectNodeContents(td);
          const style = getComputedStyle(td);
          const room = td.clientWidth - Number.parseFloat(style.paddingLeft) - Number.parseFloat(style.paddingRight);
          seen.push({
            col: heads[n] ?? String(n),
            text: (td.textContent ?? "").trim(),
            ink: Math.round(range.getBoundingClientRect().width * 10) / 10,
            room: Math.round(room * 10) / 10,
          });
        });
      }
      return seen;
    });
  };
  // ── p9. the symbol header's own air, at two window widths ────────────────
  for (const width of [1440, 1280] as const) {
    await book.setViewportSize({ width, height: 900 });
    await nap(500);
    const air = await eachTable((sec) => {
      const heads = [...(document.querySelector('[data-eid="trading"] .tp-table')?.querySelectorAll("thead th") ?? [])];
      const head = heads.find((th) => /sym/i.test(th.textContent ?? ""));
      const next = head?.nextElementSibling;
      if (!head || !next) return [];
      // The ink, not the padding box: a header wider than its column bleeds.
      const range = document.createRange();
      range.selectNodeContents(head);
      const ink = range.getBoundingClientRect().right;
      const edge = next.getBoundingClientRect().left + Number.parseFloat(getComputedStyle(next).paddingLeft);
      return [{ sec, head: (head.textContent ?? "").trim(), gap: Math.round((edge - ink) * 10) / 10 }];
    });
    const worst = air.reduce((low, one) => (one.gap < low.gap ? one : low), air[0] ?? { sec: "none", head: "", gap: 0 });
    worst.gap >= 8
      ? pass(`p9 the symbol header keeps its air at ${width}`, air.map((one) => `${one.sec} ${one.gap}px`).join(", "))
      : fail(
          `p9 the symbol header keeps its air at ${width}`,
          "8px or more",
          air.map((one) => `${one.sec} "${one.head}" ${one.gap}px`).join(", ") || "no symbol header",
        );
    const kept = await positionInk();
    const clipped = kept.filter((cell) => cell.ink > cell.room + 0.5);
    clipped.length === 0 && kept.length > 0
      ? pass(
          `p7 every position cell is whole at ${width}`,
          kept.map((cell) => `${cell.col} ${cell.ink}px in ${cell.room}px`).join(", "),
        )
      : fail(
          `p7 every position cell is whole at ${width}`,
          "every position cell inside its column",
          clipped.map((cell) => `${cell.col}="${cell.text}" ${cell.ink}px in ${cell.room}px`).join("; ") || "no position row",
        );
  }
  await book.setViewportSize({ width: 1440, height: 900 });
  await nap(400);
  await shoot(book, "p7-book-tables");
  await book.close();

  // ── p4. the type floor, on every panel ────────────────────────────────────
  for (const tab of ["Trading panel", "Notes"]) {
    await (tab === "Trading panel" ? openTrading(page) : paneTo(page, "notes"));
    await nap(400);
    const small = await typeFloor(page);
    small.size >= 11
      ? pass(`p4 ${tab}: no type under 11px`, `${small.size}px on "${small.words}"`)
      : fail(`p4 ${tab}: no type under 11px`, "11px or more", `${small.size}px on "${small.words}"`);
  }
  await shoot(page, "p4-panel");

  // ── p5. a pane under 420px wears the one-strip legend ────────────────────
  await page.setViewportSize({ width: 1200, height: 760 });
  await nap(1200);
  const small = (await pane.boundingBox())!;
  small.width < 420
    ? pass("p5 the pane is narrower than 420px", `${Math.round(small.width)}px`)
    : fail("p5 the pane is narrower than 420px", "under 420px", `${Math.round(small.width)}px`);
  const narrow = await oneStrip(pane);
  narrow.swatches > 0 && narrow.off === 0
    ? pass("p5 the legend collapses to one strip", `${narrow.swatches} swatches on the symbol's line`)
    : fail("p5 the legend collapses to one strip", "every swatch on the symbol's line", `${narrow.off} of ${narrow.swatches} off it`);

  // ── p6. the marks against the device pixel grid, in the four-pane grid ─────
  await nap(1200);
  // On the grid's largest chart: the driven one shares its column with the docked notes, and the one over the book is
  // as short as its legend, each with the legend over most of its plot.
  const largest = await page.locator('[data-eid="grid"] > [data-eid="pane"][data-kind="chart"]').evaluateAll((all) => {
    const area = (one: Element) => one.getBoundingClientRect().width * one.getBoundingClientRect().height;
    return all.reduce((best, one) => (area(one) > area(best) ? one : best)).getAttribute("data-pane-id");
  });
  const edges = await crispness(page, Number(largest));
  // A floor, so a pane whose marks all sit under the legend's keys cannot pass having judged nothing.
  edges.columns < 6
    ? fail("p6 the candle columns are crisp", "at least 6 columns judged", `${edges.columns}`)
    : edges.blends === 0
      ? pass("p6 the candle columns are crisp", `${edges.columns} columns, no blended edge`)
      : fail("p6 the candle columns are crisp", "no blended edge", `${edges.blends}, first at ${edges.worst}`);
  await shoot(page, "p6-grid-crisp");
  await post(`desk/${desk}/layout/close_pane`, { pane_id: notesPane });
  await page.close();
}

// slice K — the kernel rows the page draws: the left
// bar's desk switch, the feed dot, the session, a limit staged at the spot and
// its entry line on its own symbol's pane alone, the 409 with nothing staged,
// and the Book's day. Last of the walk: k7 buys at market on the sim row.

async function sliceK(browser: Browser) {
  const root = async () => (await (await fetched(`GET / after ${last}`, `${base}/`, { headers })).json()) as { active: string };
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  await ready(page, await opening(false));

  // ── k1. the left bar switches the desk ────────────────────────────────────
  const second = ((await post("desks/new", { name: "walk second" })).body as { desk: string }).desk;
  const both = await until(async () => ((await page.locator('[data-eid^="side.desk."][data-open]').count()) >= 2 ? true : null));
  is("k1 the left bar draws both desks", true, both ?? false);
  for (const [id, name] of [
    [desk, "the boot desk"],
    [second, "walk second"],
    [desk, "the boot desk"],
  ] as const) {
    const row = page.locator(`[data-eid="side.desk.${id}.name"]`);
    await row.click();
    const switched = await until(async () => ((await root()).active === id ? true : null));
    is(`k1 the kernel's active desk is ${name}`, true, switched ?? false);
    const marked = await until(async () => ((await row.getAttribute("aria-current")) === "true" ? true : null));
    is(`k1 the left bar marks ${name} as current`, true, marked ?? false);
  }
  await until(async () => ((await num(page, "data-bars")) > 0 ? true : null));

  // ── k2. the account menu's Connections row reads the feed ─────────────────
  const liveness = (await read("data/liveness")) as { state: string };
  await page.locator('[data-eid="side.account"]').click();
  const said = ((await page.locator('[data-eid="side.account.connections"]').getAttribute("data-tip")) ?? "").split("\n");
  const feeds: Record<string, string> = { none: "No live feed", live: "Live feed", dialing: "Feed connecting", lapsed: "Feed reconnecting" };
  is("k2 the Connections tooltip names the kernel's feed", feeds[liveness.state], said[1]);
  const dot =
    said[2] !== "Taji connected" || said[0]!.endsWith("· connecting") || ["dialing", "lapsed"].includes(liveness.state)
      ? "reconnecting"
      : liveness.state === "live" && (said[0] === "Paper account" || said[0]!.endsWith("· linked"))
        ? "live"
        : "closed";
  is("k2 the Connections dot is the kernel's feed", dot, await page.locator('[data-eid="side.account.connections.dot"]').getAttribute("data-state"));
  await page.keyboard.press("Escape");

  // ── k3. the pane holds its session ────────────────────────────────────────
  const provenance = await statusOf(chart);
  const stamped = await until(async () =>
    (await attr(page, "data-session")) === (provenance.session ?? "") ? true : null,
  );
  is("k3 the pane holds the kernel's session", true, stamped ?? false);
  ["regular", "extended", "24h"].includes(provenance.session ?? "")
    ? pass("k3 the session is one the kernel names", String(provenance.session))
    : fail("k3 the session is one the kernel names", "regular, extended or 24h", String(provenance.session));
  is(
    "k3 the adjustment the store does not state",
    provenance.adjusted === null ? "unknown" : String(provenance.adjusted),
    await attr(page, "data-adjusted"),
  );

  // ── k4. the axis + stages a limit ─────────────────────────────────────────
  const account = bookAccount((await read("link/accounts")) as AccountRow[], null, "paper")?.id ?? "";
  const draftOf = async () => (await read(`trading/${account}/draft`)) as { exec?: string; symbol?: string } | null;
  const entryLine = (pane: number) => tile(page, pane).locator('.orders .ol[data-id="entry"]');
  await stageByAxis(page);
  const staged = await until(async () => (await draftOf())?.exec ?? null);
  is("k4 the axis + stages a limit", "LMT", staged ?? "no draft");
  const drew = await until(async () => ((await entryLine(driven).count()) === 1 ? true : null));
  is("k4 the entry line is drawn", true, drew ?? false);
  const plot = (await face(page).boundingBox())!;
  const line = (await entryLine(driven).boundingBox())!;
  line.y >= plot.y && line.y <= plot.y + plot.height
    ? pass("k4 the entry line is inside the plot", `${(line.y - plot.y).toFixed(1)} of ${plot.height}`)
    : fail("k4 the entry line is inside the plot", `0..${plot.height}`, String(line.y - plot.y));
  // A draft is one symbol's: the pane beside it draws none of its levels.
  const mine = (await draftOf())?.symbol ?? "";
  const besideTile = page.locator(`[data-eid="grid"] > [data-eid="pane"][data-kind="chart"]:not([data-pane-id="${driven}"])`).first();
  // Walked alone (`WALK_ONLY=k`) the boot desk holds one chart; walked whole, step 11 has left four.
  if ((await besideTile.count()) === 0) await post(`desk/${desk}/layout/add_pane`, { anchor_pane_id: driven, position: "right", kind: "chart" });
  is("k4 the grid has a second chart", true, (await until(async () => ((await besideTile.count()) === 1 ? true : null))) ?? false);
  const beside = Number(await besideTile.getAttribute("data-pane-id"));
  const elsewhere = mine.endsWith("MSFT") ? "AAPL" : "MSFT";
  await post(`desk/${desk}/chart/${beside}/set_symbol`, { pane_id: beside, symbol: `equity:${elsewhere}` });
  const other = await until(async () =>
    ((await read(`desk/${desk}/chart/${beside}/view`)) as { symbol: string }).symbol === `equity:${elsewhere}` ? true : null,
  );
  is(`k4 the second pane is on ${elsewhere}`, true, other ?? false);
  const none = await until(async () => ((await entryLine(beside).count()) === 0 ? true : null));
  is(`k4 a pane on ${elsewhere} draws none of ${mine}'s levels`, true, none ?? false);

  // The floating ticket's own close clears the draft.
  await page.locator('[data-eid="tk.close"]').click();
  const dropped = await until(async () => ((await draftOf()) === null ? true : null));
  is("k4 the ticket's close clears the draft", true, dropped ?? false);
  const undrawn = await until(async () => ((await entryLine(driven).count()) === 0 ? true : null));
  is("k4 a cleared draft undraws its lines", true, undrawn ?? false);

  // ── k5. a ladder pane mounts in the grid: the `ladder` plugin's body for the kernel's kind ────────────
  // No anchor: the kernel picks the largest stack with room, which the beside pane, walked alone, is not.
  const ladderAdd = await post(`desk/${desk}/layout/add_pane`, { kind: "ladder" });
  is("k5 the kernel adds a ladder pane", 200, ladderAdd.status);
  const ladderPane = ((ladderAdd.body as { pane_ids?: number[] } | null)?.pane_ids ?? [])[0];
  const mounted = await until(async () => ((await page.locator('[data-eid="pane"][data-kind="ladder"] [data-eid="ladder"]').count()) === 1 ? true : null));
  is("k5 the ladder is mounted in the grid", true, mounted ?? false);
  is("k5 the ladder pane closes", 200, (await post(`desk/${desk}/layout/close_pane`, { pane_id: ladderPane })).status);

  // ── k6. Send with nothing staged is the kernel's 409 ──────────────────────
  // The ticket is closed, so the wire is the probe; the page's own branch is
  // what h5's fixture exercises.
  const nothing = await post(`trading/${account}/draft/place`, {});
  is("k6 place with nothing staged", 409, nothing.status);
  is("k6 the kernel's words", "nothing_staged", (nothing.body as { error?: string } | null)?.error);

  // ── k7. the trading panel holds the day's buy ─────────────────────────────
  // The sim fills an equity Market off a quote or print in its session, else rests it until one comes (`stadium::sim`'s
  // module doc, Equity): in the regular session the buy fills; outside it the kernel holds it working.
  const symbol = ((await read(`${chart}/view`)) as { symbol: string }).symbol;
  const now = Date.now() / 1000;
  const open = ((await read(nowPath(now, "equity")!)) as CalendarNode).sessions.some((s) => now >= s.open_utc && now < s.close_utc);
  const bought = await post(`trading/${account}/account/market`, { symbol, side: "buy", qty: "1" });
  is("k7 a market buy on the sim row", 202, bought.status);
  const fills = async () => ((await read(`trading/${account}/account`)) as { day: { fills: number } }).day.fills;
  if (open) {
    const day = await until(async () => {
      const book = (await read(`trading/${account}/account`)) as { day: { fills: number; pnl: string | null; pct: string | null } };
      return book.day.fills === 1 ? book.day : null;
    });
    day === null
      ? fail("k7 the fill landed on the day", "day.fills 1", JSON.stringify((await read(`trading/${account}/account`)) as unknown))
      : pass("k7 the fill landed on the day", `${day.fills} fill, pnl ${day.pnl ?? "null"}`);
  } else {
    const intent = (bought.body as { intent_id?: string } | null)?.intent_id ?? "";
    const rests = await until(async () => (order((await read(`trading/${account}/orders/${intent}`)) as Record<string, unknown>).status === "working" ? true : null));
    is("k7 outside the regular session the sim rests the buy, working", true, rests ?? false);
    is("k7 and fills none", 0, await fills());
    // Withdrawn, so no later slice meets a buy the walk left working.
    is("k7 the resting buy cancels", 202, (await post(`trading/${account}/orders/${intent}/cancel`, {})).status);
  }
  // The trading panel's Positions tab lists the hand-bought row.
  await openTrading(page);
  await page.locator('[data-eid="trading"] .tp-tab[data-tab="positions"]').click();
  if (open) {
    // The row names its symbol bare and its quantity sits under the Quantity head, after the Account, Symbol and Side columns.
    const held = await until(async () => {
      const row = page.locator('[data-eid="trading"] tbody tr').filter({ hasText: symbol.replace(/^equity:/, "") }).first();
      const heads = (await page.locator('[data-eid="trading"] thead th').allTextContents()).map((t) => t.trim());
      return (await row.count()) === 1 ? ((await row.locator("td").nth(heads.indexOf("Quantity")).textContent()) ?? "").trim() : null;
    });
    is("k7 the trading panel lists the bought share", "1", held ?? "no row");
  }
  // The money row's PnL is the kernel's day: Realized and Unrealized as `trading/<acct>/account` reads them.
  const pnlOf = async (n: number) => ((await page.locator(`[data-eid="trading.money"] .tp-ro-i:nth-child(${n}) .tp-v`).textContent({ timeout: 1000 }).catch(() => null)) ?? "").replace(" USD", "").trim();
  for (const [n, key, word] of [[3, "realized", "Realized"], [4, "unrealized", "Unrealized"]] as const) {
    let want = "";
    const matched = await until(async () => {
      const day = ((await read(`trading/${account}/account`)) as { day: Record<string, string | null> }).day;
      want = cents(day[key] ?? null, true);
      return (await pnlOf(n)) === want ? true : null;
    }, 10_000);
    is(`k7 the panel's ${word} PnL is the kernel's day`, want, matched ? want : await pnlOf(n));
  }
  await shoot(page, "k7-book-day");

  // ── k8. the walk's lines are the neutral ink ──────────────────────────────
  const lines = async () => ((await read(`${chart}/objects`)) as { id: string; kind: string }[]).filter((o) => o.kind === "horizontal");
  // Walked alone, no step before posted one: posted here as step 4 posts it.
  if ((await lines()).length === 0)
    await post(`${chart}/add_annotation`, {
      pane_id: driven,
      primitive: { kind: "horizontal", payload: { anchor: { kind: "price_only", price: await visiblePrice(page) } } },
      style: { color: "#dad2c4", opacity: 1, width: "medium", line_style: "solid" },
      scope: { kind: "desk" },
    });
  const one = (await lines())[0]?.id ?? "";
  const body = (await read(`${chart}/objects/${one}`)) as { style?: { color?: number | string } };
  is("k8 the posted line decodes to the neutral ink", "#dad2c4", strokeOf(body.style, { hline: "", stroke: 1.5 }).color);

  // ── k9. a registered column draws as an indicator ─────────────────────────
  const coloursBefore = await colours(page);
  const loaded = await rowsOf(chart);
  const near = loaded.at(-1)!.c;
  const stamps = [loaded[0]!.t, loaded[Math.floor(loaded.length / 2)]!.t];
  is(
    "k9 the desk takes the csv",
    200,
    (
      await post(`desk/${desk}/write`, {
        file: "documents/walk-series.csv",
        // At the last close, inside the visible range: an overlay widens the price scale (off Scale price
        // chart only), so a column off the shown prices would squash the candles this step counts.
        body: `timestamp,high,known\n${stamps[0]},${near},${stamps[0]}\n${stamps[1]},${near},${stamps[1]}\n`,
      })
    ).status,
  );
  const registered = await post("data/register", {
    desk_id: desk,
    name: "walkseries",
    kind: "series",
    path: "documents/walk-series.csv",
    source: "the ui walk",
    available: { column: "known" },
  });
  is("k9 data/register takes the two rows", 200, registered.status);
  const seriesName = "walkseries.high";
  const added = await post(`desk/${desk}/series/add`, {
    pane_id: driven,
    dataset: "series:walkseries",
    column: "high",
  });
  is("k9 series/add binds the column", 200, added.status);

  const withSeries = await until(async () => {
    return (await valuesOf(chart)).indicators.find((one) => one.name === seriesName) ?? null;
  });
  withSeries === null
    ? fail("k9 the bars carry the bound series", `a series named ${seriesName}`, "none")
    : pass("k9 the bars carry the bound series", seriesName);
  is("k9 the last bar has a value", near, withSeries?.v.at(-1) ?? null);

  // A row a binding: the series' is titled by its dataset, the column its input (`Legend.tsx`).
  const dataset = "series:walkseries";
  const chip = tile(page).locator(`[data-eid="pane.legend.indicators"] .r[data-name="${dataset}"]`);
  const drawn = await until(async () => ((await chip.count()) === 1 ? true : null));
  is("k9 the legend draws its chip", true, drawn ?? false);
  is("k9 the chip names the column", "high", ((await chip.locator(".lg-in > span").first().textContent({ timeout: 1000 }).catch(() => null)) ?? "").trim());
  // A small pane hides the name and the value, so the swatch's only reading is
  // its tip. The value rides the crosshair, so the name is what is asserted.
  const titled = (await chip.getAttribute("data-tip", { timeout: 1000 }).catch(() => null)) ?? "";
  titled.startsWith(`${dataset} `)
    ? pass("k9 the chip's words are on its tip", titled)
    : fail("k9 the chip's words are on its tip", `${dataset} <value>`, titled || "no title");
  // The live canvas's own count wanders by a colour or two between two shots (one seed read 589 → 590, then 735 → 734);
  // a pane that lost its marks loses far more.
  const after = await colours(page);
  after >= coloursBefore * 0.95
    ? pass("k9 the pane did not lose colour", `${coloursBefore} → ${after}`)
    : fail("k9 the pane did not lose colour", `at least ${Math.ceil(coloursBefore * 0.95)}`, String(after));
  await shoot(page, "k9-series");
  await crisp(browser, "k9-series-2x", async (twice) => {
    const on = await paneShowing(twice, "AAPL");
    return tile(twice, on === null ? 1 : Number(on));
  });

  // ── pw1. a price watch on the keyless kernel: Yahoo answers keyless, so the ─
  // watch is taken against it and reads live, never refused. The levels sit a
  // hundredfold off the last close so no real quote crosses them; firing and
  // its note are `taji::watches`' tests (`above_and_below_fire_once`).
  const watched = ((await read(`${chart}/view`)) as { symbol: string }).symbol;
  const close = loaded.at(-1)!.c;
  const set = await post(`desk/${desk}/watches/add`, { symbol: watched, when: "above", price: close * 100 });
  is("pw1 the watch is taken", 200, set.status);
  const watchId = (set.body as { id: string }).id;
  type WatchRow = { fired: unknown; refused: string | null; source: string | null };
  const watchRow = (await read(`desk/${desk}/watches/${watchId}`)) as WatchRow;
  is("pw1 the watch is taken against Yahoo", "yahoo", watchRow.source);
  is("pw1 the watch reads no refusal", null, watchRow.refused);
  is("pw1 it never fired", null, watchRow.fired ?? null);
  const wrote = (await read(`desk/${desk}/notes?author=watch:${watchId}`)) as unknown[];
  is("pw1 it wrote no note", 0, wrote.length);

  const lower = { symbol: watched, when: "below", price: close / 100 };
  const below = await post(`desk/${desk}/watches/add`, lower);
  is("pw1 a second watch is taken", 200, below.status);
  const again = await post(`desk/${desk}/watches/add`, lower);
  is("pw1 the same level again is refused", 409, again.status);
  is("pw1 the kernel's word", "duplicate", (again.body as { error?: string } | null)?.error);

  const notes = await paneTo(page, "notes");
  const states = async () =>
    page
      .locator('[data-eid="notes.watch"]')
      .evaluateAll((rows) => rows.map((row) => row.getAttribute("data-state")).sort());
  const strip: string[] =
    (await until<string[]>(async () => {
      const seen = (await states()) as string[];
      return seen.length === 2 && seen.every((one) => one === "live") ? seen : null;
    })) ?? ((await states()) as string[]);
  is("pw1 the Notes strip draws both live", "live,live", strip.join(","));
  // A live row's `.at` is the spot, when a quote has come; a refusal's words never.
  const spots = await page.locator('[data-eid="notes.watch"] .at').allTextContents();
  is("pw1 a live row states no refusal", "", spots.filter((one) => !/^\d+\.\d\d$/.test(one.trim())).join(", "));
  const wide = await page.evaluate(() =>
    ['[data-kind="notes"] .pane-body', '[data-eid="notes"]']
      .map((sel) => document.querySelector(sel))
      .filter((el): el is HTMLElement => el !== null)
      .filter((el) => el.scrollWidth > el.clientWidth)
      .map((el) => `${el.className || "notes"} ${el.scrollWidth}>${el.clientWidth}`),
  );
  wide.length === 0
    ? pass("pw1 the Notes panel does not scroll sideways", "scrollWidth ≤ clientWidth")
    : fail("pw1 the Notes panel does not scroll sideways", "scrollWidth ≤ clientWidth", wide.join(", "));
  await shoot(page, "pw1-watch");
  await crisp(browser, "pw1-watch-2x", async (twice) => {
    await paneTo(twice, "notes");
    await twice.locator('[data-eid="notes.watch"]').first().waitFor();
    return twice.locator('[data-eid="pane"][data-kind="notes"]');
  });
  await post(`desk/${desk}/layout/close_pane`, { pane_id: notes });
  await page.close();
}

/** The corner menu reads the desk's import on every page; a desk no import began on answers 404 `no import`, as the wire says. */
const noImport = (url: string) => /\/read\/desk\/[^/]+\/import$/.test(url);
/**
 * The refusals a page asks for and handles. A pane's market reads: the chart's quotes, news and the rest
 * are `/get/<product>`, and a keyless kernel answers a product it does not serve
 * 501 `not_served`, a provider it does not hold 422; nothing else of them. A console line carries only the status;
 * the response's body is held to the words by `expected`.
 */
function expectedStatus(url: string, status: number): boolean {
  return url.includes("/get/") && (status === 501 || status === 422);
}
async function expected(answer: Response): Promise<boolean> {
  if (!expectedStatus(answer.url(), answer.status())) return false;
  // A page closed before its body was read leaves none: a market read is a GET, asked again on the wire for its words.
  const body = await answer.text().catch(async () => (await fetched(`GET ${answer.url()} after ${last}`, answer.url(), { headers }).then((again) => again.text()).catch(() => "")));
  return answer.status() === 422 || body.includes('"not_served"');
}
const statusIn = (said: string) => Number(/status of (\d+)/.exec(said)?.[1] ?? 0);

/** The page with its rows in hand: `data-caps` is the coverage read's; a provider row waits on the link forms and plugin rows too. */
const onConnections = (page: Page) =>
  page.waitForSelector('[data-eid="connections"][data-caps]:not([data-caps="0"]) :is([data-eid="cx.brokerages"] .cx-row, [data-eid="compare"], [data-eid^="prov.page."])', { timeout: 30_000 });

/** The window names no MCP tool: the user reads words, not the agent's verbs. */
async function noTools(step: string, one: Page) {
  const text = await one.evaluate(() => document.body.innerText);
  const hit = ["link_choose", "ui_open"].filter((tool) => text.includes(tool));
  hit.length === 0 ? pass(step, "no tool name in the window") : fail(step, "no tool name", hit.join(", "));
}

/** No capability cell drawn under the open link sheet: a matrix wider than the page scrolls sideways (`Wide`), so a cell is drawn up to its scroller's edge. */
async function clearOfSheet(step: string, page: Page) {
  await onConnections(page);
  await nap(400); // the page's re-fit, so the measure is the settled layout
  const sheet = (await page.locator('[data-eid="link.sheet"]').boundingBox())!;
  const right = await page.locator(".panel.on td[data-state], .bento .cx-row").evaluateAll((all) =>
    Math.max(...all.map((one) => Math.min(one.getBoundingClientRect().right, one.closest(".tbl")?.getBoundingClientRect().right ?? Infinity))),
  );
  right <= sheet.x
    ? pass(step, `cells end at ${Math.round(right)} ≤ ${Math.round(sheet.x)}`)
    : fail(step, `every cell's right ≤ ${Math.round(sheet.x)}`, String(Math.round(right)));
}

/**
 * slice connections — the page on the kernel's own `data/coverage` and `link`: the cards, a row's page and Back, then
 * Compare, and Settings from the Account menu. The model is imported so every expectation is derived from the same
 * wire reads the page drew, never from a word written here.
 */
async function sliceConnections(browser: Browser) {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const noise: string[] = [];
  // Chrome asks for /favicon.ico on every load and the wire answers 401: the
  // browser's own probe, on every page of this walk, and not the page's to fix.
  const ours = (url: string) => !url.endsWith("/favicon.ico") && !noImport(url);
  page.on("console", (said) => {
    if (ours(said.location().url) && !browserNoise(said.text())) noise.push(`console ${said.type()}: ${said.text()} @ ${said.location().url}`);
  });
  page.on("pageerror", (e) => noise.push(`pageerror: ${e.message}`));
  page.on("response", (answer) => {
    if (answer.status() >= 400 && ours(answer.url())) noise.push(`${answer.status()} ${answer.url()}`);
  });
  const eids = (selector: string, cut: RegExp) =>
    page.locator(selector).evaluateAll((all, cut) => all.map((one) => (one.getAttribute("data-eid") ?? "").replace(new RegExp(cut), "")), cut.source);

  // ── c1. the page is the showcase: the headline over the cards ─────────────
  await page.goto(`${await opening(false, "connections")}`, { waitUntil: "domcontentloaded" });
  await onConnections(page);
  is("c1 Connections is the page", true, await page.locator('[data-eid="connections"]').isVisible());
  is("c1 the headline", "Trade with your agent, everywhere you work", (await page.locator('[data-eid="page.title"]').textContent())?.trim());
  const cover = (await read("data/coverage")) as CoverageNode;
  const link = (await read("link")) as LinkNode;
  const all = caps(cover);
  const rows = providers(cover, link, ((await read("link/forms")) as FormsNode).forms, await pluginKinds());
  // Named, not read off the kernel: a keyless provider that stops reading as linked, or leaves the coverage, fails here.
  is("c1 the keyless providers the kernel lists as on", "edgar,cboe-daily,ssga,coinbase,kraken,bitstamp,yahoo", rows.filter((row) => !row.form && row.linked).map((row) => row.key).join(","));

  // ── c2. a row per provider that links: venues under Brokerages, data under Market data; no switch on any row ──
  is("c2 Brokerages: a row per venue with a link form", rows.filter((row) => row.kind === "venue" && row.form).map((row) => row.key).join(","), (await eids('[data-eid="cx.brokerages"] .cx-row', /^prov\./)).join(","));
  is("c2 Market data: a row per data provider with a link form", rows.filter((row) => row.kind === "data" && row.form).map((row) => row.key).join(","), (await eids('[data-eid="cx.data"] .cx-rows:not([data-eid="cx.data.free.list"]) > .cx-row', /^prov\./)).join(","));
  is("c2 no switch on any row", 0, await page.locator('[data-eid="connections"] [role="switch"]').count());
  await shoot(page, "connections");

  // ── c3. a row opens its provider's page in place of the cards; Back returns to the row ──
  const pick = rows.find((row) => row.form && !row.linked) ?? rows.find((row) => row.form)!;
  const open = page.locator(`[data-eid="prov.${pick.key}.open"]`);
  await open.click();
  const own = page.locator(`[data-eid="prov.page.${pick.key}"]`);
  is(`c3 ${pick.label}'s row opens its page`, true, (await until(async () => ((await own.isVisible()) ? true : null), 5_000)) ?? false);
  is("c3 the page stands in place of the cards", 0, await page.locator('[data-eid="cx.brokerages"]').count());
  is("c3 its heading takes focus", true, await own.locator("h2").evaluate((el) => el === document.activeElement));
  if (!pick.linked) {
    is(`c3 ${pick.label} reads Not linked`, "Not linked", (await own.locator('[data-eid="prov.page.status"]').textContent())?.trim());
    is(`c3 ${pick.label}'s page has its Link`, true, (await own.locator('[data-eid="prov.page.link"] button').count()) > 0);
  }
  // Linked, its Coverage sits behind the closed disclosure.
  if (pick.linked) await own.locator('[data-eid="prov.page.more.show"]').click();
  is(`c3 ${pick.label}'s page has its Coverage`, true, await own.locator('[data-eid="prov.page.classes"]').isVisible());
  await shoot(page, "connections-provider");
  await page.locator('[data-eid="prov.page.back"]').click();
  is("c3 Back returns to the cards", true, (await until(async () => ((await page.locator('[data-eid="cx.brokerages"]').isVisible()) ? true : null), 5_000)) ?? false);
  is("c3 focus is back on the row", true, await open.evaluate((el) => el === document.activeElement));

  // ── c4. Compare coverage: a tab per class; Data first, the title flips to Orders: a column per equity venue, a row per drawn facet ──
  await page.locator('[data-eid="prov.compare"]').click();
  await page.locator('[data-eid="compare"]').waitFor();
  is("c4 a tab per class", CLASSES.map((c) => c.id).join(","), (
    await page.locator('[data-eid="compare"] [data-eid="tabs"] [role="tab"]').evaluateAll((all) => all.map((one) => one.getAttribute("data-tab")))
  ).join(","));
  await page.locator('[data-eid="view.flip"]').click();
  await page.locator('[data-eid="cap.equity.grid"]').waitFor();
  const venues = venuesOf(cover, rows, "equity");
  is("c4 a column per equity venue", venues.map((row) => row.key).join(","), (
    await page.locator('[data-eid="cap.equity.grid"] thead th.c').evaluateAll((all) => all.map((one) => (one.getAttribute("data-eid") ?? "").replace("head.", "")))
  ).join(","));
  is("c4 a row per drawn facet", all.filter((cap) => cap.cls === "equity" && drawn(cap, venues)).length, await page.locator('[data-eid="cap.equity.grid"] tr.row').count());

  // ── c5. ArrowRight selects Options and its panel shows ────────────────────
  const tabOf = (key: string) => page.locator(`[data-eid="tab.${key}"]`);
  await tabOf("equity").focus();
  await tabOf("equity").press("ArrowRight");
  is("c5 ArrowRight selects Options", "true", await tabOf("option").getAttribute("aria-selected"));
  is("c5 the Options panel shows", true, (await page.locator('[data-eid="cap.option"]').getAttribute("class"))?.split(" ").includes("on") ?? false);
  await tabOf("equity").click();

  // ── c6. a ring cell opens its provider's link sheet ───────────────────────
  const sheet = page.locator('[data-eid="link.sheet"]');
  const ring = page.locator('[data-eid="cap.equity"] td[data-state="offered"] button').first();
  if ((await ring.count()) === 0) {
    fail("c6 a ring cell", "one", "none");
  } else {
    const key = ((await ring.locator("..").getAttribute("data-eid")) ?? "").split(".").at(-1)!;
    const form = rows.find((row) => row.key === key)?.form;
    await ring.click();
    const opened = await until(async () => ((await sheet.getAttribute("data-form").catch(() => null)) === form ? true : null), 10_000);
    is(`c6 the ring opens ${form}`, true, opened ?? false);
    await clearOfSheet("c6 no cell under the sheet", page);
    await page.keyboard.press("Escape");
    is("c6 Escape closes the sheet", true, (await until(async () => ((await sheet.count()) === 0 ? true : null), 5_000)) ?? false);
  }

  // ── c7. the lens and the equity data sheet ────────────────────────────────
  await page.locator('[data-eid="view.flip"]').click();
  is("c7 Data shows the data sheet alone", "1,0", `${await page.locator('[data-eid="data.equity.grid"]').count()},${await page.locator('[data-eid="cap.equity.grid"]').count()}`);
  await page.locator('[data-eid="connections.equity.data.node"]').click();
  const calls = await page.locator('[data-eid="data.agent.read"] .cl').allTextContents();
  is("c7 the lens prints read read/data/coverage/equity", true, calls.includes("read read/data/coverage/equity"));
  const sheet7 = dataSheet(cover.data, (await read("data/coverage/equity")) as Coverage, ((await read("data/freshness")) as { rows: FreshRow[] }).rows, "equity", rows.map((one) => one.key), null);
  is("c7 a data column per equity provider", sheet7.providers.join(","), (
    await page.locator('[data-eid="data.equity.grid"] thead th.c').evaluateAll((all) => all.map((one) => (one.getAttribute("data-eid") ?? "").replace("head.", "")))
  ).join(","));
  await shoot(page, "connections-agent");
  await page.locator('[data-eid="compare.back"]').click();
  is("c7 Back returns to the cards, focus on Compare coverage", true, (await until(async () => ((await page.locator('[data-eid="prov.compare"]').evaluate((el) => el === document.activeElement).catch(() => false)) ? true : null), 5_000)) ?? false);

  // ── c8. the Account menu's Settings opens Settings ────────────────────────
  await page.locator('[data-eid="side.account"]').click();
  await page.locator('[data-eid="side.account.settings"]').click();
  is("c8 Settings opens from the Account menu", true, (await until(async () => ((await page.locator('[data-eid="settings"]').isVisible()) ? true : null), 5_000)) ?? false);
  is("c8 its title", "Settings", (await page.locator('[data-eid="settings"] [data-eid="page.title"]').textContent())?.trim());

  noise.length === 0
    ? pass("c9 the page is quiet", "no console message, no page error, no 4xx")
    : fail("c9 the page is quiet", "nothing", noise.join(" | "));
  await page.close();
}

/** The backup password the sheet makes (`ui/src/sheet/vault.ts` `generatePassword`): four groups of five over `[A-Z2-9]` minus `I O`. */
const GROUPS = /^([A-HJ-NP-Z2-9]{5}-){3}[A-HJ-NP-Z2-9]{5}$/;

/**
 * `act` on `one`, then `one`'s `link/vault/<verb>` answer it causes: each is an argon2 derive, as slow as the build and
 * the host's load make it, so it is awaited rather than raced against a cap (60 s only a hang guard).
 */
async function derived<T>(one: Page, verb: string, act: () => Promise<T>): Promise<T> {
  const answered = one.waitForResponse((r) => r.url().endsWith(`/verb/link/vault/${verb}`), { timeout: 60_000 });
  const done = await act();
  await answered;
  return done;
}

/**
 * The seal by the backup password alone, from the vault's seal step: the password shown once, its shape, its copy line and
 * Copy, then "I saved it", which seals. Where a device would ask, nobody is here to answer its prompt, so the first post
 * answers `device_unavailable`, said over the password still shown, and "I saved it" again posts `device: false`. Returns
 * the password.
 */
async function sealBare(one: Page, tag: string): Promise<string> {
  await one.locator('[data-eid="link.sheet.submit"]').click();
  const at = (part: string) => one.locator(`[data-eid="link.sheet.saved.${part}"]`);
  await at("password").waitFor({ timeout: 30_000 });
  const password = ((await at("password").textContent()) ?? "").trim();
  GROUPS.test(password)
    ? pass(`${tag} the seal shows four groups of five`, "matches")
    : fail(`${tag} the seal shows four groups of five`, "XXXXX-XXXXX-XXXXX-XXXXX", password);
  is(`${tag} it says it shows once`, 1, await one.getByText(/^Shown once\. It opens your vault /).count());
  is(`${tag} nothing is sealed while it shows`, "unsealed", ((await read("link")) as { vault: { state: string } }).vault.state);
  await one.context().grantPermissions(["clipboard-write"]);
  await at("copy").click();
  const copied = await until(async () => (((await at("copy").textContent()) ?? "").trim() === "Copied" ? true : null), 5_000);
  is(`${tag} Copy reads Copied`, true, copied ?? false);
  if (await device()) {
    const refusal = JSON.stringify({ error: "device_unavailable", reason: "device unavailable" });
    await one.route("**/verb/link/vault/mint", (route) => route.fulfill({ status: 409, contentType: "application/json", body: refusal }), { times: 1 });
    await at("saved").click();
    const bare = await until(async () => (((await at("said").textContent()) ?? "").includes("isn't available now") ? true : null), 5_000);
    is(`${tag} a device that cannot ask says so over the same password`, true, (bare ?? false) && ((await at("password").textContent()) ?? "").trim() === password);
  }
  return derived(one, "mint", async () => {
    await at("saved").click();
    return password;
  });
}

/**
 * slice link — the link sheet on the keyless kernel. The window's page draws the empty pane the sheet's view sits over
 * (in a browser, its note); the sheet is its own page here, on a nonce bought with the Local token as Taji's window
 * buys its view's: the providers and their counts, the vault sealed, locked and unlocked in the sheet, a bogus Alpaca
 * pair refused, and the doors from the Book. Nothing here clicks Robinhood's Connect or posts a real key.
 */
async function sliceLink(browser: Browser) {
  const noise: string[] = [];
  // The wrong password and the stubbed device refusal (`sealBare`) are the walk's own acts, their answers the ones asked for.
  // The desk view's panes are the chart's own traffic, measured in its slices.
  const ours = (url: string) =>
    !url.endsWith("/favicon.ico") &&
    !noImport(url) &&
    !url.endsWith("/verb/link/vault/unlock") &&
    !url.endsWith("/verb/link/vault/mint") &&
    !url.includes("/chart/");
  const heard = (one: Page) => {
    one.on("console", (said) => {
      const at = said.location().url;
      // The sheet's own page closes itself on its last act through Taji's window (`done`); a tab the walk opened refuses
      // the `window.close()` it falls back to here, and says so.
      const tabClose = one.url().includes("/app/sheet/") && said.text().startsWith("Scripts may close only the windows that were opened by them");
      if (ours(at) && !tabClose && !browserNoise(said.text()) && !expectedStatus(at, statusIn(said.text()))) noise.push(`console ${said.type()}: ${said.text()} @ ${at}`);
    });
    one.on("pageerror", (e) => noise.push(`pageerror: ${e.message}`));
    one.on("response", async (answer) => {
      if (answer.status() >= 400 && ours(answer.url()) && !(await expected(answer))) noise.push(`${answer.status()} ${answer.url()}`);
    });
    return one;
  };
  const page = async (url: string) => {
    const one = heard(await browser.newPage({ viewport: { width: 1440, height: 900 } }));
    await one.goto(url, { waitUntil: "domcontentloaded" });
    await one.waitForSelector('[data-eid="toolbar"]', { timeout: 30_000 });
    return one;
  };
  /** The sheet's own page on `form`, as Taji's window loads its view. */
  const sheet = async (form: string, again = false) => {
    const bought = await post("ui/sheet", {});
    const one = heard(await browser.newPage({ viewport: { width: 1440, height: 900 } }));
    await one.goto(`${(bought.body as { url: string }).url}&form=${form}${again ? "&again=1" : ""}`, { waitUntil: "domcontentloaded" });
    await one.waitForSelector(`[data-eid="link.sheet"][data-form="${form}"]`, { timeout: 30_000 });
    return one;
  };
  const sheetOf = (one: Page) => one.locator('[data-eid="link.sheet"]');
  const vault = async () => ((await read("link")) as { vault: { state: string } }).vault.state;
  const cover = (await read("data/coverage")) as CoverageNode;

  // ── l0. a fresh state: a row per provider the window links, under Brokerages and Market data; a row's Link, the door ──
  const first = await page(`${await opening(false, "connections")}`);
  await onConnections(first);
  is("l0 no sheet on an unsealed vault", 0, await sheetOf(first).count());
  is("l0 the vault is unsealed", "unsealed", await vault());
  const start = providers(cover, (await read("link")) as LinkNode, ((await read("link/forms")) as FormsNode).forms, await pluginKinds());
  for (const [card, kind] of [["cx.brokerages", "venue"], ["cx.data", "data"]] as const) {
    const want = start.filter((row) => row.form && row.kind === kind);
    const listed = first.locator(`[data-eid="${card}"] .cx-rows:not([data-eid="cx.data.free.list"]) > .cx-row`);
    is(`l0 ${card}: a row per provider the window links`, want.map((row) => `prov.${row.key}`).join(","), (await listed.evaluateAll((all) => all.map((one) => one.getAttribute("data-eid")))).join(","));
    is(`l0 ${card}: each row named`, want.map((row) => row.label).join(","), (await listed.locator(".cx-name").allTextContents()).join(","));
    is(`l0 ${card}: nothing linked, each row's act is Link`, want.length, await listed.locator('[data-eid$=".link"]').count());
  }
  // ── l11. the first run reads the mock's words, and nothing is covered yet ──
  is("l11 the headline", "Trade with your agent, everywhere you work", (await first.locator('[data-eid="page.title"]').textContent())?.trim());
  await noTools("l8 the page names no tool", first);
  await shoot(first, "link-first");

  await first.locator('[data-eid="prov.alpaca.link"]').click();
  const sealing = await until(async () =>
    (await sheetOf(first).getAttribute("data-form").catch(() => null)) === "alpaca-paper" ? true : null,
  );
  is("l0 Alpaca's Link opens the pane on alpaca-paper", true, sealing ?? false);
  is("l0 a browser draws the pane's note, no form", "Link in Taji's window", ((await first.locator('[data-eid="link.sheet"] h2').textContent().catch(() => null)) ?? "").trim());
  is("l0 the page holds no key field", 0, await first.locator('[data-eid="link.sheet.key"]').count());
  const sealer = await device();
  await clearOfSheet("l7 no cell under the sheet on the first run", first);
  const seal = await sheet("alpaca-paper");
  // The flow stands on its vault step while the vault is unsealed (`at`), so the sheet opens there, past the brief.
  is("l0 an unsealed vault opens the flow on its vault step, not the brief", "mint", await sheetOf(seal).getAttribute("data-step"));
  is("l0 the seal step comes first", sealer ? `Seal with ${sealer}` : "Seal vault", ((await seal.locator('[data-eid="link.sheet.submit"]').textContent()) ?? "").trim());
  is("l0 the seal step has no password field", 0, await seal.locator('[data-eid="link.sheet.password"]').count());
  is("l0 the seal step names the machine the vault lives on", true, /this (Mac|PC|computer)/.test(await sheetOf(seal).innerText()));
  // The key's fields come on a later step: none is drawn until the vault is sealed.
  is("l0 no key field while the vault step stands", 0, await seal.locator('[data-eid="link.sheet.key"]').count());
  await shoot(seal, "link-seal");
  // ── l9. no password to type or generate at seal ───────────────────────────
  is("l9 the seal has no Show", 0, await seal.getByRole("button", { name: /^Show\b/ }).count());
  is("l9 the seal has no Generate", 0, await seal.getByRole("button", { name: /^Generate\b/ }).count());
  await seal.close();
  await first.locator('[data-eid="link.sheet.close"]').click();
  const shut = await until(async () => ((await sheetOf(first).count()) === 0 ? true : null), 5_000);
  is("l0 the close box closes the pane", true, shut ?? false);
  await first.close();

  // ── l1. a page opened on the vault form ───────────────────────────────────
  const asking = await page(`${await opening(false)}&form=vault`);
  await asking.waitForSelector('[data-eid="link.sheet"][data-form="vault"]', { timeout: 20_000 });
  is("l1 the pane opens on the vault", true, await sheetOf(asking).isVisible());
  // Connections is a lazy chunk the sheet's commit starts fetching, so it lands a load after the sheet.
  const behind = await until(async () => ((await asking.locator('[data-eid="connections"]').isVisible()) ? true : null));
  is("l1 Connections is behind it", true, behind ?? false);
  await asking.close();
  const minting = await sheet("vault");
  is("l1 the sheet opens on the vault", true, await sheetOf(minting).isVisible());
  await shoot(minting, "link-vault");

  // ── l2. mint ──────────────────────────────────────────────────────────────
  const backup = await sealBare(minting, "l2");
  is("l2 the vault reads unlocked", "unlocked", await vault());
  await minting.close();

  // ── l3. locked on relaunch: the page opens the pane on the vault, the sheet on its unlock ──
  is("l3 link/vault/lock", 200, (await post("link/vault/lock", {})).status);
  const relaunched = await page(await opening(false));
  const asked = await until(async () => ((await relaunched.locator('[data-eid="link.sheet"][data-form="vault"]').count()) === 1 ? true : null));
  is("l3 the page opens the pane itself on the vault", true, asked ?? false);
  await relaunched.close();
  const locked = await sheet("vault");
  is("l3 the sheet opens on unlock", "unlock", await sheetOf(locked).getAttribute("data-step"));
  is("l9 the unlock field has no Show", 0, await locked.getByRole("button", { name: /^Show\b/ }).count());
  await locked.locator('[data-eid="link.sheet.password"]').fill("not-the-pass");
  await derived(locked, "unlock", () => locked.locator('[data-eid="link.sheet.submit"]').click());
  const refused = await until(async () => ((await sheetOf(locked).getAttribute("data-state")) === "refused" ? true : null));
  is("l3 a wrong password is refused", true, refused ?? false);
  const said = ((await locked.locator('[data-eid="link.sheet.error"]').textContent()) ?? "").trim();
  said !== "" ? pass("l3 the refusal is printed", said) : fail("l3 the refusal is printed", "words", "nothing");
  await shoot(locked, "link-unlock-refused");
  // The sheet's unlock offers the same way out; arming it is all this slice does.
  await locked.locator('[data-eid="link.sheet.wipe"]').click();
  is("l3 the sheet's wipe arms in place", 1, await locked.locator('[data-eid="link.sheet.wipe.confirm"]').count());
  await locked.keyboard.press("Escape");
  is("l3 Esc disarms it", 1, await locked.locator('[data-eid="link.sheet.wipe"]').count());
  is("l3 and leaves the sheet open", 1, await sheetOf(locked).count());
  await locked.locator('[data-eid="link.sheet.password"]').fill(backup);
  await derived(locked, "unlock", () => locked.locator('[data-eid="link.sheet.submit"]').click());
  const opened = await until(async () => ((await sheetOf(locked).getAttribute("data-state")) === "done" ? true : null));
  is("l3 the right password unlocks", true, opened ?? false);
  is("l3 the vault reads unlocked", "unlocked", await vault());
  await locked.close();

  // ── l13. the vault's settings: its row in Settings, its page, lock and unlock ──
  const stateOf = async (one: Page) => ((await one.locator('[data-eid="vault.page.state"]').textContent().catch(() => null)) ?? "").trim();
  const card = await page(`${await opening(false, "settings")}`);
  await card.waitForSelector('[data-eid="vault.row"]', { timeout: 30_000 });
  is("l13 Settings shows the Vault row", true, await card.locator('[data-eid="vault.row"]').isVisible());
  await card.locator('[data-eid="vault.settings"]').click();
  const settled = await until(async () => ((await card.locator('[data-eid="vault.page"]').count()) === 1 ? true : null), 10_000);
  is("l13 Manage opens the vault page", true, settled ?? false);
  await card.locator('[data-eid="vault.page.lock"]').click();
  const lockedNow = await until(async () => ((await stateOf(card)) === "Locked" ? true : null), 10_000);
  is("l13 Lock now: the page reads Locked", true, lockedNow ?? false);
  is("l13 the vault reads locked", "locked", await vault());
  is("l13 the page offers Unlock", 1, await card.locator('[data-eid="vault.page.unlock"]').count());
  await shoot(card, "vault-page-locked");
  await card.locator('[data-eid="vault.page.unlock"]').click();
  await card.waitForSelector('[data-eid="link.sheet"][data-form="vault"]', { timeout: 10_000 });
  const again = await sheet("vault", true);
  is("l13 the sheet asked again opens on unlock", "unlock", await sheetOf(again).getAttribute("data-step"));
  await again.locator('[data-eid="link.sheet.password"]').fill(backup);
  await derived(again, "unlock", () => again.locator('[data-eid="link.sheet.submit"]').click());
  const unlockedNow = await until(async () => ((await stateOf(card)).startsWith("Unlocked") ? true : null), 10_000);
  is("l13 the walk's password: the page reads Unlocked", true, unlockedNow ?? false);
  is("l13 the vault reads unlocked", "unlocked", await vault());
  await shoot(card, "vault-page-unlocked");
  await again.close();
  await card.close();
  const byUrl = await page(`${await opening(false, "settings")}&vault=1`);
  const opensOn = await until(async () => ((await byUrl.locator('[data-eid="vault.page"]').count()) === 1 ? true : null), 10_000);
  is("l13 ?vault=1 opens the vault page", true, opensOn ?? false);
  await byUrl.locator('[data-eid="vault.page.back"]').click();
  await until(async () => ((await byUrl.locator('[data-eid="vault.page"]').count()) === 0 ? true : null), 5_000);
  await byUrl.close();

  // ── l5. Robinhood: Continue stands on the flow's first step (no bare Connect, as sheet.render.test.tsx); Escape closes the page's pane ──
  const hood = await sheet("robinhood-agentic");
  await hood.locator('[data-eid="link.sheet.brief.go"]').click();
  const hoodSteps = ((await read("flows")) as FlowsNode)["robinhood-agentic"]?.steps ?? [];
  const fold = hood.locator('[data-eid="link.steps.fold"]');
  const folded = await until(async () => ((await fold.count()) === 1 ? ((await fold.textContent()) ?? "").trim() : null), 10_000);
  is("l5 Continue opens the flow on its first step", `Step 1 of ${hoodSteps.length}`, folded ?? "no steps");
  await fold.click();
  const railFirst = hood.locator(".ls-rail-list .ls-rail-step").first();
  is("l5 the rail opens on the flow's first step", `link.steps.${hoodSteps[0]?.id}`, (await railFirst.getAttribute("data-eid").catch(() => null)) ?? "none");
  is("l5 named as the flow names it", true, ((await railFirst.locator(".ls-rail-step-label").textContent()) ?? "").startsWith(hoodSteps[0]?.title ?? "\0"));
  is("l5 no bare Connect on the sheet", 0, await hood.locator('[data-eid="link.sheet.connect"]').count());
  await shoot(hood, "link-robinhood");
  await hood.close();
  const hoodPage = await page(`${await opening(false)}&form=robinhood-agentic`);
  await hoodPage.waitForSelector('[data-eid="link.sheet"][data-form="robinhood-agentic"]', { timeout: 20_000 });
  await hoodPage.keyboard.press("Escape");
  const escaped = await until(async () => ((await sheetOf(hoodPage).count()) === 0 ? true : null), 5_000);
  is("l5 Escape closes the pane", true, escaped ?? false);
  await hoodPage.close();

  // ── l6. Databento: the key field, not submitted ───────────────────────────
  const bento = await sheet("databento");
  await bento.locator('[data-eid="link.sheet.brief.go"]').click();
  await nextTo(bento, 4);
  is("l6 the Databento key field", 1, await bento.locator('[data-eid="link.sheet.key"]').count());
  is("l6 no secret field", 0, await bento.locator('[data-eid="link.sheet.secret"]').count());
  await noTools("l8 the sheet names no tool", bento);
  await shoot(bento, "link-databento");
  await bento.close();
  // ── l7. the pane leaves the page readable ────────────────────────────────
  const data = await page(`${await opening(false)}&form=databento`);
  await data.waitForSelector('[data-eid="link.sheet"][data-form="databento"]', { timeout: 20_000 });
  await onConnections(data);
  const sheetBox = (await sheetOf(data).boundingBox())!;
  const topBox = (await data.locator('[data-eid="toolbar"]').boundingBox())!;
  is("l7 the pane is 420 wide", 420, Math.round(sheetBox.width));
  sheetBox.y >= topBox.y + topBox.height
    ? pass("l7 the pane sits under the toolbar", `${sheetBox.y} ≥ ${topBox.y + topBox.height}`)
    : fail("l7 the pane sits under the toolbar", `top ≥ ${topBox.y + topBox.height}`, String(sheetBox.y));
  await clearOfSheet("l7 no cell under the sheet", data);
  await data.close();

  // ── l10. the desk view's door to a venue while none is linked: the trading panel's account menu ──
  // The trading panel holds no link button of its own: its
  // account menu's Connections… opens the page, whose Brokerages card holds each broker's Link.
  const deskView = await page(await opening(false));
  await deskView.waitForSelector("canvas[data-backend]", { timeout: 30_000 });
  await openTrading(deskView);
  await noTools("l8 the desk view names no tool", deskView);
  await deskView.locator('[data-eid="trading.acts"]').click();
  await deskView.locator('[data-eid="trading.acts.menu"]').getByRole("menuitem", { name: "Connections…" }).click();
  const door = deskView.locator('[data-eid="prov.alpaca.link"]');
  const shown = await until(async () => ((await door.isVisible()) ? true : null), 10_000);
  is("l10 the trading panel's Connections… shows Alpaca's Link", true, shown ?? false);
  await door.click();
  const fromBook = await until(async () =>
    (await sheetOf(deskView).getAttribute("data-form").catch(() => null)) === "alpaca-paper" ? true : null,
  );
  is("l10 the door opens the pane on alpaca-paper", true, fromBook ?? false);
  await shoot(deskView, "link-book");
  await deskView.close();

  // ── l12. the slice said nothing on the console ────────────────────────────
  noise.length === 0
    ? pass("l12 the link slice is quiet", "no console message, no page error, no 4xx")
    : fail("l12 the link slice is quiet", "nothing", noise.join(" | "));
}

/**
 * Connections scrolls down, never sideways: at each size its cards hold their
 * buttons and words, and on each class tab of Compare coverage no column head
 * clips or meets another, and neither the page, `.connections-main` nor the
 * tabs overflow across.
 */
async function pageFits(one: Page, where: string) {
  // The page opens on its cards: they fit first; Market data's Compare coverage then opens the matrix for the rest.
  await one.locator('[data-eid="cx.brokerages"]').waitFor({ timeout: 10_000 });
  for (const [width, height] of [[1440, 900], [1280, 832], [960, 640]] as const) {
    await one.setViewportSize({ width, height });
    await nap(300);
    const seen = await one.evaluate(() => {
      const across = (el: Element) => el.scrollWidth - el.clientWidth;
      const cards = [...document.querySelectorAll<HTMLElement>(".connections section.show")];
      return {
        over: Math.max(across(document.scrollingElement!), across(document.querySelector(".connections-main")!)),
        // A card's buttons inside its box, its words uncut. The glass layers' own backdrop and button panes bleed past
        // their box by design (scrollWidth on the card, its actions and its content), so the words are measured on the
        // text leaves, not on the boxes around them; a row's sub line ellipsizes by design, and the picture is a picture.
        spill: cards
          .filter((card) => {
            const box = card.getBoundingClientRect();
            const leaves = [...card.querySelectorAll<HTMLElement>(".show-main *")].filter((el) => el.children.length === 0 && !el.closest(".cx-sub"));
            const cut = leaves.some((el) => (el.textContent ?? "").trim() !== "" && across(el) > 0);
            return cut || [...card.querySelectorAll(".show-main button")].some((b) => b.getBoundingClientRect().right > box.right + 0.5);
          })
          .map((card) => card.dataset.eid)
          .join(", "),
      };
    });
    const at = `fit: the ${where} page's cards at ${width}×${height}`;
    is(`${at} — nothing overflows across`, true, seen.over <= 0 || `${seen.over} px over`);
    is(`${at} — every card holds its buttons and words`, "", seen.spill);
    await shoot(one, `fit-${where}-cards-${width}`);
  }
  await one.setViewportSize({ width: 1440, height: 900 });
  await one.locator('[data-eid="prov.compare"]').click();
  await one.locator('[data-eid="tab.equity"]').waitFor({ timeout: 10_000 });
  for (const [width, height] of [[1440, 900], [1280, 832], [960, 640]] as const) {
    await one.setViewportSize({ width, height });
    for (const tab of CLASSES.filter((c) => c.id !== "index").map((c) => c.id)) {
      await one.locator(`[data-eid="tab.${tab}"]`).click();
      await nap(400);
      const seen = await one.evaluate((key) => {
        const across = (el: Element) => el.scrollWidth - el.clientWidth;
        const heads = [...document.querySelectorAll<HTMLElement>(`[data-cls="${key}"] th`)];
        // The narrowest air between two neighbouring heads' text, in one head row.
        const air = [...document.querySelectorAll(`[data-cls="${key}"] tr`)].flatMap((tr) => {
          const boxes = [...tr.querySelectorAll("th")].map((th) => {
            const range = document.createRange();
            range.selectNodeContents(th);
            return range.getBoundingClientRect();
          });
          return boxes.slice(1).map((box, i) => box.left - boxes[i]!.right);
        });
        // The tab strip is glass whose layers bleed past its box by design (scrollWidth), so its fit is each tab's right edge.
        const strip = document.querySelector(".connections .tabs")!.getBoundingClientRect().right;
        const tabsOver = Math.max(0, ...[...document.querySelectorAll('.connections [data-eid^="tab."]')].map((tab) => Math.ceil(tab.getBoundingClientRect().right - strip)));
        return {
          clipped: heads.filter((th) => across(th) > 0).map((th) => th.textContent).join(", "),
          over: Math.max(across(document.scrollingElement!), across(document.querySelector(".connections-main")!), tabsOver),
          air: Math.min(...air),
        };
      }, tab);
      const at = `fit: the ${where} page's ${tab} at ${width}×${height}`;
      is(`${at} — no column head clips`, "", seen.clipped);
      is(`${at} — nothing overflows across`, true, seen.over <= 0 || `${seen.over} px over`);
      seen.air >= 8
        ? pass(`${at} — the column heads keep 8 px apart`, `${seen.air.toFixed(1)} px`)
        : fail(`${at} — the column heads keep 8 px apart`, "≥ 8 px", `${seen.air.toFixed(1)} px`);
      await shoot(one, `fit-${where}-${tab}-${width}`);
    }
  }
  await one.locator('[data-eid="tab.equity"]').click();
  await one.setViewportSize({ width: 1440, height: 900 });
  await nap(300);
}

/**
 * `WALK_ONLY=echo`: twenty rounds of `add_annotation` (a horizontal line) timed from the driver's
 * `Date.now()` to the `MutationObserver` stamp on `data-hlines`, each line deleted before the next.
 */
async function sliceEcho(browser: Browser) {
  const ROUNDS = 20;
  const P95_MS = 50;
  const MAX_MS = 100;
  const page = await browser.newPage({ viewport: { width: 1280, height: 760 } });
  await ready(page, await opening(false));
  const basePrice = await visiblePrice(page);
  let waiter: ((seen: { at: number; hlines: number }) => void) | null = null;
  await page.exposeFunction("__echoMutation", (at: number, hlines: number) => {
    waiter?.({ at, hlines });
  });
  await page.evaluate(() => {
    const canvas = document.querySelector('[data-eid="pane"][data-pane-id="1"] canvas[data-hlines]');
    if (!canvas) throw new Error("echo: no canvas[data-hlines] on pane 1");
    new MutationObserver(() => {
      const at = Date.now();
      const hlines = Number(canvas.getAttribute("data-hlines") ?? "0");
      (window as unknown as { __echoMutation(at: number, hlines: number): void }).__echoMutation(at, hlines);
    }).observe(canvas, { attributes: true, attributeFilter: ["data-hlines"] });
  });
  const waitHlines = (want: number, step: string) =>
    within(
      new Promise<number>((resolve) => {
        waiter = ({ at, hlines }) => {
          if (hlines === want) {
            waiter = null;
            resolve(at);
          }
        };
      }),
      5_000,
      step,
    );

  const samples: number[] = [];
  for (let i = 0; i < ROUNDS; i++) {
    const before = await num(page, "data-hlines");
    const mutated = waitHlines(before + 1, `echo round ${i + 1} data-hlines=${before + 1}`);
    const t0 = Date.now();
    const added = await post(`${chart}/add_annotation`, {
      pane_id: driven,
      primitive: { kind: "horizontal", payload: { anchor: { kind: "price_only", price: Number((basePrice + i * 0.01).toFixed(2)) } } },
      style: { color: "#dad2c4", opacity: 1, width: "medium", line_style: "solid" },
      scope: { kind: "desk" },
    });
    if (added.status !== 200) {
      mutated.catch(() => {});
      waiter = null;
      fail(`echo round ${i + 1} add_annotation`, "200", `${added.status} ${JSON.stringify(added.body)}`);
      break;
    }
    const t1 = await mutated;
    samples.push(t1 - t0);
    const id = (added.body as { node?: string } | null)?.node?.split("/").pop();
    if (!id) {
      fail(`echo round ${i + 1} object id`, "node path ending in id", JSON.stringify(added.body));
      break;
    }
    const cleared = waitHlines(before, `echo round ${i + 1} delete data-hlines=${before}`);
    const removed = await post(`${chart}/delete_object`, { id });
    if (removed.status !== 200) {
      cleared.catch(() => {});
      waiter = null;
      fail(`echo round ${i + 1} delete_object`, "200", `${removed.status} ${JSON.stringify(removed.body)}`);
      break;
    }
    await cleared;
  }

  await page.close();
  if (samples.length !== ROUNDS) {
    fail("echo completed all rounds", String(ROUNDS), String(samples.length));
    return;
  }
  const sorted = [...samples].sort((a, b) => a - b);
  const pct = (p: number) => sorted[Math.min(sorted.length - 1, Math.ceil((sorted.length * p) / 100) - 1)] ?? NaN;
  const p50 = pct(50);
  const p95 = pct(95);
  const max = sorted.at(-1) ?? NaN;
  console.log(`NOTE echo ${ROUNDS} rounds (ms): p50=${p50} p95=${p95} max=${max} [${samples.join(", ")}]`);
  p95 <= P95_MS && max <= MAX_MS
    ? pass("echo add_annotation → data-hlines", `p50=${p50} ms p95=${p95} ms ≤ ${P95_MS} ms max=${max} ms ≤ ${MAX_MS} ms`)
    : fail("echo add_annotation → data-hlines", `p95 ≤ ${P95_MS} ms and max ≤ ${MAX_MS} ms`, `p50=${p50} ms p95=${p95} ms max=${max} ms`);
}

/** `WALK_ONLY=fits`: Connections fitted on `?view=connections` and through the left bar's account menu. */
async function sliceFits(browser: Browser) {
  const state = ((await read("link")) as { vault: { state: string } }).vault.state;
  if (state === "unsealed") is("fits: link/vault/mint", 200, (await post("link/vault/mint", {})).status);
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  await page.goto(`${await opening(false, "connections")}`, { waitUntil: "domcontentloaded" });
  await onConnections(page);
  await pageFits(page, "view-connections");
  await page.goto(await opening(false), { waitUntil: "domcontentloaded" });
  await page.locator('[data-eid="side.account"]').click();
  await page.locator('[data-eid="side.account.connections"]').click();
  await onConnections(page);
  await pageFits(page, "account-connections");
  await page.close();
}

/**
 * slice first — a first run's window on a forgotten vault: the welcome and its
 * Get started, the steps with no shell, Agents' Not now, the Accounts step fitting
 * the window, the seal at TradeStation's Link and its sign-in, the provider toggle,
 * Plugins' Open my desk, Connections without an Agents entry, the update line, and
 * the unlock. The page here is a browser tab, which draws the hero; the locked welcome
 * and the link forms are each the sheet's own page on a bought nonce, as Taji's
 * window loads its view.
 */
async function sliceFirst(browser: Browser) {
  const noise: string[] = [];
  // The wrong password is the walk's own act, and its 409 is the answer asked for, as are `sealBare`'s stubbed device
  // refusal, w7's stubbed TradeStation refusal and l4's bogus pair. w10's desk view mounts panes, whose chart traffic is
  // measured in their own slices.
  const ours = (url: string) =>
    !url.endsWith("/favicon.ico") &&
    !noImport(url) &&
    !url.endsWith("/verb/link/vault/unlock") &&
    !url.endsWith("/verb/link/vault/mint") &&
    !url.endsWith("/verb/link/venue/oauth") &&
    !url.endsWith("/verb/link/venue/link") &&
    !url.includes("/chart/");
  const heard = (one: Page) => {
    one.on("console", (said) => {
      const at = said.location().url;
      if (ours(at) && !browserNoise(said.text()) && !expectedStatus(at, statusIn(said.text()))) noise.push(`console ${said.type()}: ${said.text()} @ ${at}`);
    });
    one.on("pageerror", (e) => noise.push(`pageerror: ${e.message}`));
    one.on("response", async (answer) => {
      if (answer.status() >= 400 && ours(answer.url()) && !(await expected(answer))) noise.push(`${answer.status()} ${answer.url()}`);
    });
    return one;
  };
  const open = async () => {
    const one = heard(await browser.newPage({ viewport: { width: 1440, height: 900 } }));
    await one.goto(`${await opening(false, "first")}`, { waitUntil: "domcontentloaded" });
    await one.waitForSelector('[data-eid="first"]', { timeout: 30_000 });
    return one;
  };
  /** The sheet's own page on `form`, as the window loads its view; the welcome's over the stage under the 56 px top bar. */
  const sheetPage = async (form: string, ready: string) => {
    const bought = await post("ui/sheet", {});
    const one = heard(await browser.newPage({ viewport: { width: 1440, height: form === "welcome" ? 844 : 900 } }));
    // The view's own close is the window's to do; a tab refuses it, so the page's ask is recorded for the walk to read.
    await one.addInitScript(() => (window.close = () => void ((window as unknown as { closed_itself: boolean }).closed_itself = true)));
    await one.goto(`${(bought.body as { url: string }).url}&form=${form}`, { waitUntil: "domcontentloaded" });
    await one.waitForSelector(ready, { timeout: 30_000 });
    return one;
  };
  const welcomeOf = () => sheetPage("welcome", '[data-eid="first.welcome"]');
  const formOf = (form: string) => sheetPage(form, `[data-eid="link.sheet"][data-form="${form}"]`);
  const vault = async () => ((await read("link")) as { vault: { state: string } }).vault.state;
  const at = (one: Page, eid: string) => one.locator(`[data-eid="${eid}"]`);
  const stateOf = (one: Page, want: string) =>
    until(async () => ((await at(one, "first").getAttribute("data-state")) === want ? true : null), 10_000);
  const stageOf = (one: Page, want: string) => until(async () => ((await at(one, "first").getAttribute("data-stage")) === want ? true : null), 10_000);
  const paneOf = (one: Page, form: string) => until(async () => ((await at(one, "link.sheet").getAttribute("data-form").catch(() => null)) === form ? true : null), 10_000);
  /** The tab's pane closed by Escape, as the window's view closes. */
  const escaped = async (one: Page, tag: string) => {
    await one.keyboard.press("Escape");
    is(tag, true, (await until(async () => ((await at(one, "link.sheet").count()) === 0 ? true : null), 5_000)) ?? false);
  };

  is("w0 link/vault/forget", 200, (await post("link/vault/forget", {})).status);
  is("w0 the vault reads unsealed", "unsealed", await vault());

  // ── w1. the welcome, and nothing of the shell ─────────────────────────────
  const page = await open();
  is("w1 the stage is the welcome", "welcome", await at(page, "first").getAttribute("data-stage"));
  is("w1 no toolbar", 0, await at(page, "toolbar").count());
  is("w1 no drawing strip", 0, await at(page, "strip").count());
  is("w1 no dock", 0, await at(page, "dock").count());
  is("w1 no sheet", 0, await at(page, "link.sheet").count());
  // An unsealed vault's welcome asks nothing: the seal is the first Link's.
  is("w1 the welcome's one act is Get started", "Get started", ((await at(page, "first.enter").textContent()) ?? "").trim());
  is("w1 the page holds no seal and no password field", 0, await page.locator('[data-eid="first.seal"], input[type="password"]').count());

  // ── w2. what Taji is: no tool, no platform ───────────────────────────────
  is("w2 the title", "Welcome to the future of trading.", ((await at(page, "first.title").textContent()) ?? "").trim());
  is(
    "w2 the purpose",
    "Taji is private by design. Your keys are sealed on this device and sent only to the vendor they belong to.",
    ((await at(page, "welcome.purpose").textContent()) ?? "").trim(),
  );
  is("w2 no agent tile", 0, await at(page, "first.agent").count());
  const welcome = await at(page, "first.welcome").innerText();
  const platform = ["Mac", "computer"].filter((word) => welcome.includes(word));
  platform.length === 0 ? pass("w2 the welcome names no platform", "neither Mac nor computer") : fail("w2 the welcome names no platform", "neither", platform.join(", "));
  const actEnd = await at(page, "first.enter").evaluate((el) => el.getBoundingClientRect().bottom);
  actEnd <= 900
    ? pass("w2 the act fits the first frame", `${Math.round(actEnd)} ≤ 900`)
    : fail("w2 the act fits the first frame", "≤ 900", String(Math.round(actEnd)));
  await noTools("w2 the welcome names no tool", page);

  // ── w3. the landing's exchange under the hero ────────────────────────────
  await page.waitForSelector('[data-eid="first.art"] canvas[data-backend]', { timeout: 10_000 });
  is("w3 one drawing", 1, await page.locator('[data-eid="first.welcome"] canvas[data-backend]').count());
  is(`w3 the exchange draws on ${GPU}`, GPU, await page.locator('[data-eid="first.art"] canvas').getAttribute("data-backend"));
  await shoot(page, "first-welcome");

  // ── w4. no door to the charts ─────────────────────────────────────────────
  is("w4 no door to the charts: the strip's one button is Quit Taji", "first.top.quit", (await page.locator('[data-eid="first.top"] button').evaluateAll((all) => all.map((one) => one.getAttribute("data-eid")))).join());

  // ── w5. Get started opens the steps, sealing nothing ─────────────────────
  await at(page, "first.enter").click();
  is("w5 Get started fades the welcome out", true, (await stageOf(page, "board")) ?? false);
  is("w5 the vault still reads unsealed", "unsealed", await vault());
  // A tab has no view to seal in, so no Vault step; Agents only where this kernel can register apps.
  await page.waitForSelector('[data-eid="first.progress"]', { timeout: 10_000 });
  const listed = await page.locator('[data-eid="first.progress"] li').evaluateAll((all) => all.map((one) => one.textContent));
  const agents = listed[0] === "Agents";
  is("w5 the steps", agents ? "Agents,Accounts,Plugins" : "Accounts,Plugins", listed.join());
  if (agents) {
    is("w5 Agents is the current step", "step", await at(page, "first.progress.agents").getAttribute("aria-current"));
    is("w5 the Agents title", "Bring your agents", ((await at(page, "first.agents.title").textContent()) ?? "").trim());
    await shoot(page, "first-agents");
    // Never Connect: it writes the person's own agent apps' configs.
    await at(page, "first.agents.skip").click();
    is("w5 Not now goes on to Accounts", "done", await at(page, "first.progress.agents").getAttribute("data-state"));
  }
  is("w5 Accounts is the current step", "step", await at(page, "first.progress.accounts").getAttribute("aria-current"));

  // ── w6. the Accounts step, still without the shell ─────────────────────────
  await page.waitForSelector('[data-eid="first.account.tradestation.link"]', { timeout: 30_000 });
  is("w6 the Accounts step shows", true, await at(page, "first.accounts").isVisible());
  is("w6 still no toolbar", 0, await at(page, "toolbar").count());
  // The cross-fade, done: a shot mid-fade shows the welcome through the board.
  await until(async () => ((await at(page, "first.welcome").evaluate((el) => getComputedStyle(el).opacity)) === "0" ? true : null), 5_000);
  await shoot(page, "first-accounts");
  // The step fits each window unscrolled: its panels scroll their own lists.
  for (const [width, height] of [[1440, 900], [1024, 700]] as const) {
    await page.setViewportSize({ width, height });
    await nap(300);
    const over = await at(page, "first.accounts").evaluate((el) => Math.max(el.scrollWidth - el.clientWidth, el.scrollHeight - el.clientHeight));
    is(`w6 the Accounts step fits ${width}×${height} unscrolled`, true, over <= 0 || `${over} px over`);
  }
  await page.setViewportSize({ width: 1440, height: 900 });

  // ── w7. TradeStation's Link seals the vault, takes the user's key, then signs in ──
  // Nothing linked: TradeStation's row's one button opens its simulator's form, paper first.
  const tsLink = at(page, "first.account.tradestation.link");
  is("w7 TradeStation's row says Link", "Link", ((await tsLink.textContent()) ?? "").trim());
  is("w7 its Link is the simulator's form", "tradestation-sim", await tsLink.getAttribute("data-form"));
  is("w7 no terminal command on the step", 0, await page.getByText("taji-link").count());
  await tsLink.click();
  is("w7 Link opens tradestation-sim", true, (await paneOf(page, "tradestation-sim")) ?? false);
  const ts = await formOf("tradestation-sim");
  // ── w8. the first Link seals by a backup password, shown once ────────────
  const sealer = await device();
  is("w8 the first Link opens on the vault's seal", "mint", await at(ts, "link.sheet").getAttribute("data-step"));
  is("w8 the seal is the device's act", sealer ? `Seal with ${sealer}` : "Seal vault", ((await at(ts, "link.sheet.submit").textContent()) ?? "").trim());
  is("w8 no password field at seal", 0, await at(ts, "link.sheet.password").count());
  const generated = await sealBare(ts, "w8");
  is("w8 the vault reads unlocked", "unlocked", await vault());
  is("w8 the page never holds the password", false, (await page.content()).includes(generated));
  // The sign-in blocks the post until it ends; the kernel, not the page, opens the browser.
  const asked: unknown[] = [];
  let release = () => {};
  const held = new Promise<void>((resolve) => (release = resolve));
  let answered = () => {};
  const fulfilled = new Promise<void>((resolve) => (answered = resolve));
  await ts.route("**/verb/link/venue/oauth", async (route) => {
    asked.push(route.request().postDataJSON());
    await held;
    await route.fulfill({ status: 422, contentType: "application/json", body: JSON.stringify({ error: "cancelled", record: "tradestation" }) });
    answered();
  });
  await at(ts, "link.sheet.brief.go").click();
  await nextTo(ts, 4, 5);
  await at(ts, "link.sheet.key").fill("walk-key");
  await at(ts, "link.sheet.secret").fill("walk-secret");
  await nap(600); // the sheet takes no press until its new step has stood 500 ms (`STAND`, `ui/src/sheet/Link.tsx`)
  await at(ts, "link.sheet.submit").click();
  await until(async () => (asked.length > 0 ? true : null), 10_000);
  is("w7 Sign in posts link/venue/oauth with the key", JSON.stringify([{ key: "walk-key", secret: "walk-secret", venue: "tradestation" }]), JSON.stringify(asked));
  is("w7 the sheet waits, signing in", "posting", await at(ts, "link.sheet").getAttribute("data-state"));
  is("w7 the sheet offers Cancel while it waits", 1, await at(ts, "link.sheet.cancel").count());
  release();
  // Unrouted before its fulfil, the held post goes on to the kernel: a real sign-in, which holds `linking`.
  await within(fulfilled, 10_000, "w7 the held post answered");
  await ts.unroute("**/verb/link/venue/oauth");
  await ts.close();
  await escaped(page, "w7 Escape closes the sheet");

  // ── w9. Link opens the brief, then the key pair ─────────────────────────
  is("w9 Alpaca's Link is its paper form", "alpaca-paper", await at(page, "first.account.alpaca.link").getAttribute("data-form"));
  await at(page, "first.account.alpaca.link").click();
  is("w9 Link opens alpaca-paper", true, (await paneOf(page, "alpaca-paper")) ?? false);
  const al = await formOf("alpaca-paper");
  const sheet = at(al, "link.sheet");
  is("w9 on the brief", "brief", await sheet.getAttribute("data-step"));
  is("w9 no key field yet", 0, await at(al, "link.sheet.key").count());
  const briefOf = async (part: string) => ((await at(al, `link.sheet.brief.${part}`).textContent()) ?? "").trim();
  is("w9 why", "Practice with simulated money on Alpaca's market data. The recommended first link.", await briefOf("why"));
  is("w9 what you'll need", "A free Alpaca account (email only, no funding), then the paper API key and secret from its dashboard.", await briefOf("need"));
  const adds = await until(async () => ((await briefOf("adds")).startsWith("Adds what you don't have yet:") ? true : null), 5_000);
  is("w9 what it adds", true, adds ?? (await briefOf("adds")));
  const reads = await briefOf("reads");
  reads !== "" ? pass("w9 what Taji reads", reads) : fail("w9 what Taji reads", "words", "nothing");
  await shoot(al, "link-brief");
  await at(al, "link.sheet.brief.go").click();
  await nextTo(al, 3);
  const keyed = await until(async () => ((await at(al, "link.sheet.key").count()) === 1 ? true : null), 5_000);
  is("w9 Continue opens the key pair", true, keyed ?? false);
  is("w9 no vault step", 0, await at(al, "link.sheet.password").count());
  await at(al, "link.sheet.tabs").getByRole("radio", { name: "Live" }).click();
  const live = await until(async () => ((await sheet.getAttribute("data-form").catch(() => null)) === "alpaca-live" ? true : null), 5_000);
  is("w9 the Live tab opens alpaca-live", true, live ?? false);
  is("w9 the Live tab does not brief again", true, (await sheet.getAttribute("data-step")) !== "brief");
  await al.close();
  await escaped(page, "w9 Escape closes the sheet");
  await at(page, "first.account.alpaca.link").click();
  await paneOf(page, "alpaca-paper");
  const reopened = await formOf("alpaca-paper");
  // The brief draws only before any progress: the flow now stands on its key step.
  is("w9 reopening stands on the step the flow reached, not the brief", "provider", await at(reopened, "link.sheet").getAttribute("data-step"));
  is("w9 and shows the key pair", 1, await at(reopened, "link.sheet.key").count());
  // ── l4. the Alpaca form, a bogus pair, the kernel's refusal word ──────────
  // Here, not in the link slice: a refusal stays on its record (`link.last`), and Alpaca's flow then never opens on its brief again.
  await shoot(reopened, "link-alpaca");
  await at(reopened, "link.sheet.key").fill("PKWALKBOGUS0000000000");
  await at(reopened, "link.sheet.secret").fill("walk-bogus-secret-0000000000000000000000");
  await nap(600); // the sheet takes no press until its step has stood 500 ms (`STAND`, `ui/src/sheet/Link.tsx`)
  await at(reopened, "link.sheet.submit").click();
  const ended = await until(async () => {
    const state = await at(reopened, "link.sheet").getAttribute("data-state");
    return state === "refused" || state === "done" ? state : null;
  });
  is("l4 the bogus pair is refused", "refused", ended ?? (await at(reopened, "link.sheet").getAttribute("data-state")));
  is("l4 the posted secret is gone from its field", "", await at(reopened, "link.sheet.secret").inputValue());
  const word = ((await read("link")) as { last: { err: string | null } | null }).last?.err ?? "";
  word !== "" ? pass("l4 the kernel set link.last.err", word) : fail("l4 the kernel set link.last.err", "a word", "null");
  // The flow's `at` says the word, once, inline on its step; the post's own reason is not drawn beside it.
  const atSaid = (await until(async () => ((await read("flows")) as Record<string, { at: { say: string | null } | null }>)["alpaca-paper"]?.at?.say ?? null)) ?? "";
  atSaid !== "" ? pass("l4 flows.at.say holds the sentence", atSaid) : fail("l4 flows.at.say holds the sentence", "a sentence", "null");
  // The page draws the flow's push after the post's own refusal: wait for it to settle before counting.
  await until(async () => ((await reopened.locator(".ls-well", { hasText: atSaid }).count()) === 1 && (await at(reopened, "link.sheet.error").count()) === 0) || null);
  is("l4 the sheet says it once, in the step's well", 1, await reopened.locator(".ls-well", { hasText: atSaid }).count());
  is("l4 no post reason beside it", 0, await at(reopened, "link.sheet.error").count());
  await shoot(reopened, "link-alpaca-refused");
  await reopened.close();
  await escaped(page, "w9 Escape closes it again");

  // ── w10. Accounts' Continue, then Plugins' Open my desk ───────────────────
  await nap(2_000);
  is("w10 the page stays on Accounts", "step", await at(page, "first.progress.accounts").getAttribute("aria-current"));
  // Nothing was linked here (w7 cancelled, l4 refused), so the act still skips.
  is("w10 Accounts' act is Skip for now", "Skip for now", ((await at(page, "first.continue").textContent()) ?? "").trim());
  await at(page, "first.continue").click();
  is("w10 Continue goes on to Plugins", "step", await at(page, "first.progress.plugins").getAttribute("aria-current"));
  is("w10 Plugins' act is Open my desk", "Open my desk", ((await at(page, "first.continue").textContent()) ?? "").trim());
  await at(page, "first.continue").click();
  is("w10 Open my desk ends the first run", true, (await until(async () => ((await at(page, "first").count()) === 0 ? true : null), 10_000)) ?? false);
  // The strip is the focused chart's (`Pane.tsx` `{active && <LeftStrip />}`), and the slices before
  // leave a book pane focused: the desk view opens on the driven chart focused.
  await post(`desk/${desk}/layout/focus_pane`, { pane_id: driven });
  await page.goto(`${await opening(false, "desk")}`, { waitUntil: "domcontentloaded" });
  await page.waitForSelector('[data-eid="toolbar"]', { timeout: 10_000 });
  is("w10 the toolbar", true, await at(page, "toolbar").isVisible());
  const strip = tile(page).locator('[data-eid="strip"]');
  is("w10 the drawing strip, in the focused chart", true, (await until(async () => ((await strip.isVisible()) ? true : null), 10_000)) ?? false);
  // The walk's kernel holds a desk, so the shell opens on it rather than on "No desk yet".
  is("w10 the desk view", "desk", await page.locator(".frame").getAttribute("data-view"));
  is("w10 the first run is gone", 0, await at(page, "first").count());
  await at(page, "side.account").click();
  is("w10 the account menu holds Quit Taji", "Quit Taji", ((await at(page, "side.account.quit").textContent()) ?? "").trim());
  await page.keyboard.press("Escape");
  await page.close();

  // ── w11. no Agents entry on the board ──
  const board = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  await board.goto(`${await opening(false, "connections")}`, { waitUntil: "domcontentloaded" });
  await board.waitForSelector('[data-eid="connections.head"]', { timeout: 30_000 });
  is("w11 Connections has no Agents entry", 0, await at(board, "board.agents.row").count());
  await board.close();

  // ── w12. locked: the welcome unlocks ───────────────────────────────────────
  is("w12 link/vault/lock", 200, (await post("link/vault/lock", {})).status);
  const tab = await open();
  is("w12 the stage is the welcome", "welcome", await at(tab, "first").getAttribute("data-stage"));
  is("w12 no sheet opens itself", 0, await at(tab, "link.sheet").count());
  const locked = await welcomeOf();
  await locked.waitForSelector('[data-eid="first.unlock"]', { timeout: 10_000 });
  is("w12 the act is Unlock", "Unlock", ((await at(locked, "first.unlock").textContent()) ?? "").trim());
  is("w12 no Show on unlock", 0, await at(locked, "first.reveal").count());
  await shoot(locked, "first-locked");
  await at(locked, "first.password").fill("not-the-pass");
  await derived(locked, "unlock", () => at(locked, "first.unlock").click());
  is("w12 a wrong password is refused", true, (await stateOf(locked, "refused")) ?? false);
  const said = ((await at(locked, "first.said").textContent()) ?? "").trim();
  said !== "" ? pass("w12 the refusal is printed", said) : fail("w12 the refusal is printed", "words", "nothing");
  is("w12 no Generate on unlock", 0, await at(locked, "first.generate").count());
  await at(locked, "first.password").fill(generated);
  await derived(locked, "unlock", () => at(locked, "first.unlock").click());
  is("w12 the right password unlocks", true, (await stateOf(locked, "done")) ?? false);
  is("w12 the vault reads unlocked", "unlocked", await vault());
  is("w12 the tab's stage turns to the board", true, (await stageOf(tab, "board")) ?? false);
  await locked.close();
  await tab.close();

  // ── w13. a forgotten password: wipe the vault, for real, on the walk's own state dir ──
  is("w13 link/vault/lock", 200, (await post("link/vault/lock", {})).status);
  const lost = await welcomeOf();
  await lost.waitForSelector('[data-eid="first.unlock"]', { timeout: 10_000 });
  is("w13 the unlock offers the wipe", "Forgot the password? Forget everything", ((await at(lost, "first.wipe").textContent()) ?? "").trim());
  await at(lost, "first.wipe").click();
  is("w13 arming shows the confirm", 1, await at(lost, "first.wipe.confirm").count());
  is("w13 it says what goes", true, ((await at(lost, "first.wipe.armed").textContent()) ?? "").includes("This deletes every brokerage and data key on this device."));
  is("w13 Cancel takes the focus", "first.wipe.cancel", await lost.evaluate(() => document.activeElement?.getAttribute("data-eid") ?? "none"));
  await shoot(lost, "first-wipe-confirm");
  await at(lost, "first.wipe.cancel").click();
  is("w13 Cancel restores the link", 1, await at(lost, "first.wipe").count());
  is("w13 and drops the confirm", 0, (await until(async () => ((await at(lost, "first.wipe.confirm").count()) === 0 ? 0 : null), 5_000)) ?? (await at(lost, "first.wipe.confirm").count()));
  await at(lost, "first.wipe").click();
  await lost.keyboard.press("Escape");
  is("w13 Esc cancels too", 1, await at(lost, "first.wipe").count());
  is("w13 the vault is untouched", "locked", await vault());
  await at(lost, "first.wipe").click();
  await at(lost, "first.wipe.confirm").click();
  // The welcome only unlocks: a wiped vault has nothing for it to do, so it leaves for the board.
  is("w13 confirm wipes it: the welcome leaves for the board", true, (await stageOf(lost, "board")) ?? false);
  const closes = await until(async () => ((await lost.evaluate(() => (window as unknown as { closed_itself?: boolean }).closed_itself)) ? true : null), 5_000);
  is("w13 and the view closes itself", true, closes ?? false);
  is("w13 the vault reads unsealed", "unsealed", await vault());
  await lost.close();
  // Sealed again on the sheet's vault form, so the slices after this one meet an open vault.
  const reseal = await formOf("vault");
  await sealBare(reseal, "w13");
  is("w13 I saved it closes the view", true, (await until(async () => ((await reseal.evaluate(() => (window as unknown as { closed_itself?: boolean }).closed_itself)) ? true : null), 5_000)) ?? false);
  is("w13 the vault seals again", "unlocked", await vault());
  await reseal.close();

  // ── w14. the slice said nothing on the console ────────────────────────────
  noise.length === 0
    ? pass("w14 the first run is quiet", "no console message, no page error, no 4xx")
    : fail("w14 the first run is quiet", "nothing", noise.join(" | "));
}

// slice T — the order on the chart and the ticket beside it, on
// the keyless kernel's sim row. Every gesture is a pointer on the page; the
// assertions read the kernel's nodes and the `data-*` the lines publish.
async function sliceT(browser: Browser) {
  const account = bookAccount((await read("link/accounts")) as AccountRow[], null, "paper")?.id ?? "";
  type Ticket = { order_type: string; drops: string | null; prices: { entry: number; pairs: { target: number | null; stop: number; qty: number }[] } };
  const ticketOf = async () => (await read(`trading/${account}/ticket`)) as Ticket | null;
  const draftOf = async () => (await read(`trading/${account}/draft`)) as { session: string } | null;
  await post(`trading/${account}/draft/clear`, {});
  // Every draft edit and its answer is logged, so a gesture that lands nothing says whether it was refused or never sent.
  // A refused order request or a page error fails t7; the desk's other console and 4xx traffic, never measured on a
  // charted page, is logged and not judged (the page clamps a dragged leg itself). The one 4xx asked for is t5's first
  // place: the sim row's pairs are Taji-held, so `draft/place` answers 409 `held_exits`, kept apart in `asked`.
  const noise: string[] = [];
  const heard: string[] = [];
  const asked: string[] = [];
  const errorOf = (body: string) => {
    try {
      return (JSON.parse(body) as { error?: unknown }).error;
    } catch {
      return null;
    }
  };
  const ours = (url: string) => !url.endsWith("/favicon.ico") && !noImport(url);
  const listen = (one: Page) => {
    one.on("console", (said) => {
      if (ours(said.location().url) && !browserNoise(said.text())) heard.push(`console ${said.type()}: ${said.text()} @ ${said.location().url}`);
    });
    one.on("pageerror", (e) => noise.push(`pageerror: ${e.message}`));
    one.on("request", (asked) => {
      if (asked.url().includes("/draft/")) console.log(`  t sent ${asked.method()} ${new URL(asked.url()).pathname}`);
    });
    one.on("response", async (answer) => {
      const path = new URL(answer.url()).pathname;
      const body = path.includes("/draft/") && answer.status() >= 400 ? await answer.text().catch(() => "") : "";
      if (path.includes("/draft/")) console.log(`  t answer ${answer.status()} ${path}${answer.status() >= 400 ? `: ${body.slice(0, 200)}` : ""}`);
      if (answer.status() < 400 || !ours(answer.url())) return;
      const said = `${answer.status()} ${answer.url()}`;
      if (answer.status() === 409 && path.endsWith("/draft/place") && errorOf(body) === "held_exits") asked.push(said);
      else (path.includes("/trading/") ? noise : heard).push(said);
    });
  };
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  listen(page);
  await ready(page, await opening(false));
  const pane = tile(page);
  const panel = page.locator('[data-eid="tk"]');
  const line = (id: string) => pane.locator(`.orders .ol[data-id="${id}"]`);
  const tab = (name: string) => panel.getByRole("tab", { name, exact: true }).click();
  /** A press on `at`, dragged `dy` pixels, released; `mid` runs before the release. */
  // `mid` takes no screenshot: headed Chrome then moves the pointer to the machine's own cursor and the drag loses it.
  const drag = async (at: Locator, dy: number, mid?: () => Promise<unknown>) => {
    const box = (await at.boundingBox())!;
    const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
    // The press must land on the handle itself: anything drawn over it (the legend's buttons) takes it instead.
    const over = await at.evaluate((el, [px, py]) => {
      const hit = document.elementFromPoint(px!, py!);
      if (!hit) return "nothing (the handle is off the page)";
      return el.contains(hit) ? null : (hit.closest("[data-eid]")?.getAttribute("data-eid") ?? hit.className.toString());
    }, [x, y]);
    if (over !== null) fail(`t the press on ${await at.getAttribute("data-eid")} lands on it`, "the handle", over);
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x, y + dy, { steps: 12 });
    await nap(100);
    await mid?.();
    await page.mouse.up();
  };

  // ── t1. the axis + stages, and the ticket opens ───────────────────────────
  await stageByAxis(page, driven, true);
  is("t1 the ticket opened", true, (await until(async () => ((await panel.count()) === 1 ? true : null))) ?? false);
  is("t1 Market, Limit, Stop and more", true, (await panel.locator('[data-eid="tk.tabs"] [role="tab"]').count()) >= 3);
  is("t1 the Quantity field", 1, await panel.locator('[data-eid="tk.qty"]').count());
  is("t1 one place button", 1, await panel.locator('[data-eid="tk.place"]').count());
  // The clock's session may carry no bracket: Fill order outside RTH off makes it regular hours.
  // A click, not `uncheck`: the box is the kernel's, so it turns only once the edit lands.
  if ((await draftOf())?.session !== "regular") await panel.locator('[data-eid="tk.rth"] input').click();
  const regular = await until(async () => ((await draftOf())?.session === "regular" ? true : null));
  is("t1 the session is regular hours", true, regular ?? false);
  // A hundred shares, so t2's two pairs split it 50/50: the stage takes the Trading settings' quantity (1 by default).
  await panel.locator('[data-eid="tk.qty"]').fill("100");
  await panel.locator('[data-eid="tk.qty"]').press("Enter");
  const hundred = await until(async () => (((await read(`trading/${account}/draft`)) as { qty?: string } | null)?.qty === "100" ? true : null), 5000);
  is("t1 the Quantity field takes 100", true, hundred ?? false);
  const chip = pane.locator('[data-eid="ch.add.tp"]');
  is("t1 the TP chip is offered", true, (await until(async () => ((await chip.count()) === 1 ? true : null))) ?? false);
  is("t1 a limit shows its price", 1, await panel.locator('[data-eid="tk.price"]').count());
  await shoot(page, "t1-ticket-staged");

  // ── t2. the TP chip drags out a mirrored pair, twice: the 100 splits 50/50 ──
  await drag(chip, -60);
  const one = await until(async () => ((await ticketOf())?.prices.pairs.length === 1 ? true : null));
  is("t2 one pair", true, one ?? false);
  let ghostQty = "";
  await drag(chip, -30, async () => {
    ghostQty = (await pane.locator(".orders .ol.ghost.o-tp .q").textContent({ timeout: 2000 }).catch(() => null)) ?? "none";
  });
  is("t2 the ghost pill shows its share", "50", ghostQty);
  const two = await until(async () => ((await line("tp2").getAttribute("data-qty", { timeout: 1000 }).catch(() => null)) === "50" ? true : null));
  is("t2 two pairs", 2, (await ticketOf())?.prices.pairs.length);
  is("t2 tp1 carries 50", "50", await line("tp1").getAttribute("data-qty", { timeout: 2000 }).catch(() => "none"));
  is("t2 tp2 carries 50", "50", two ? await line("tp2").getAttribute("data-qty") : "none");
  is("t2 two rails", 2, await pane.locator('.orders [data-eid^="ch.rail."]').count());
  await shoot(page, "t2-bracket-two");

  // ── t3. a stop dragged above the entry rests below it ─────────────────────
  const entry = (await ticketOf())!.prices.entry;
  const entryY = (await line("entry").boundingBox())!.y;
  const slY = (await line("sl1").boundingBox())!.y;
  await drag(pane.locator('[data-eid="ch.pill.sl1"]'), entryY - slY - 40);
  const clamped = await until(async () => {
    const stop = (await ticketOf())?.prices.pairs[0]?.stop;
    return stop !== undefined && Math.abs(stop - (entry - 0.01)) < 1e-6 ? stop : null;
  });
  clamped === null
    ? fail("t3 the stop rests below the entry", `${(entry - 0.01).toFixed(2)}`, JSON.stringify((await ticketOf())?.prices))
    : pass("t3 the stop rests below the entry", `${clamped} under ${entry}`);

  // ── t4. Trailing stop: the pairs cannot ride, so no pair lines ────────────
  await tab("Trailing stop");
  const trailing = await until(async () => ((await ticketOf())?.order_type === "trailing_stop" ? true : null));
  is("t4 the kernel holds a trailing stop", true, trailing ?? false);
  const bare = await until(async () =>
    (await pane.locator('.orders .ol[data-id^="tp"], .orders .ol[data-id^="sl"]').count()) === 0 ? true : null,
  );
  is("t4 no pair lines", true, bare ?? false);
  // The page draws the field on the ticket's push, which may land after the kernel's read.
  is("t4 a trailing stop shows its Trail field", 1, (await until(async () => ((await panel.locator('[data-eid="tk.trail"]').count()) === 1 ? 1 : null))) ?? 0);
  await shoot(page, "t4-trailing");

  // ── t5. Limit, then the place button on the sim row: the kernel asks to hold the legs, Buy accepts, the entry works ──
  // The sim row holds no bracket natively: the plain entry goes out and Taji supervises the legs, so the first
  // `draft/place` answers 409 `held_exits` and the confirm's Buy places the same rev again with `held: true`.
  await tab("Limit");
  const limit = await until(async () => ((await ticketOf())?.order_type === "limit" ? true : null));
  is("t5 the kernel holds a limit", true, limit ?? false);
  await until(async () => ((await line("tp2").count()) === 1 ? true : null));
  await panel.locator('[data-eid="tk.place"]').click();
  const held = page.locator('[data-eid="tk.confirm.held.why"]');
  const why = (await until(async () => ((await held.count()) === 1 ? await held.textContent() : null))) ?? "no confirm";
  const legs = "Taji would hold TP1, SL1, TP2, SL2: they work only while Taji runs with a live feed";
  why.startsWith(legs) ? pass("t5 the kernel asks before Taji holds the legs", why) : fail("t5 the kernel asks before Taji holds the legs", `${legs}…`, why);
  await shoot(page, "t5-held-ask");
  await page.locator('[data-eid="tk.confirm.held.send"]').click();
  const closed = await until(async () => ((await panel.count()) === 0 ? true : null));
  is("t5 the ticket closed", true, closed ?? false);
  const working = await until(async () => ((await pane.locator('.orders .ol[data-id^="entry:"]').getAttribute("data-state", { timeout: 1000 }).catch(() => null)) === "working" ? true : null));
  is("t5 the entry is working", true, working ?? false);
  is("t5 the legs are held by Taji", "held", await line("tp1").getAttribute("data-state"));
  is("t5 one held ask, answered by the confirm", 1, asked.length);
  await shoot(page, "t5-working");
  await page.close();

  // ── t6. a new page draws the same lines off the kernel alone ──────────────
  const again = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  listen(again);
  await ready(again, await opening(false));
  const redrawn = tile(again).locator('.orders .ol[data-id^="entry:"]');
  const kept = await until(async () => ((await redrawn.getAttribute("data-state", { timeout: 1000 }).catch(() => null)) === "working" ? true : null));
  is("t6 the working entry survives a new page", true, kept ?? false);
  is("t6 both pairs survive it", 4, await tile(again).locator('.orders .ol[data-id^="tp"], .orders .ol[data-id^="sl"]').count());
  is("t6 the legs are still held by Taji", "held", await tile(again).locator('.orders .ol[data-id="tp1"]').getAttribute("data-state", { timeout: 2000 }).catch(() => "none"));
  await shoot(again, "t6-reopened");
  await again.close();

  // ── t7. no order request was refused and the page threw nothing ───────────
  for (const one of heard) console.log(`  t heard ${one}`);
  noise.length === 0
    ? pass("t7 no order request refused, no page error", "none")
    : fail("t7 no order request refused, no page error", "none", noise.join(" | "));
  // Nothing of this slice's own stays on the book the slices after it measure.
  await post(`trading/${account}/orders/cancel_all`, {});
}

// slice Stage — the book chip's stage tag, the Book's strip and the axis +, on the
// keyless kernel's sim row alone: Live has no row to pick, so it is proved by
// the wire's own `ui/stage`.
async function sliceStage(browser: Browser) {
  type Order = { line_state?: string; intent?: { kind?: { Equity?: { exec?: { Limit?: string } } } } };
  const working = async () =>
    ((await read("trading/taji_sim/orders")) as { rows: Order[] }).rows.filter((row) => row.line_state?.toUpperCase() === "WORKING");
  await post("trading/taji_sim/draft/clear", {});
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  await ready(page, await opening(false));
  const at = (eid: string) => page.locator(`[data-eid="${eid}"]`);

  // ── s1. Paper at load, and Live out of reach with no live row ─────────────
  is("s1 ui.stage reads paper", "paper", ((await read("ui")) as { stage?: string }).stage);
  is("s1 the chip's stage tag says Paper", "Paper", ((await at("toolbar.book.stage").textContent()) ?? "").trim());
  await at("toolbar.book").click();
  await at("toolbar.book.popup").waitFor();
  is("s1 Live offers Link a live account", true, ((await at("toolbar.book.popup").textContent()) ?? "").includes("Link a live account"));
  await page.keyboard.press("Escape");
  await at("toolbar.book.popup").waitFor({ state: "detached", timeout: 5000 });
  is("s1 the Trade group is on Paper", "paper", await at("toolbar.trade").getAttribute("data-stage"));
  is("s1 no stage chip anywhere", 0, await page.locator(".stage-chip").count());

  // ── s2. the book chip: the one paper row, no Intelligent routing ────────────
  // The book chip's popover holds the stage's rows, Intelligent routing only over two or more.
  await openTrading(page);
  is("s2 the chip names the sim row", true, ((await at("toolbar.book").textContent()) ?? "").includes("sim"));
  await at("toolbar.book").click();
  // Base UI opens a menu a frame after the mousedown: a count or a key before it lands reads, or shuts, no menu.
  await at("toolbar.book.popup").waitFor();
  is("s2 no Intelligent routing with one row", 0, await at("toolbar.book.routing").count());
  // Escape shuts a menu (Base UI's). It must be shut before s3: an open menu takes the pointer, and the
  // axis + never shows under it, so its trigger shuts it when Escape did not.
  await page.keyboard.press("Escape");
  const left = await at("toolbar.book.popup").waitFor({ state: "detached", timeout: 3000 }).then(() => true, () => false);
  await nap(1000);
  const shut = left && (await at("toolbar.book.popup").count()) === 0;
  is("s2 Escape shuts the book chip's popover, and it stays shut", "shut", shut ? "shut" : left ? "shut, then open again within a second" : "still open after 3 s");
  if (!shut) await at("toolbar.book").click();
  await at("toolbar.book.popup").waitFor({ state: "detached", timeout: 5000 });
  await shoot(page, "s2-stage-paper");

  // ── s3. the axis +: shown with the crosshair on the plot, none on the axis or off the pane ──
  // No tag or + draws while the pointer is on the price axis itself.
  const pane = tile(page);
  const inPane = (eid: string) => pane.locator(`[data-eid="${eid}"]`);
  const axis = (await pane.locator(".axis-p").boundingBox())!;
  const cross = pane.locator(".axcross");
  const off = async () => ((await cross.getAttribute("class")) ?? "").split(" ").includes("off");
  // Under the legend, whose box (the strip, the OHLC line and Buy and Sell in a narrow pane) takes the crosshair
  // off, and inside the price pane.
  const legend = (await pane.locator('[data-eid="pane.legend"]').boundingBox())!;
  const aim = { x: axis.x - 60, y: Math.min(legend.y + legend.height + 30, axis.y + axis.height - 40) };
  await page.mouse.move(aim.x, aim.y, { steps: 4 });
  is("s3 on the plot the + shows", true, (await until(async () => ((await off()) ? null : true), 3_000)) ?? false);
  is("s3 the + is keyboard-reachable", "0", await inPane("ch.axis.plus").getAttribute("tabindex"));
  await shoot(page, "s3-axis-hover");
  await page.mouse.move(axis.x + axis.width + 120, aim.y, { steps: 4 });
  is("s3 off the pane it hides", true, (await until(async () => ((await off()) ? true : null), 3_000)) ?? false);
  // Met from outside, not through the + it holds (`Pane.tsx`: the + shown from the plot stays in reach on its tag).
  await page.mouse.move(axis.x + axis.width / 2, aim.y + 20, { steps: 4 });
  await nap(400);
  is("s3 on the price axis none shows", true, await off());

  // ── s4. the menu's limit row stages on the sim row; the ticket's place button places it ─
  await page.mouse.move(aim.x, aim.y, { steps: 4 });
  // By the pointer, as `stageByAxis`: the + rides the crosshair over the canvas. Its tag is read on the +, where the press is.
  const plus = (await inPane("ch.axis.plus").boundingBox())!;
  await page.mouse.move(plus.x + plus.width / 2, plus.y + plus.height / 2, { steps: 4 });
  const px = ((await inPane("ch.axis.cross").textContent()) ?? "").trim();
  await page.mouse.click(plus.x + plus.width / 2, plus.y + plus.height / 2);
  // The menu is portalled to the body; its rows are menu items.
  const menu = at("ch.axis.menu");
  is("s4 the menu opens", true, (await until(async () => ((await menu.count()) === 1 ? true : null), 3_000)) ?? false);
  is("s4 alert, limit, order and line rows", "1,1,1,1", (await Promise.all(["alert", "limit", "order", "hline"].map((row) => at(`ch.axis.menu.${row}`).count()))).join(","));
  is("s4 the foot names the row", true, ((await at("ch.axis.menu.foot").textContent()) ?? "").startsWith("on "));
  // Nothing staged on the row: the size is 1.
  // Above the last a limit sells, at or below it buys (`AxisMenu.tsx`).
  const limitRow = ((await at("ch.axis.menu.limit").locator(".lb").textContent()) ?? "").trim();
  new RegExp(`^(Buy|Sell) 1 AAPL @ ${px.replace(".", "\\.")} limit$`).test(limitRow)
    ? pass("s4 the limit row names the size and the price", limitRow)
    : fail("s4 the limit row names the size and the price", `Buy or Sell 1 AAPL @ ${px} limit`, limitRow);
  await shoot(page, "s4-axis-menu");
  const before = (await working()).length;
  await at("ch.axis.menu.limit").click();
  const ticket = await until(async () => ((await at("tk").count()) === 1 ? true : null));
  is("s4 the row stages: the ticket opens", true, ticket ?? false);
  await at("tk.place").click();
  const placed = await until(async () => ((await working()).length > before ? true : null));
  is("s4 a working order on taji_sim", true, placed ?? false);
  await openTrading(page);
  await at("trading").locator('.tp-tab[data-tab="orders"]').click();
  const listed = await until(async () => (((await at("trading").textContent()) ?? "").includes(px) ? true : null));
  is("s4 the trading panel lists it", true, listed ?? false);
  is("s4 its row offers Cancel", true, (await at("trading").getByRole("button", { name: /^Cancel / }).count()) > 0);
  await shoot(page, "s4-axis-placed");

  // ── s5. Live over the wire: the edge, and a trading panel with no live row ─
  // The trading panel names the empty stage, and its account
  // menu's Connections… is the door to a live link: the first link's pick holds Alpaca's one Link, and its sheet's view picks Paper or Live (f7).
  is("s5 ui/stage live", 200, (await post("ui/stage", { stage: "live" })).status);
  is("s5 the Trade group goes Live", true, (await until(async () => ((await at("toolbar.trade").getAttribute("data-stage")) === "live" ? true : null))) ?? false);
  await openTrading(page);
  const none = await until(async () => (((await at("toolbar.book").textContent()) ?? "").includes("No live account") ? true : null));
  is("s5 the book chip says there is no live account", true, none ?? false);
  is("s5 the chip's stage tag says Live", "Live", ((await at("toolbar.book.stage").textContent()) ?? "").trim());
  is("s5 the chip says there is no live row", true, ((await at("toolbar.book").textContent()) ?? "").includes("No live account · link one"));
  await shoot(page, "s5-stage-live");
  await at("trading.acts").click();
  await at("trading.acts.menu").getByRole("menuitem", { name: "Connections…" }).click();
  const door = at("prov.alpaca.link");
  is("s5 Connections… shows Alpaca's Link", true, (await until(async () => ((await door.isVisible()) ? true : null), 10_000)) ?? false);
  await door.click();
  const sheet = at("link.sheet");
  const opened = await until(async () => ((await sheet.getAttribute("data-form").catch(() => null)) === "alpaca-paper" ? true : null));
  is("s5 the row's Link opens the alpaca-paper sheet", true, opened ?? false);
  await at("link.sheet.close").click();
  is("s5 the sheet closes", true, (await until(async () => ((await sheet.count()) === 0 ? true : null))) ?? false);
  // Back to the desk: its name is marked current only while its view shows (`LeftBar.tsx`), so it is named by id.
  await page.locator(`[data-eid="side.desk.${desk}.name"]`).click();
  is("s5 ui/stage paper", 200, (await post("ui/stage", { stage: "paper" })).status);
  is("s5 back in Paper", true, (await until(async () => ((await at("toolbar.trade").getAttribute("data-stage")) === "paper" ? true : null))) ?? false);

  // ── s6. at 1280 the trading panel fits under the chart ────────────────────
  await page.setViewportSize({ width: 1280, height: 760 });
  await openTrading(page);
  await nap(400);
  const fits = (eid: string) => at(eid).evaluate((e) => e.scrollWidth <= e.clientWidth);
  is("s6 the trading panel does not overflow", true, await fits("trading"));
  is("s6 the money does not overflow the panel", true, await fits("trading.money"));
  await shoot(page, "s6-panel");
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.close();
  await post("trading/taji_sim/orders/cancel_all", {});
  await sliceAxisClasses(browser);
}

// ── s7. the axis + on a dated future's chart ─────────────────────────────────
// The limit row stages the contract on the sim row's draft. A kernel with no bars for the contract draws a dead pane and no +:
// then its words are the expected value, and the rows are left to `instrument.test.ts`.
async function sliceAxisClasses(browser: Browser) {
  const contract = "MNQZ26";
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  await ready(page, await opening(false));
  const pane = tile(page);
  const inPane = (eid: string) => pane.locator(`[data-eid="${eid}"]`);
  const was = ((await read(`${chart}/view`)) as { symbol: string }).symbol;
  is("s7 set_symbol MNQZ26", 200, (await post(`${chart}/set_symbol`, { pane_id: driven, symbol: `future:${contract}` })).status);
  // The last symbol's bars stay drawn until the load answers.
  await nap(1500);
  const drawn = await until(async () => {
    if ((await pane.locator('[data-eid="state.pane.dead"]').count()) === 1) return "dead";
    return (await num(page, "data-bars")) > 0 && (await paneShowing(page, contract)) ? "bars" : null;
  });
  if (drawn === "dead") {
    const words = ((await pane.locator('[data-eid="state.pane.dead"]').textContent()) ?? "").trim();
    const status = (await statusOf(chart)) as { error?: string | null; code?: string | null };
    const reason = status.error ?? null;
    // As 9b: the kernel's reason, under the contract's legend, so the words are its and not the last symbol's.
    const on = await paneShowing(page, contract);
    reason !== null && words.includes(feedLines(reason, status.code, contract)[0]!) && on === String(driven)
      ? pass(`s7 the dead pane on ${contract} names the kernel's reason`, words)
      : fail(`s7 the dead pane on ${contract} names the kernel's reason`, `${contract}'s legend over text naming ${reason ?? "the status frame's error"}`, `${words || "nothing"} on pane ${on ?? "none naming it"}`);
    is("s7 no + on a dead pane", 0, await inPane("ch.axis.plus").count());
    console.log(`NOTE s7 the kernel draws no bars for ${contract} (${words}): the future rows are unwalked`);
  } else if (drawn === "bars") {
    const axis = (await pane.locator(".axis-p").boundingBox())!;
    // On the plot under the legend, as s3: the volume band at the foot is no price, so a + there is off.
    const head = (await pane.locator('[data-eid="pane.legend"]').boundingBox())!;
    await page.mouse.move(axis.x - 60, Math.min(head.y + head.height + 30, axis.y + axis.height - 40), { steps: 4 });
    // By the pointer, as s4: the + rides the crosshair over the canvas, which an actionability check reads as covering it.
    const plus = (await inPane("ch.axis.plus").boundingBox())!;
    await page.mouse.move(plus.x + plus.width / 2, plus.y + plus.height / 2, { steps: 4 });
    await page.mouse.click(plus.x + plus.width / 2, plus.y + plus.height / 2);
    // Portalled to the body, out of the pane (s4).
    const menu = page.locator('[data-eid="ch.axis.menu"]');
    is("s7 the menu opens", true, (await until(async () => ((await menu.count()) === 1 ? true : null), 3_000)) ?? false);
    is("s7 alert, limit, order and line rows", "1,1,1,1", (await Promise.all(["alert", "limit", "order", "hline"].map((row) => page.locator(`[data-eid="ch.axis.menu.${row}"]`).count()))).join(","));
    const limit = ((await page.locator('[data-eid="ch.axis.menu.limit"]').textContent()) ?? "").trim();
    // A future's row counts contracts: "Buy 1 contract @ 28,275.25 limit", then its key hint.
    is("s7 the limit row trades contracts", true, /^(Buy|Sell) 1 contract @ \S+ limit/.test(limit));
    is("s7 the foot names the row", true, ((await page.locator('[data-eid="ch.axis.menu.foot"]').textContent()) ?? "").startsWith("on "));
    await shoot(page, "s7-axis-future");
    await page.locator('[data-eid="ch.axis.menu.limit"]').click();
    const answered = await until(async () => {
      // The draft's symbol is typed, as the view's.
      if (((await read("trading/taji_sim/draft")) as { symbol?: string } | null)?.symbol === `future:${contract}`) return "a Future draft staged on taji_sim";
      const said = await inPane("ch.axis.said").textContent().catch(() => null);
      return said ? `the kernel said: ${said}` : null;
    });
    answered === null ? fail("s7 the future stage is answered", "an order or the kernel's words", "nothing") : pass("s7 the future place is answered", answered);
  } else {
    fail("s7 the pane settles", "bars or a dead pane", "neither");
  }
  await post(`${chart}/set_symbol`, { pane_id: driven, symbol: was });
  await page.close();
  await post("trading/taji_sim/draft/clear", {});
}

// Whatever hangs past this, the step it hung after is named and the walk fails, never waits.
const WALK_MS = Number(process.env.WALK_MS ?? 2_400_000);
const watchdog = setTimeout(() => {
  console.log(`FAIL the walk did not finish in ${WALK_MS / 1000} s, after ${last}`);
  process.exit(1);
}, WALK_MS);
await main().catch((e: unknown) => {
  console.log(`FAIL the walk threw after ${last}: ${String(e)}`);
  failed = 1;
});
clearTimeout(watchdog);
is("csp no page reported a violation", "", violations.join(" | "));
process.exit(failed);
