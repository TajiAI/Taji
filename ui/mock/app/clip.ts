// The README's motion: a reel of `clip-*` and other scenes (`scenes.ts`) played on the prod mock (`prod.ts`) in headless
// Chrome at 1440×900 and device scale 2, encoded to a gif by Pillow (`clipEncode.ts`). `REELS` names each: `hero`
// (`.github/hero.gif`), `canvas` (`.github/readme/canvas.gif`) and `backtest` (`.github/readme/backtest.gif`). Each step waits for the page to stand still (`play.ts`
// `quiet`, `eidrows.ts` `calmAnimations`), then a frame is shot and given its time. A reel adds two elements to a page: a
// drawn pointer, which glides to each control it presses and rings while it presses or holds, and a caption beside the
// Voice toggle while the ask is spoken, which a silent frame cannot show. A cut is a scene loaded fresh; the agent's turn
// reloads its scene with the chat so far (`?frames=`, kernel.ts `replayed`), as the mock replays a chat only when its stream
// opens. Remote Control is `clip-phone` on a second, touch page, which the encoder lays over the desktop's frame of that
// moment, dimmed. A `pageerror` or `console.error` fails the run before any file is written.
//
// A new reel is a function here over the helpers (`load`, `shot`, `glide`, `press`, `drag`, `over`, `head`, `sash`, `tick`,
// `framed`) and its row in `REELS`; `docs/contribute/media.md` is the method.
//
//   bun run mock/app/clip.ts <out.gif> [reel]      needs Chrome and uv on PATH (`uv run --with pillow`); reel: hero
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium, type Page } from "playwright-core";
import { encode } from "./clipEncode";
import { calmAnimations, seedRandoms } from "./eidrows";
import { play, quiet } from "./play";
import { serveProd } from "./prod";
import { CLIP_AGENT, CLIP_BACKTEST, clipTick, DESK, NOW, SCENES } from "./scenes";

const [out, reel = "hero"] = process.argv.slice(2);
const REELS: Record<string, () => Promise<void>> = { hero, canvas, backtest };
const run = REELS[reel];
if (!out || !run) throw new Error(`usage: clip.ts <out.gif> [${Object.keys(REELS).join("|")}]`);
const [W, H] = [1440, 900];
const CHART = `desk/${DESK}/chart`;
/** The microphone's level a frame while the ask is spoken: a voice about 0.1 with its pauses (the layer's gain is 6). */
const SPEECH = [0.09, 0.12, 0.1, 0.07, 0.11, 0.02, 0.01, 0.08, 0.13, 0.1, 0.06, 0.12, 0.09, 0.02, 0.1, 0.08];
/** Where the pointer rests between presses: the canvas's empty foot, left of the orb. */
const REST: Point = [560, 872];

type Point = [number, number];
const dir = mkdtempSync(join(tmpdir(), "taji-clip-"));
/** `phone` the phone's screenshot laid over `file`, the desktop's, `lift` how far it has risen (1: in place). */
const shots: { file: string; ms: number; phone?: string; lift?: number }[] = [];
const errors: string[] = [];
const chats = new Map<string, string>();
const { base, close } = await serveProd();
const browser = await chromium.launch({ channel: "chrome", headless: true });
const context = await browser.newContext({ viewport: { width: W, height: H }, deviceScaleFactor: 2, timezoneId: "America/Los_Angeles", reducedMotion: "reduce" });
await context.addInitScript(seedRandoms);
// `hasTouch` and `isMobile` turn `(pointer: coarse)` on, as an iPhone's (`reach.ts`).
const phoneContext = await browser.newContext({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 2, timezoneId: "America/Los_Angeles", reducedMotion: "reduce", hasTouch: true, isMobile: true });
await phoneContext.addInitScript(seedRandoms);
// By path: a glob would match the page's own `?frames=` address too.
await context.route((url) => url.pathname.startsWith("/app/frames/clip-"), (route) => route.fulfill({ contentType: "text/plain", body: chats.get(new URL(route.request().url()).pathname.split("/").pop()!)! }));
let page!: Page;
let at: Point = REST;
/** The desktop frame the phone's page is laid over while it is up. */
let under: string | null = null;
/** The window's border colour (`--line`), the phone's edge: read on the first load. */
let border = "";
/** The caption drawn beside the Voice toggle while set: its words, then the toggle's keys. */
let caption: [string, string] | null = null;

/** `id` loaded on a fresh page (a cut), or on this one with the chat's first `n` frames (`chat`), and played. */
async function load(id: string, chat?: [string, unknown][], into = context) {
  const scene = SCENES.find((one) => one.id === id)!;
  if (!chat) {
    page = await into.newPage();
    page.on("console", (m) => m.type() === "error" && errors.push(`${id} console.error ${m.text()}`));
    page.on("pageerror", (e) => errors.push(`${id} pageerror ${e.message.split("\n")[0]}`));
    await page.clock.setFixedTime(new Date(NOW * 1000));
  }
  let query = "";
  if (chat) {
    const name = `clip-${chats.size}.jsonl`;
    chats.set(name, chat.map(([event, data]) => JSON.stringify({ type: "agent", event, data })).join("\n"));
    query = `&frames=/app/frames/${name}`;
  }
  await page.goto(`${base}?scene=${id}${query}`, { waitUntil: "networkidle" });
  await play(page, scene);
  border ||= await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--line").trim());
  // A cut loses the pointer modality its predecessor's presses set (`sheet/main.tsx`); without it the page's focus draws a ring.
  await page.evaluate(() => (document.documentElement.dataset.input = "pointer"));
  if (!scene.touch) await page.mouse.move(...at);
}

async function settle() {
  await quiet(page);
  await page.evaluate(calmAnimations);
  await page.evaluate(() => document.fonts.ready.then(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))));
}

/** The page as it stands, the pointer drawn at `at` (ringed: a press) and the caption if set, held `ms`; the phone's, over `under` risen `lift`. */
async function shot(ms: number, o: { ring?: boolean; lift?: number } = {}) {
  await settle();
  await page.evaluate(
    ({ x, y, ring, caption }) => {
      let label = document.getElementById("clip-caption");
      const toggle = caption && document.querySelector('[data-eid="agent.voice"]');
      if (!toggle) label?.remove();
      else {
        if (!label) {
          label = document.createElement("div");
          label.id = "clip-caption";
          // 22px: the clip is read at about 0.6 of the page's size on GitHub.
          label.style.cssText =
            "position:fixed;z-index:2147483646;pointer-events:none;display:flex;align-items:center;gap:12px;white-space:nowrap;padding:12px 16px;border-radius:14px;" +
            "font:600 22px/1 system-ui;color:#fff;background:rgba(24,24,27,.94);border:1px solid rgba(255,255,255,.3);box-shadow:0 8px 28px rgba(0,0,0,.55)";
          label.append(document.createElement("span"), document.createElement("span"));
          (label.lastChild as HTMLElement).style.cssText = "padding:5px 8px;border-radius:7px;border:1px solid rgba(255,255,255,.35);color:rgba(255,255,255,.85);font-weight:500";
          document.documentElement.append(label);
        }
        [label.firstChild!.textContent, label.lastChild!.textContent] = caption!;
        const [box, own] = [toggle.getBoundingClientRect(), label.getBoundingClientRect()];
        // Beside the toggle, clear of the composer and the conversation.
        label.style.left = `${Math.round(box.right + 22)}px`;
        label.style.top = `${Math.round(box.top + box.height / 2 - own.height / 2)}px`;
      }
      let pointer = document.getElementById("clip-pointer");
      if (!pointer) {
        pointer = document.createElement("div");
        pointer.id = "clip-pointer";
        pointer.style.cssText = "position:fixed;left:0;top:0;z-index:2147483647;pointer-events:none";
        pointer.innerHTML =
          '<div class="ring" style="position:absolute;left:-17px;top:-17px;width:34px;height:34px;border-radius:50%;border:2px solid rgba(255,255,255,.9);background:rgba(255,255,255,.18)"></div>' +
          '<svg width="22" height="28" viewBox="0 0 22 28" style="position:absolute;left:-2px;top:-2px"><path d="M2 2 L2 22 L7.5 17 L11 25.5 L14.5 24 L11 15.5 L18.5 15.5 Z" fill="#111" stroke="#fff" stroke-width="1.6" stroke-linejoin="round"/></svg>';
        document.documentElement.append(pointer);
      }
      pointer.style.transform = `translate(${x}px, ${y}px)`;
      (pointer.querySelector(".ring") as HTMLElement).style.display = ring ? "block" : "none";
    },
    { x: at[0], y: at[1], ring: !!o.ring, caption },
  );
  const file = `f${String(shots.length).padStart(4, "0")}.png`;
  await page.screenshot({ path: join(dir, file) });
  shots.push(under === null ? { file, ms } : { file: under, phone: file, lift: o.lift ?? 1, ms });
}

/** The pointer glides to `to` over `steps` frames, the desktop's mouse with it. */
async function glide(to: Point, steps = 4, ms = 40) {
  const from = at;
  for (let i = 1; i <= steps; i++) {
    const t = i / steps;
    const ease = t * t * (3 - 2 * t);
    at = [Math.round(from[0] + (to[0] - from[0]) * ease), Math.round(from[1] + (to[1] - from[1]) * ease)];
    // A finger hovers nothing: on the phone only the drawn pointer moves.
    if (under === null) await page.mouse.move(...at);
    await shot(ms);
  }
}

async function centre(target: string | ReturnType<Page["locator"]>): Promise<Point> {
  const box = (await (typeof target === "string" ? page.locator(target).first() : target).boundingBox())!;
  return [Math.round(box.x + box.width / 2), Math.round(box.y + box.height / 2)];
}

/** Glides to `target`, rings, presses it. */
async function press(target: string | ReturnType<Page["locator"]>) {
  await glide(await centre(target));
  await shot(160, { ring: true });
  // The phone's page is a touch screen.
  if (under === null) await page.mouse.click(...at);
  else await page.touchscreen.tap(...at);
}

/** `from` (a control, or a point) pressed and held, dragged to `to` over `steps` eased frames and released: the window's drop
 *  preview, or a sash's line, in the frames between. */
async function drag(from: string | ReturnType<Page["locator"]> | Point, to: Point, steps = 5, ms = 60) {
  await glide(Array.isArray(from) ? from : await centre(from));
  await shot(120, { ring: true });
  await page.mouse.down();
  const start = at;
  for (let i = 1; i <= steps; i++) {
    const t = i / steps;
    const ease = t * t * (3 - 2 * t);
    at = [Math.round(start[0] + (to[0] - start[0]) * ease), Math.round(start[1] + (to[1] - start[1]) * ease)];
    await page.mouse.move(...at, { steps: 2 });
    await shot(ms, { ring: true });
  }
  await page.mouse.up();
}

type Zone = "tab" | "left" | "right" | "above" | "below";
/** A point in `zone` of the pane showing `kind` (`layout.ts` `zoneAt`): its head's band, an outer third, or a half. */
async function over(kind: string, zone: Zone): Promise<Point> {
  const b = (await page.locator(`[data-eid="pane"][data-kind="${kind}"]`).first().boundingBox())!;
  const [fx, fy] = { tab: [0.5, 0], left: [1 / 6, 0.5], right: [5 / 6, 0.5], above: [0.5, 0.25], below: [0.5, 0.75] }[zone];
  return [Math.round(b.x + b.width * fx), zone === "tab" ? Math.round(b.y + 12) : Math.round(b.y + b.height * fy)];
}

/** The bare middle of the head of the pane showing `kind`: where a press drags the pane. */
async function head(kind: string): Promise<Point> {
  const b = (await page.locator(`[data-eid="pane"][data-kind="${kind}"] [data-eid="pane.head"]`).first().boundingBox())!;
  return [Math.round(b.x + b.width * 0.6), Math.round(b.y + b.height / 2)];
}

/** A point on the longest sash between left and right (`row`) or above and below: the one that splits the most of the desk.
 *  Three quarters along, clear of a sash that meets its middle. */
async function sash(dir: "row" | "col"): Promise<Point> {
  const all = page.locator(`[data-eid^="split."][aria-orientation="${dir === "row" ? "vertical" : "horizontal"}"]`);
  const boxes = (await Promise.all((await all.all()).map((one) => one.boundingBox()))).filter((b) => b !== null);
  const b = boxes.reduce((a, c) => ((dir === "row" ? c.height > a.height : c.width > a.width) ? c : a));
  return dir === "row" ? [Math.round(b.x + b.width / 2), Math.round(b.y + b.height * 0.75)] : [Math.round(b.x + b.width * 0.75), Math.round(b.y + b.height / 2)];
}

/** Ticks run so far: the next is `clipTick(ticks + 1)`, tick 0 the scenes' own state. Every pane and page shows `clipTick(ticks)`. */
let ticks = 0;
/**
 * The next tick (or `at`, again), one price on every pane: each chart's last bar (on SPY at `timeframes`, the first chart's
 * first) to it, its high and low widened to hold it; the ladder's book and a print (`__ticks`), the day (`__quote`), the
 * position's mark and P&L, and the chain rewritten and framed `changed` on `get/chains`, as the kernel frames a chain read
 * landing (`kernel.rs`), which the pane rereads. A pane added since the last tick, or a page loaded at tick 0, is brought
 * to the tick with `at = ticks`.
 */
const tick = (timeframes: string[], at = ++ticks) =>
  page.evaluate(
    async ({ next, timeframes, chart }) => {
      type Bar = { t: number; o: number; h: number; l: number; c: number; v: number };
      const w = window as unknown as {
        __tree: Record<string, unknown>;
        __bar: (frame: object) => void;
        __ticks: (product: string, symbol: string, rows: object[]) => Promise<void>;
        __quote: (symbol: string, patch: object) => void;
        __push: (event: string, data: unknown) => void;
      };
      const c = next.price;
      for (const [n, timeframe] of timeframes.entries()) {
        const last = (w.__tree[`${chart}/${n + 1}/series`] as { rows: Bar[] }).rows.at(-1)!;
        w.__bar({ symbol: "SPY", timeframe, t: last.t, o: last.o, h: Math.max(last.h, c), l: Math.min(last.l, c), c, v: last.v + 100, closed: false });
      }
      // Framed before the shot: a book still in flight leaves the ladder a tick behind run to run.
      await Promise.all([w.__ticks("depth", "SPY", next.depth), w.__ticks("trades", "SPY", [next.print])]);
      w.__quote("SPY", next.day);
      Object.assign(w.__tree, next.chain, next.account);
      for (const path of ["get/chains", ...Object.keys(next.account)]) w.__push("changed", { path });
    },
    { next: clipTick(at), timeframes, chart: CHART },
  );

/** Nodes written into the mock's tree and framed `changed`, as the kernel frames a change. */
const framed = (nodes: Record<string, unknown>) =>
  page.evaluate((nodes) => {
    const w = window as unknown as { __tree: Record<string, unknown>; __push: (event: string, data: unknown) => void };
    for (const [path, node] of Object.entries(nodes)) {
      w.__tree[path] = node;
      w.__push("changed", { path });
    }
  }, nodes);

/** The README's clip: link, panes, agent, phone. */
async function hero() {
  // A. Link: Robinhood Agentic's Link opens its brief; Continue goes to Robinhood's own sign-in, never shown; cut to it linked.
  at = [780, 250];
  await load("clip-link");
  await shot(900);
  await press('[data-eid="first.robinhood-agentic.robinhood-agentic"]');
  const sheet = page.frameLocator("iframe.mock-sheet");
  await sheet.getByRole("button", { name: "Continue" }).waitFor();
  await shot(1300);
  await press(sheet.getByRole("button", { name: "Continue" }));
  await load("clip-linked");
  await shot(1700);

  // B. Live chart: SPY 5m off Robinhood, its last bar ticking.
  at = REST;
  await load("clip-desk");
  await shot(800);
  for (let k = 0; k < 4; k++) {
    await tick(["5m"]);
    await shot(450);
  }

  // C. Panes: the Chart card (then its interval to 1 hour), the Option chain dropped under the first chart, the Ladder right of
  // the second; then resized and moved.
  const allPanes = page.getByRole("button", { name: "All panes", exact: true });
  await press(allPanes);
  await shot(500);
  await press('[data-eid="gallery.card.chart"]');
  await shot(500);
  await press(allPanes);
  await shot(250);
  await press('[data-eid="w.2.interval"]');
  await shot(350);
  await press(page.getByText("1 hour", { exact: true }));
  // Settled first: the layout framed while the switch's bars land leaves the chart on another range run to run.
  await settle();
  // The kernel's `set_timeframe` names the pane's new interval in the layout too; the mock's writes only the view.
  await page.evaluate((path) => {
    const w = window as unknown as { __tree: Record<string, { panes: { paneId: number; timeframe?: string }[] }>; __push: (event: string, data: unknown) => void };
    const layout = w.__tree[path]!;
    w.__tree[path] = { ...layout, panes: layout.panes.map((pane) => (pane.paneId === 2 ? { ...pane, timeframe: "1h" } : pane)) };
    w.__push("changed", { path });
  }, `desk/${DESK}/layout`);
  await tick(["5m", "1h"], ticks);
  await shot(450);
  await press(allPanes);
  await shot(250);
  await drag('[data-eid="gallery.card.chain"]', [345, 700]);
  await tick(["5m", "1h"], ticks);
  await shot(500);
  await press(allPanes);
  await shot(250);
  await drag('[data-eid="gallery.card.ladder"]', [1250, 450]);
  await tick(["5m", "1h"], ticks);
  await shot(400);
  // Rearranged: the ladder dragged by its head beside the chain, then the sash between the columns dragged to widen the left one.
  await drag(await head("ladder"), await over("chain", "right"), 8, 40);
  await tick(["5m", "1h"], ticks);
  await shot(400);
  const [x, y] = await sash("row");
  await drag([x, y], [x + 120, y], 6, 40);
  await tick(["5m", "1h"]);
  await shot(500);
  await glide(REST);
  for (let k = 0; k < 7; k++) {
    await tick(["5m", "1h"]);
    await shot(250);
  }

  // D. Agent: the orb, voice on and the ask spoken, the read, the zone, the order waiting on its approval, approved on the
  // phone; then the working limit and the reply. Each step that reloads or pushes ticks too, so the panes move behind it.
  const both = ["5m", "1h"];
  const frames = CLIP_AGENT.frames;
  await load("clip-agent");
  await tick(both);
  await shot(500);
  await press('[data-eid="prompt.orb"]');
  await shot(400);
  // The toggle's bars follow the level only where motion is allowed (`agent.css`); the transitions land before a shot.
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await press('[data-eid="agent.voice"]');
  caption = ["Talk to Taji", "⌘⇧V"];
  await shot(400);
  for (const level of [...SPEECH, 0.01]) {
    await page.evaluate((level) => (window as unknown as { __voice: (say: unknown) => void }).__voice(["level", level, 0]), level);
    await shot(level === 0.01 ? 300 : 120);
  }
  // Voice stays on through the turn: `clip-voiced` presses the toggle as it loads.
  const turn = async (chat: [string, unknown][], nodes: Record<string, unknown>, ms: number) => {
    await load("clip-voiced", chat);
    await framed(nodes);
    await tick(both);
    await shot(ms);
  };
  await turn(frames.slice(0, 2), {}, 900);
  caption = null;
  await turn(frames.slice(0, 3), {}, 500);
  await turn(frames.slice(0, 4), {}, 400);
  await turn(frames.slice(0, 5), CLIP_AGENT.zone, 1000);
  await turn(frames.slice(0, 6), { ...CLIP_AGENT.zone, ...CLIP_AGENT.approval }, 1300);

  // Remote Control: the same desk on the phone rises over the desktop, the approval opened and approved there; it drops away.
  const desktop = page;
  const [left, rest] = [at, [330, 640] as Point];
  under = shots.at(-1)!.file;
  at = rest;
  await load("clip-phone", undefined, phoneContext);
  await tick(both, ticks);
  for (const lift of [0.25, 0.5, 0.75]) await shot(50, { lift });
  await shot(600);
  // The orb opens the conversation sheet with the approval docked in it; the chip's column would lie over the chart's legend.
  await press('[data-eid="ph.orb"]');
  await shot(1000);
  await press(page.getByRole("button", { name: "Approve", exact: true }));
  await page.waitForFunction(() => (window as unknown as { __tree: { approvals: { state: string }[] } }).__tree.approvals.every((row) => row.state !== "pending"));
  const approvals = await page.evaluate(() => (window as unknown as { __tree: Record<string, unknown> }).__tree.approvals);
  await framed(CLIP_AGENT.working);
  await glide(rest);
  await shot(1000);
  for (const lift of [0.75, 0.5, 0.25]) await shot(50, { lift });
  await page.close();
  [page, under, at] = [desktop, null, left];
  await framed({ approvals, ...CLIP_AGENT.working });
  await tick(both);
  await glide(REST);
  await shot(900);
  // The reply streams as the agent sends it: a chunk of four words a frame.
  const [event, data] = frames[7]! as [string, { update: { content: { text: string } } }];
  const words = data.update.content.text.split(/(?<= )/);
  const chunks = Array.from({ length: Math.ceil(words.length / 4) }, (_, k): [string, unknown] => [event, { ...data, update: { ...data.update, content: { type: "text", text: words.slice(k * 4, k * 4 + 4).join("") } } }]);
  const placed = { ...CLIP_AGENT.zone, ...CLIP_AGENT.working };
  for (let n = 1; n <= chunks.length; n++) await turn([...frames.slice(0, 7), ...chunks.slice(0, n)], placed, 140);

  // E. Hold: the turn done.
  await turn([...frames.slice(0, 7), ...chunks, ...frames.slice(8)], placed, 2500);
}

/** The canvas reel: one SPY chart becomes a desk. The chain from the gallery beside it, the chart dragged by its head to
 *  swap places with it, the ladder found by search and dropped under the chart, the sash dragged to widen the chart's column,
 *  Positions and orders stacked as a tab on the chain and its tab pressed; the panes tick throughout. */
async function canvas() {
  const five = ["5m"];
  at = REST;
  await load("clip-desk");
  const allPanes = page.getByRole("button", { name: "All panes", exact: true });
  await shot(900);
  await tick(five);
  await shot(400);
  await press(allPanes);
  await shot(500);
  await drag('[data-eid="gallery.card.chain"]', await over("chart", "right"), 8, 40);
  await tick(five, ticks);
  await shot(700);
  await drag(await head("chart"), await over("chain", "right"), 10, 40);
  await tick(five, ticks);
  await shot(700);
  await press(allPanes);
  await shot(250);
  for (const letter of "lad") {
    await page.keyboard.type(letter);
    await shot(90);
  }
  await shot(300);
  await drag('[data-eid="gallery.card.ladder"]', await over("chart", "below"), 8, 40);
  await tick(five, ticks);
  await shot(700);
  const [x, y] = await sash("row");
  await drag([x, y], [x - 180, y], 8, 40);
  await tick(five);
  await shot(700);
  await press(allPanes);
  await shot(250);
  await drag('[data-eid="gallery.card.book"]', await over("chain", "tab"), 8, 40);
  await tick(five, ticks);
  await shot(500);
  await press(page.locator('[data-eid="pane.tab"]').filter({ hasText: "Positions and orders" }));
  await tick(five);
  await shot(900);
  await glide(REST);
  for (let k = 0; k < 6; k++) {
    await tick(five);
    await shot(300);
  }
}

/** The backtest reel: the ask typed into the agent's float over one daily SPY chart, the point-in-time read, the modest result,
 *  then SMA 200 on the chart and its alert landing as the agent's calls complete. */
async function backtest() {
  const b = CLIP_BACKTEST;
  const day = ["D"];
  at = REST;
  await load("clip-backtest");
  await tick(day);
  // A clip's first frame is palette-quantised alone and prints its text rough; a moment, then the pointer's move repaints it.
  await shot(80);
  await press(page.getByRole("combobox", { name: "Message input" }));
  await shot(1300);

  // The ask typed a few words at a time, then sent.
  for (const words of b.ask.match(/(?:\S+\s*){1,3}/g)!) {
    await page.keyboard.type(words);
    await shot(110);
  }
  await shot(250);
  await press(page.getByRole("button", { name: "Send message", exact: true }));
  // The sent draft's clearing reaches the settings before the next page loads.
  await page.waitForTimeout(600);

  // Each turn reloads the float with the chat so far and lands what the calls made: SMA 200 through the mock's `add_indicator`
  // verb, as the agent's call posts it, and the alert's nodes. A streamed text goes a few words, or a table row, a frame.
  const turn = async (chat: [string, unknown][], nodes: Record<string, unknown>, ms: number, sma = false) => {
    await load("clip-backtest", chat);
    if (sma) await page.evaluate((path) => fetch(path, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ definition: "sma@1", params: { period: 200 } }) }), `/verb/desk/${DESK}/chart/1/add_indicator`);
    await framed(nodes);
    await tick(day);
    await shot(ms);
  };
  const pieces = (text: string) => text.split(/(?<=\n)/).flatMap((line) => (line.startsWith("|") ? [line] : (line.match(/(?:\S+\s*){1,5}/g) ?? [line])));
  const stream = async (before: [string, unknown][], text: string, nodes: Record<string, unknown>, each: number, hold: number, sma = false) => {
    const all = pieces(text).map(b.say);
    for (let n = 1; n <= all.length; n++) await turn([...before, ...all.slice(0, n)], nodes, n === all.length ? hold : each, sma);
    return all;
  };
  const prompt: [string, unknown] = ["prompt", { text: b.ask, mentions: [], images: [] }];
  await turn([prompt], {}, 600);
  const lead = await stream([prompt], b.lead, {}, 110, 500);
  const read = [prompt, ...lead];
  await turn([...read, b.calls.read[0]!], {}, 700);
  const answered = [...read, ...b.calls.read];
  await turn(answered, {}, 500);
  const answer = await stream(answered, b.answer, {}, 130, 900);
  const asked = [...answered, ...answer];
  await turn([...asked, b.calls.sma[0]!], {}, 600);
  await turn([...asked, ...b.calls.sma], {}, 1100, true);
  await turn([...asked, ...b.calls.sma, b.calls.alert[0]!], {}, 600, true);
  const placed = [...asked, ...b.calls.sma, ...b.calls.alert];
  await turn(placed, b.alert, 700, true);
  await turn([...placed, b.calls.pane[0]!], b.alert, 500, true);
  const opened = [...placed, ...b.calls.pane];
  const landed = { ...b.alert, ...b.pane };
  await turn(opened, landed, 1500, true);
  const tail = await stream(opened, b.tail, landed, 130, 130, true);
  // Hold: the turn done.
  await turn([...opened, ...tail, ["done", { stopReason: "end_turn" }]], landed, 2500, true);
}

try {
  try {
    await run();
  } finally {
    await browser.close();
    await close();
  }
  if (errors.length) throw new Error([...new Set(errors)].join("\n"));
  writeFileSync(join(dir, "shots.json"), JSON.stringify(shots));
  if (encode(dir, out, border) !== 0) throw new Error("the encode failed");
  console.log(`${out}: ${shots.length} frames, ${shots.reduce((sum, one) => sum + one.ms, 0)} ms`);
} finally {
  rmSync(dir, { recursive: true, force: true });
}
