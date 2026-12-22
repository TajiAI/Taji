// `pane_gate.sh`'s fork rows, in Taji's own window (`window/`, attached to the gate's second kernel: samplefeed linked,
// its clock standing), every write and layout verb through the wire on `GATE_TOKEN`: `write {from: "ticket"}` is
// `403 not_forkable` naming trade actions; `write {from: "chain", base: null}` seats `gatechain@1`, its version's `from`
// `chain@<12 hex>`, and the catalog reads `chain` forkable and `ticket` not; Taji's chain pane and `gatechain`'s, side
// by side at one size under charts on SPY, both tables scrolled to the top, draw equal `options.table` text,
// underlying and spot, the fork's logo image loaded; the two tables, captured by Electron's `capturePage` in main and
// cropped from their top-left to their common size, differ by more than 2/255 in a channel in at most 0.5% of pixels
// (both captures kept under `FORK_SHOTS` when not); a real click on a row's Bid in the fork (its `[ui] trades`) stages a
// draft on a paper (not live) account whose ticket's `actor` is `{pane: {plugin: "gatechain", version: "1", written: true}}`
// on the wire, and the pane says "Staged in your ticket"; and `gatechain`'s `read/plugins` row reads `upstream.diverged: false`.
// Closing the window quits Taji. Each check one `PASS|FAIL  <words>` line.
//
//   bun walk/frame/fork.ts <base url> <desk>   (env TAJI_WIRE, TAJI_STATE_DIR, TAJI_BIN, GATE_TOKEN, FORK_SHOTS)
import { mkdirSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { _electron, type ElectronApplication, type Frame, type Locator, type Page } from "playwright-core";
import { within } from "../within";

const [base, desk] = process.argv.slice(2) as [string, string];
const { GATE_TOKEN: TOKEN = "", FORK_SHOTS: SHOTS = "" } = process.env;
const ROOT = join(import.meta.dir, "../../..");
const WAIT = 30_000;
/** A write lays the checkers from npm on a fresh state. */
const WRITE_MS = 600_000;
/** The share of the tables' pixels that may differ. */
const BOUND = 0.005;
/** A channel's step, of 255, past which a pixel differs: the window and a frame's process round a translucent fill's
 *  blend each its own way, a step apart. */
const STEP = 2;
const FORK = "gatechain";
const FRAME = `.pane[data-kind="${FORK}.chain"] iframe.framed[src*="/plugin/${FORK}/frame"]`;

let failed = 0;
const line = (ok: boolean, words: string) => {
  if (!ok) failed++;
  console.log(`${ok ? "PASS" : "FAIL"}  ${words}`);
};

async function call(path: string, body?: unknown) {
  const r = await fetch(`${base}${path}`, {
    method: body === undefined ? "GET" : "POST",
    headers: { "x-taji-token": TOKEN, "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  return { status: r.status, body: (await r.json().catch(() => null)) as Record<string, unknown> | null };
}
const said = (answer: { status: number; body: unknown }) => `${answer.status} ${JSON.stringify(answer.body).slice(0, 400)}`;

/** The fork's frame once its table holds a strike row, else null at `WAIT`. */
async function forkFrame(page: Page): Promise<Frame | null> {
  for (const end = Date.now() + WAIT; Date.now() < end; await page.waitForTimeout(100)) {
    const frame = await (await page.$(FRAME))?.contentFrame().catch(() => null);
    if (frame && (await frame.$('[data-eid="options.table"] [data-eid="options.row"]').catch(() => null))) return frame;
  }
  return null;
}

/** A chain's table scrolled to the top. */
const top = (root: Locator) => root.evaluate((el) => void (el.querySelector<HTMLElement>('[data-eid="options.table"]')!.scrollTop = 0));
/** What a chain draws, read in its own document: its table's text, its head's underlying and spot, and whether its logo's
 *  image loaded. */
const drawn = (root: Locator) =>
  root.evaluate((el) => {
    const table = el.querySelector<HTMLElement>('[data-eid="options.table"]')!;
    const text = (selector: string) => el.querySelector<HTMLElement>(selector)?.innerText ?? null;
    return {
      // `innerText` leaves out the rows `content-visibility` skips, more of them in the fork's small frame.
      table: table.textContent!,
      underlying: text('[data-eid="options.underlying"]'),
      spot: text(".ox-quote"),
      logo: el.querySelector('[data-eid="options.underlying"] .logo img[data-loaded]') !== null,
    };
  });

type Rect = { x: number; y: number; width: number; height: number };
/** The window's pixels in each of `rects` (page coordinates), captured in main, cropped from their top-left to their
 *  common size; how many of them differ by more than `step` in a channel and by any, of how many, and each crop as PNG. */
const compare = (app: ElectronApplication, rects: Rect[], step: number) =>
  app.evaluate(async ({ BrowserWindow }, [rects, step]) => {
    const contents = BrowserWindow.getAllWindows()[0]!.webContents;
    const shots = await Promise.all(rects.map((r) => contents.capturePage({ x: Math.round(r.x), y: Math.round(r.y), width: Math.floor(r.width), height: Math.floor(r.height) })));
    const sizes = shots.map((one) => one.getSize());
    const width = Math.min(...sizes.map((one) => one.width));
    const height = Math.min(...sizes.map((one) => one.height));
    const crops = shots.map((one) => one.crop({ x: 0, y: 0, width, height }));
    const [a, b] = crops.map((one) => one.toBitmap());
    let differ = 0;
    let any = 0;
    for (let i = 0; i < width * height * 4; i += 4) {
      const most = Math.max(Math.abs(a![i]! - b![i]!), Math.abs(a![i + 1]! - b![i + 1]!), Math.abs(a![i + 2]! - b![i + 2]!));
      if (most > step) differ++;
      if (most > 0) any++;
    }
    return { differ, any, of: width * height, width, height, pngs: crops.map((one) => one.toPNG().toString("base64")) };
  }, [rects, step] as const);

const electron = createRequire(join(ROOT, "window/package.json"))("electron") as string;
const app = await within(_electron.launch({ executablePath: electron, args: [join(ROOT, "window")], chromiumSandbox: true, env: { ...process.env } as Record<string, string> }), 60_000, "Electron's launch");
try {
  const page = await within(app.firstWindow(), 60_000, "the first window");
  await page.waitForURL((u) => u.toString().startsWith(`${base}/app/`), { timeout: 60_000 });
  await page.waitForSelector('[data-eid="toolbar.layouts"]', { timeout: WAIT });
  const trading: string[] = [];
  page.on("request", (request) => void (request.url().includes("/verb/trading/") && trading.push(request.url())));

  const ticket = await call(`/verb/plugins/gateticket/write`, { base: null, from: "ticket", files: [], note: "a fork of the ticket" });
  line(
    ticket.status === 403 && ticket.body?.error === "not_forkable" && /trade actions/.test(String(ticket.body?.reason)),
    `write {from: "ticket"} is refused, naming trade actions: ${said(ticket)}`,
  );

  const forked = await within(call(`/verb/plugins/${FORK}/write`, { base: null, from: "chain", files: [], note: "the gate's fork" }), WRITE_MS, `${FORK}'s write`);
  const versions = await call(`/read/plugins/${FORK}/versions`);
  const from = String((versions.body?.versions as { from?: string }[] | undefined)?.[0]?.from);
  const [chainRow, ticketRow] = await Promise.all([call("/read/catalog/pane/chain"), call("/read/catalog/pane/ticket")]);
  line(
    forked.status === 200 && forked.body?.name === `${FORK}@1` && /^chain@[0-9a-f]{12}$/.test(from) && chainRow.body?.forkable === true && ticketRow.body?.forkable === false,
    `write {from: "chain", base: null} seats ${FORK}@1 from chain@<12 hex>, and the catalog reads chain forkable, ticket not: write ${said(forked)}, its version's from ${from}, chain ${chainRow.status} forkable ${chainRow.body?.forkable}, ticket ${ticketRow.status} forkable ${ticketRow.body?.forkable}`,
  );

  // A new layout in quarters, charts on SPY above, Taji's chain and the fork below at one size, in a window large enough
  // for the tables to show many rows.
  await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.setContentSize(1600, 1100));
  const SPY = "equity:SPY";
  const laid = await call(`/verb/desk/${desk}/layouts/add`, {
    name: "Fork",
    preset: "quad_grid",
    panes: [{ slot: 0, symbol: SPY }, { slot: 1, symbol: SPY }, { slot: 2, kind: "chain" }, { slot: 3, kind: `${FORK}.chain` }],
  });
  const ours = page.locator('.pane[data-kind="chain"] .ox');
  await page.locator('.pane[data-kind="chain"] [data-eid="options.table"] [data-eid="options.row"]').first().waitFor({ timeout: WAIT }).catch(() => null);
  const frame = await forkFrame(page);
  if (!frame) {
    const shown = await (await page.$(FRAME))?.contentFrame().then((f) => f?.locator("body").innerText({ timeout: 2000 })).catch(() => null);
    throw new Error(`the fork drew no strike row: layouts/add ${said(laid)}, its frame shows ${JSON.stringify(shown ?? "no frame")}`);
  }
  const theirs = frame.locator(".ox");
  // The logo loads lazily, and both tables centre their spot once read: let both settle before reading.
  await frame.waitForSelector('[data-eid="options.underlying"] .logo img[data-loaded]', { timeout: WAIT }).catch(() => null);
  await page.mouse.move(0, 0);
  await page.waitForTimeout(1000);
  await top(ours);
  await top(theirs);
  // Scrolled, an overlay scrollbar shows, then fades.
  await page.waitForTimeout(3000);
  const [a, b] = [await drawn(ours), await drawn(theirs)];
  const parts = [...a.table].findIndex((c, i) => c !== b.table[i]);
  const widths = [await ours.boundingBox(), await theirs.boundingBox()].map((box) => Math.round(box?.width ?? 0));
  line(
    a.table === b.table && a.table.length > 0 && a.underlying === b.underlying && a.spot === b.spot && b.logo && widths[0] === widths[1],
    `Taji's chain and ${FORK}'s on SPY at one width (${widths.join(" and ")} px) draw one table, underlying and spot, the fork's logo loaded: tables ${a.table === b.table ? `equal, ${a.table.length} characters` : `differ at ${parts} of ${a.table.length} and ${b.table.length} characters: ${JSON.stringify(a.table.slice(Math.max(0, parts - 40), parts + 80))} and ${JSON.stringify(b.table.slice(Math.max(0, parts - 40), parts + 80))}`}, underlying ${a.underlying} and ${b.underlying}, spot ${a.spot} and ${b.spot}, logo ${a.logo ? "loaded" : "not loaded"} in Taji's and ${b.logo ? "loaded" : "not loaded"} in the fork's`,
  );

  const boxes = [await page.locator('.pane[data-kind="chain"] [data-eid="options.table"]').boundingBox(), await frame.locator('[data-eid="options.table"]').boundingBox()];
  if (!boxes[0] || !boxes[1]) throw new Error(`no table box: ${JSON.stringify(boxes)}`);
  // The conversation's orb lies over the lower right table; two frames on, it is off the window's pixels too.
  await page.evaluate(() => {
    document.querySelector<HTMLElement>(".prompt")?.style.setProperty("opacity", "0");
    return new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
  });
  const picture = await compare(app, boxes as Rect[], STEP);
  const share = picture.differ / picture.of;
  const kept = share <= BOUND || !SHOTS ? "" : `, both kept under ${SHOTS}`;
  if (kept) mkdirSync(SHOTS, { recursive: true });
  if (kept) picture.pngs.forEach((png, i) => writeFileSync(join(SHOTS, `${["chain", FORK][i]}.png`), Buffer.from(png, "base64")));
  line(
    share <= BOUND,
    `the two tables, captured at ${boxes.map((box) => `${box!.x.toFixed(1)},${box!.y.toFixed(1)} ${box!.width.toFixed(1)}x${box!.height.toFixed(1)}`).join(" and ")}, cropped to ${picture.width}x${picture.height} device px, differ by more than ${STEP}/255 in ${picture.differ} of ${picture.of} pixels, ${(share * 100).toFixed(3)}% (at most ${BOUND * 100}%), by any step in ${picture.any}${kept}`,
  );

  // A row's Bid, clicked for real in the fork's frame: it stages a one-leg draft on the paper account the pane picks.
  const accounts = ((await call("/read/link")).body?.accounts ?? []) as { id: string; live: boolean; classes: string[] }[];
  const bid = frame.locator('[data-eid="options.bid"]:not([disabled])').first();
  const sold = await bid.getAttribute("data-occ", { timeout: WAIT }).catch(() => null);
  await bid.click({ timeout: WAIT });
  let face: { account: string; actor: unknown } | undefined;
  for (const end = Date.now() + WAIT; Date.now() < end && !face; await page.waitForTimeout(250)) {
    for (const one of accounts) {
      const ticket = await call(`/read/trading/${one.id}/ticket`);
      const actor = ticket.body?.actor as { pane?: { plugin?: string } } | null | undefined;
      if (actor?.pane?.plugin === FORK) face = { account: one.id, actor };
    }
  }
  const live = accounts.find((one) => one.id === face?.account)?.live;
  const note = await frame.locator(".ox-said").innerText({ timeout: WAIT }).catch(() => "no line");
  const pane = (face?.actor as { pane?: { plugin?: string; version?: string; written?: boolean } } | undefined)?.pane;
  line(
    sold !== null && live === false && pane?.plugin === FORK && pane.version === "1" && pane.written === true && note === "Staged in your ticket" && trading.some((url) => url.endsWith(`/verb/trading/${face?.account}/draft/stage`)),
    `a real click on ${sold}'s Bid in the fork stages a draft on a paper account whose face's actor is the fork's pane, and the pane says "Staged in your ticket": account ${face?.account ?? "none"} (${live === undefined ? "no row" : live ? "live" : "paper"}), its ticket's actor ${JSON.stringify(face?.actor ?? null)}, the pane says ${JSON.stringify(note)}, requests ${trading.join(" ") || "none"}; accounts ${accounts.map((one) => `${one.id}${one.live ? " live" : ""} [${one.classes.join(",")}]`).join("; ")}`,
  );

  const rows = await call("/read/plugins");
  const row = (rows.body as unknown as { id: string; written?: { upstream?: { diverged?: boolean; from?: string; now?: string } | null } }[] | undefined)?.find((one) => one.id === FORK);
  const upstream = row?.written?.upstream;
  line(upstream?.diverged === false && upstream.from === from, `${FORK}'s read/plugins row reads upstream.diverged false: ${JSON.stringify(upstream)}`);
} catch (e) {
  line(false, `the fork rows threw: ${String(e)}`);
} finally {
  await within(app.close(), 30_000, "Electron's close").catch(() => app.process().kill("SIGKILL"));
}
process.exit(failed);
