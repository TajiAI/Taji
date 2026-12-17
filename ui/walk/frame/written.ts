// `frame_gate.sh`'s `written` row (M8 Done 4), in Taji's own window (`window/`, attached to the gate's kernel as
// `ui/walk/window.ts` launches it) on the desk whose chart is `crypto:TOY/USD` on pyfeed, the gate's written plugins
// `rank1` to `rank6` seated: chart pan, typing and the ticket measured on that desk as it is (A), then again once six
// `taji.table` panes, one over each plugin's `<id>.score`, draw their rows on it (B), A and B taking turns for `ROUNDS`
// rounds each, the panes closed again before each A. The panes split the book and the right column, never the chart,
// so the chart is the same size in both. Pan is the interval between animation frames over 120 one-pixel pans, one
// wheel event dispatched on the plot each frame; typing is keydown to the painted character in the symbol search (⌘⇧T),
// over 40 keys; the ticket is ⇧T to the painted ticket, and a quantity's Enter to its painted cost (`tk.beside`), 60
// each, a round. Painted is the first animation frame showing the change, then a task after it. One discarded round of
// each runs first, so neither side pays the page's warm-up. Each measure passes when its p95 under B, over all B's
// rounds, is within the larger of 10% and 2 ms of its p95 under A, over all A's; on Linux, and where the WebGPU adapter
// has no `timestamp-query` (GitHub's macOS VMs, which have no GPU), two display frames more (twice A's median pan
// interval): there both sides' medians agree and a p95 slips by whole frames between rounds with no pane changed, 1.8
// frames the most seen in ten Linux runs. Closing the window quits Taji. Each check one `PASS|FAIL  <words>` line.
//
//   bun walk/frame/written.ts <base url> <desk>   (env TAJI_WIRE, TAJI_STATE_DIR, TAJI_BIN, GATE_TOKEN)
import { createRequire } from "node:module";
import { join } from "node:path";
import { _electron, type Page } from "playwright-core";
import { within } from "../within";

const [base, desk] = process.argv.slice(2) as [string, string];
const { GATE_TOKEN: TOKEN = "" } = process.env;
const ROOT = join(import.meta.dir, "../../..");
const WAIT = 30_000;
const CHART = '[data-eid="pane"][data-kind="chart"]';
const TABLE = '[data-eid="pane"][data-kind="taji.table"]';
const TICKET = '[data-eid="tk"]';
const SEARCH = '[data-eid="search.input"]';
const [PANS, KEYS, TICKETS] = [120, 40, 60];
// One A then one B put a burst of the machine's own latency on one side: a ticket open's p95 moved 10 to 30 ms between two rounds with no pane changed.
const ROUNDS = 3;
const WORD = "TOYUS";

let failed = 0;
const line = (ok: boolean, words: string) => {
  if (!ok) failed++;
  console.log(`${ok ? "PASS" : "FAIL"}  ${words}`);
};

const wire = async (method: string, path: string, body?: unknown) => {
  const answer = await fetch(`${base}${path}`, {
    method,
    headers: { "x-taji-token": TOKEN, "content-type": "application/json" },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  });
  const said = await answer.text();
  if (answer.status !== 200) throw new Error(`${method} ${path}: ${answer.status} ${said.slice(0, 300)}`);
  return JSON.parse(said) as Record<string, unknown>;
};

/** The nearest-rank p95 of `ms`. */
const p95 = (ms: number[]) => [...ms].sort((a, b) => a - b)[Math.ceil(ms.length * 0.95) - 1]!;
const fixed = (ms: number) => ms.toFixed(1);

// In the page: `__arm(key, cond)` stamps the next keydown of `key` (any key where null) and resolves `__got` with
// the ms from it to the task after the first animation frame whose DOM holds `cond`.
const ARM = `(() => {
  window.__arm = (key, cond) => {
    window.__got = null;
    let at = null;
    const down = (e) => { if (at === null && (key === null || e.key === key)) at = e.timeStamp; };
    window.addEventListener("keydown", down, { capture: true });
    const frame = () => {
      if (at === null || !cond()) return requestAnimationFrame(frame);
      window.removeEventListener("keydown", down, { capture: true });
      const after = new MessageChannel();
      after.port1.onmessage = () => (window.__got = performance.now() - at);
      after.port2.postMessage(0);
    };
    requestAnimationFrame(frame);
  };
})()`;

/** `act`, timed by the page from its keydown of `key` to the painted `cond` (a page expression). */
async function timed(page: Page, key: string | null, cond: string, act: () => Promise<unknown>): Promise<number> {
  await page.evaluate(`window.__arm(${JSON.stringify(key)}, () => (${cond}))`);
  await act();
  return (await (await page.waitForFunction(() => (window as unknown as { __got: number | null }).__got, null, { timeout: WAIT })).jsonValue()) as number;
}

/** The plot's centre clicked, so the window's keys go to the chart. */
async function focusChart(page: Page) {
  const box = (await page.locator(`${CHART} canvas`).first().boundingBox())!;
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
}

/** `n` frame intervals of one-pixel pans, a wheel event on the plot's centre each frame, alternating its way. */
async function pans(page: Page, n: number): Promise<number[]> {
  const box = (await page.locator(`${CHART} canvas`).first().boundingBox())!;
  const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
  return page.evaluate(
    ({ n, x, y, chart }) =>
      new Promise<number[]>((done, fail) => {
        const plot = document.elementFromPoint(x, y);
        if (!plot?.closest(chart)) return fail(new Error(`the plot's centre is ${plot?.className ?? "nothing"}, not the chart`));
        const at: number[] = [];
        const frame = (t: number) => {
          at.push(t);
          if (at.length > n) return done(at.slice(1).map((one, i) => one - at[i]!));
          plot.dispatchEvent(new WheelEvent("wheel", { deltaX: at.length % 2 ? 1 : -1, deltaY: 0, deltaMode: 0, clientX: x, clientY: y, bubbles: true, cancelable: true }));
          requestAnimationFrame(frame);
        };
        requestAnimationFrame(frame);
      }),
    { n, x, y, chart: CHART },
  );
}

/** `n` keys typed into the symbol search, `WORD` a round, each keydown to its painted character. */
async function typing(page: Page, n: number): Promise<number[]> {
  await focusChart(page);
  await page.keyboard.press("ControlOrMeta+Shift+T");
  const input = page.locator(SEARCH);
  await input.waitFor({ timeout: WAIT });
  const ms: number[] = [];
  while (ms.length < n) {
    await input.fill("");
    for (const key of WORD.slice(0, n - ms.length)) {
      const want = (await input.inputValue()).length + 1;
      ms.push(await timed(page, key, `document.querySelector('${SEARCH}')?.value.length === ${want}`, () => page.keyboard.press(key)));
    }
  }
  await page.keyboard.press("Escape");
  await input.waitFor({ state: "detached", timeout: WAIT });
  return ms;
}

/** `n` tickets opened by ⇧T on the chart, then `n` quantity edits on the last, each to its painted figure. */
async function tickets(page: Page, n: number): Promise<{ open: number[]; qty: number[] }> {
  const account = ((await (await fetch(`${base}/read/link/accounts`, { headers: { "x-taji-token": TOKEN } })).json()) as { id: string; brokerage: string }[]).find((one) => one.brokerage === "sim")!.id;
  const shut = async () => {
    await wire("POST", `/verb/trading/${account}/draft/clear`, {});
    await page.locator(TICKET).waitFor({ state: "detached", timeout: WAIT });
  };
  if (await page.locator(TICKET).count()) await shut();
  const open: number[] = [];
  for (let i = 0; i < n; i++) {
    await focusChart(page);
    open.push(await timed(page, "T", `document.querySelector('${TICKET} [data-eid="tk.qty"]') !== null`, () => page.keyboard.press("Shift+T")));
    if (i < n - 1) await shut();
  }
  const qty: number[] = [];
  const field = page.locator(`${TICKET} [data-eid="tk.qty"]`);
  const beside = `${TICKET} [data-eid="tk.beside"]`;
  for (let i = 0; i < n; i++) {
    const was = (await page.locator(beside).textContent({ timeout: WAIT })) ?? "";
    await field.fill(String(2 + (i % 2)));
    qty.push(await timed(page, "Enter", `(document.querySelector('${beside}')?.textContent ?? "") !== ${JSON.stringify(was)}`, () => field.press("Enter")));
  }
  await shut();
  return { open, qty };
}

type Round = { pan: number[]; typing: number[]; open: number[]; qty: number[] };
async function round(page: Page, scale = 1): Promise<Round> {
  const pan = await pans(page, Math.ceil(PANS * scale));
  const typed = await typing(page, Math.ceil(KEYS * scale));
  const { open, qty } = await tickets(page, Math.ceil(TICKETS * scale));
  return { pan, typing: typed, open, qty };
}

/** Six `taji.table` panes, one over each written plugin: two right of the book, four below the right column's stack. */
async function sixPanes() {
  const layout = (await wire("GET", `/read/desk/${desk}/layout`)) as { panes: { paneId: number; kind: string }[] };
  const of = (kind: string) => layout.panes.find((one) => one.kind === kind)!.paneId;
  const add = async (anchor: number, position: string, n: number) => {
    const props = { source: { product: `rank${n}.score`, words: { symbols: "crypto:TOY/USD" } } };
    const said = await wire("POST", `/verb/desk/${desk}/layout/add_pane`, { kind: "taji.table", anchor_pane_id: anchor, position, props });
    return (said.pane_ids as number[])[0]!;
  };
  const right = of("watchlist");
  const t1 = await add(right, "below", 1);
  const t2 = await add(t1, "below", 2);
  await add(t2, "below", 3);
  await add(right, "below", 4);
  await add(await add(of("book"), "right", 5), "right", 6);
}

/** The desk's `taji.table` panes closed, as ⌘W closes them. */
async function closePanes(page: Page) {
  const layout = (await wire("GET", `/read/desk/${desk}/layout`)) as { panes: { paneId: number; kind: string }[] };
  for (const one of layout.panes.filter((pane) => pane.kind === "taji.table")) await wire("POST", `/verb/desk/${desk}/layout/close_pane`, { pane_id: one.paneId });
  await page.waitForFunction((table) => document.querySelectorAll(table).length === 0, TABLE, { timeout: WAIT });
}

const electron = createRequire(join(ROOT, "window/package.json"))("electron") as string;
const app = await within(_electron.launch({ executablePath: electron, args: [join(ROOT, "window")], chromiumSandbox: true, env: { ...process.env } as Record<string, string> }), 60_000, "Electron's launch");
try {
  const page = await within(app.firstWindow(), 60_000, "the first window");
  await page.waitForURL((u) => u.toString().startsWith(`${base}/app/`), { timeout: 60_000 });
  await page.locator(`${CHART} canvas[data-backend^="webg"]`).first().waitFor({ timeout: WAIT });
  await page.evaluate(ARM);
  line((await page.locator(TABLE).count()) === 0, `A: the desk holds no taji.table pane`);

  await round(page, 0.25);
  const a: Round = { pan: [], typing: [], open: [], qty: [] };
  const b: Round = { pan: [], typing: [], open: [], qty: [] };
  const into = (all: Round, one: Round) => (Object.keys(all) as (keyof Round)[]).forEach((key) => all[key].push(...one[key]));
  let drawn = 6;
  for (let r = 0; r < ROUNDS; r++) {
    if (r > 0) await closePanes(page);
    into(a, await round(page));
    await sixPanes();
    const now = await page
      .waitForFunction((table) => [...document.querySelectorAll(table)].filter((pane) => pane.querySelector(".stk-cell")).length === 6, TABLE, { timeout: WAIT })
      .then(() => 6, async () => page.locator(TABLE).filter({ has: page.locator(".stk-cell") }).count());
    drawn = Math.min(drawn, now);
    if (now !== 6) break;
    into(b, await round(page));
  }
  line(drawn === 6, `B: six taji.table panes over rank1 to rank6 draw their rows: ${drawn} of 6`);

  const measures: [string, keyof Round, string][] = [
    ["pan", "pan", `frame interval over ${ROUNDS} × ${PANS} one-pixel pans`],
    ["typing", "typing", `keydown to painted character in the symbol search, ${ROUNDS} × ${KEYS} keys`],
    ["ticket open", "open", `⇧T to the painted ticket, ${ROUNDS} × ${TICKETS} opens`],
    ["ticket quantity", "qty", `quantity Enter to its painted cost, ${ROUNDS} × ${TICKETS} edits`],
  ];
  // A GitHub macOS VM's pan p95 was A 18.8 ms, B 32.8 (one frame slipped) in one run and 19.0, 19.0 in the next; a Mac with a GPU's, 19.5 and 17.5.
  const untimed = process.platform === "linux" || !(await page.evaluate(async () => !!(await navigator.gpu?.requestAdapter())?.features.has("timestamp-query")));
  const slack = untimed ? 2 * [...a.pan].sort((x, y) => x - y)[Math.floor(a.pan.length / 2)]! : 0;
  for (const [name, key, what] of drawn === 6 ? measures : []) {
    const [pa, pb] = [p95(a[key]), p95(b[key])];
    const limit = pa + Math.max(pa * 0.1, 2) + slack;
    line(pb <= limit, `${name} p95 A ${fixed(pa)} ms, B ${fixed(pb)} ms, limit ${fixed(limit)} ms${slack ? `, two frames of it as frames are untimed here` : ""} (${what})`);
  }
} catch (e) {
  line(false, `the written row threw: ${String(e)}`);
} finally {
  await within(app.close(), 30_000, "Electron's close").catch(() => app.process().kill("SIGKILL"));
}
process.exit(failed);
