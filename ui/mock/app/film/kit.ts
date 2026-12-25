// The recorder's helpers (`film.ts` is its CLI): a chapter module composes its reel of these. Headed Chrome (canvases and
// WebGPU on the GPU) at 1440×900 and device scale 2. Film time is frames at 120 a second, stepped, not real: once a chapter
// rolls, the page's clock stands still (`reel.ts` `filmClock`), and when every actor (the reel, each `spawn`ed chain) waits on
// film time, the page steps 1/120 s and is captured, whatever the machine's speed. A `load` is a cut to a new page, loaded off
// camera on its free clock. The mock streams an agent's answer a few words a frame (`kernel.ts` `__agentPace`); a chapter's
// own turn is frames it times itself (`agent`). A `pageerror` or `console.error` fails the run before any file is written.
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { type Browser, type BrowserContext, type CDPSession, chromium, type Locator, type Page } from "playwright-core";
import type { components } from "@taji/wire";
import { pinHost } from "../eidrows";
import { HANG_MS, loaded, play, quiet } from "../play";
import { drawPointer, filmClock, frameNodes } from "../reel";
import { newestTakeaway, TAKEAWAY_AT, TAKEAWAY_UNSET } from "../kernel";
import { NOW, type Scene, SCENES } from "../scenes";
import type { FilmState } from "../site/film/state";
import type { Frame } from "../site";

export type Point = [number, number];
type Box = { x: number; y: number; width: number; height: number };

let dir = "";
export const FPS = 120;
/** The last frame captured, by index: film time is `frame / FPS`. */
let frame = -1;
/** Wall ms spent stepping and capturing. */
let wall = 0;
/** The landing film's chapters, by index: the marks file holds one entry for each. */
const CHAPTERS = 6;
const marks: ({ name: string; at: number } | null)[] = Array(CHAPTERS).fill(null);
/** The chapter `mark` named, started by the next `load`'s roll. */
let next: { n: number; name: string } | undefined;
/** The camera's cues for post (M5): `box` the window rect (CSS px) to frame, null to frame the whole window. */
const cues: { t: number; name: string; box: Box | null }[] = [];
const errors: string[] = [];
let browser!: Browser;
let context!: BrowserContext;
/** The page being filmed. */
export let page!: Page;
let cdp!: CDPSession;
/** On camera: from a roll to its cut, film time steps when every actor waits on it. */
let rolling = false;
/** The actors running: the reel, and each `spawn`ed chain. */
let live = 1;
const parked: { due: number; wake: () => void; fail: (e: unknown) => void }[] = [];
let stepping = false;
/** The pointer's rest, just off the window's foot: each chapter starts there, so no hover is carried over a cut. */
const REST: Point = [720, 900];
const rest = (): Point => {
  const size = page?.viewportSize();
  return size ? [size.width / 2, size.height] : REST;
};
let tip: Point = REST;
/** The current chapter's first frame: `at`'s zero. */
let chapter = 0;

/** Every film-layer key, cleared: a chapter's opening state is applied over it, so nothing carries over from the scene's. */
const CLEAR: { [K in keyof Required<FilmState>]: FilmState[K] } = {
  composer: null,
};

/** The page stepped `ms` and captured as the next frame. */
async function capture(ms: number) {
  const start = performance.now();
  await page.evaluate((ms) => (window as unknown as { __step: (ms: number) => Promise<void> }).__step(ms), ms);
  const { data } = await cdp.send("Page.captureScreenshot", { format: "jpeg", quality: 92, optimizeForSpeed: true });
  writeFileSync(join(dir, `f${String(++frame).padStart(5, "0")}.jpg`), Buffer.from(data, "base64"));
  wall += performance.now() - start;
}

/** While every actor waits on film time, the page steps a frame at a time until a wait is due, then wakes those due. */
async function step() {
  if (stepping || !rolling || !parked.length || parked.length < live) return;
  stepping = true;
  for (;;) {
    try {
      await capture(1000 / FPS);
    } catch (e) {
      // Nothing else would wake the parked actors: the take fails through them.
      stepping = false;
      for (const one of parked.splice(0)) one.fail(e);
      return;
    }
    const due = parked.filter((one) => one.due <= frame);
    if (!due.length) continue;
    parked.splice(0, parked.length, ...parked.filter((one) => one.due > frame));
    stepping = false;
    for (const one of due) one.wake();
    return;
  }
}

/** `run` as an actor beside the reel: film time waits for it as for the reel. */
export function spawn<T>(run: () => Promise<T>): Promise<T> {
  live++;
  return run().finally(() => {
    live--;
    void step();
  });
}

/** `actor` (a `spawn`ed chain) awaited by the calling actor, which waits on film time meanwhile as a parked one does. */
export async function after<T>(actor: Promise<T>): Promise<T> {
  live--;
  void step();
  try {
    return await actor;
  } finally {
    live++;
  }
}

async function roll() {
  await page.evaluate(() => (window as unknown as { __freeze: () => void }).__freeze());
  rolling = true;
  await capture(0);
  chapter = frame;
  if (next) marks[next.n - 1] = { name: next.name, at: frame / FPS };
  next = undefined;
}

function cut() {
  rolling = false;
}

/** Every finite animation and transition on the page's clock run out (a scroll-driven one never does); run in the page. */
function settled() {
  return Promise.all(
    document
      .getAnimations()
      .filter((one) => one.timeline === document.timeline && one.effect?.getComputedTiming().iterations !== Infinity)
      .map((one) => one.finished.catch(() => {})),
  ).then(() => {});
}

/** A cut to `id` on a new page, its clock from the scene's `now`: loaded off camera, then filmed once every entrance has run.
 *  `opening` replaces the scene's film state as the chapter's opening one; `prep` sets the rest of the page's opening
 *  (a mock part the chapter brings on); with `steps`, the scene's steps played first (`play.ts`), else the page left to settle. */
export async function load(id: string, opening?: FilmState, prep?: () => unknown, steps = false, settings?: Record<string, unknown>) {
  const scene = SCENES.find((one) => one.id === id)!;
  cut();
  await page?.close();
  page = await context.newPage();
  page.setDefaultTimeout(HANG_MS);
  page.on("console", (m) => m.type() === "error" && errors.push(`${id} console.error ${m.text()}`));
  page.on("pageerror", (e) => errors.push(`${id} pageerror ${e.message.split("\n")[0]}`));
  await filmClock(page, scene.now ?? NOW);
  if (settings) await page.addInitScript((s) => ((window as unknown as { __settings?: Record<string, unknown> }).__settings = s), settings);
  cdp = await context.newCDPSession(page);
  await page.goto(`${base}?scene=${id}`, { waitUntil: "load" });
  await page.locator("html[data-booted]").waitFor({ state: "attached" });
  await loaded(page);
  await (steps ? play(page, scene) : quiet(page));
  // A scene's tree may hold its answer; a chapter frames its own at landing.
  await framed(Object.fromEntries(Object.keys(scene.tree).flatMap((path) => (TAKEAWAY_AT.test(path) ? [[path, TAKEAWAY_UNSET]] : []))));
  if (opening) await film({ ...CLEAR, ...opening });
  await prep?.();
  await page.evaluate(settled);
  tip = rest();
  await page.mouse.move(...tip);
  await ring(false);
  await roll();
}

/** Parks the calling actor until film time is `ms` on; one already due returns at once. */
export function wait(ms: number): Promise<void> {
  const due = frame + Math.ceil((ms * FPS) / 1000 - 1e-9);
  if (due <= frame) return Promise.resolve();
  return new Promise((wake, fail) => {
    parked.push({ due, wake, fail });
    void step();
  });
}

/** Nodes written into the mock's tree and framed `changed`, as the kernel frames a change. Sent as one JSON string:
 *  Playwright's own argument encoding of a large node (the 1.3 MB depth book) stalls the page about 400 ms. */
export const framed = (nodes: Record<string, unknown>) => page.evaluate(`(${frameNodes})(JSON.parse(${JSON.stringify(JSON.stringify(nodes))}))`);

type Event = components["schemas"]["Event"];
/** An event row's every field unset: a row is this and its own. */
const ROW: Omit<Event, "seq" | "at_utc" | "kind"> = { title: null, words: null, order: null, side: null, qty: null, price: null, stop: null, was: null, instrument: null, source: null, who: null, sent_by: null, draft_rev: null, account: null, approval: null, venue: null, agent: null, call: null, node: null, undo: null, desk: null, client: null, session: null, request: null, notice: false, plugin: null, strategy: null };

/** The agent's desk write on `desk`, titled as the kernel titles it (`events.rs` `act_title`), appended to the page's
 *  `events` as an `acted` row and framed, as the kernel logs one. */
export async function acted(desk: string, title: string) {
  const [log, at] = await page.evaluate(() => [(window as unknown as { __tree: Record<string, unknown> }).__tree.events ?? { seq: 0, rows: [] }, Math.floor(Date.now() / 1000)] as const);
  const { seq, rows } = log as components["schemas"]["EventLog"];
  await framed({ events: { seq: seq + 1, rows: [...rows, { ...ROW, seq: seq + 1, at_utc: at, kind: "acted", title, who: "agent", desk }] } });
}

const sceneOf = (id: string) => SCENES.find((one) => one.id === id)!;
/** Scene `id`'s active desk. */
export const deskOf = (id: string): string => (sceneOf(id).tree[""] as { active: string }).active;
/** The session of scene `id`'s chat. */
export const chatOf = (id: string): string => sceneOf(id).chats![deskOf(id)]!.session;
/** `frames` on scene `id`'s chat through the mock's `__agent`, at once: the chapter times each. Sent as one JSON string, as
 *  `framed` is. */
export const agent = (id: string, frames: Frame[]) =>
  page.evaluate(`window.__agent(${JSON.stringify(chatOf(id))}, JSON.parse(${JSON.stringify(JSON.stringify(frames))}))`);
/** Throws unless `[data-eid="<eid>"]` is drawn, its text holding `text` when given. */
export async function present(eid: string, text?: string) {
  const drawn = await page.evaluate((eid) => document.querySelector(`[data-eid="${eid}"]`)?.textContent ?? null, eid);
  if (drawn === null || (text !== undefined && !drawn.includes(text))) throw new Error(`${eid} ${drawn === null ? "is not drawn" : `reads ${JSON.stringify(drawn)}`}${text === undefined ? "" : `, not ${JSON.stringify(text)}`}`);
}

/** Chapter `n` (1-based), `name`, starts at the next `load`'s first frame. */
export function mark(n: number, name: string) {
  next = { n, name };
}

/** Cue `name` for the camera at the current film time, framing the union of the `eids`' window rects; none, the whole window. */
export async function cue(name: string, eids: string[] = []): Promise<Box | null> {
  const t = frame / FPS;
  const boxes = await Promise.all(eids.map(async (eid) => (await control(eid).boundingBox())!));
  const box = boxes.length
    ? boxes.reduce((a, b) => {
        const [x, y] = [Math.min(a.x, b.x), Math.min(a.y, b.y)];
        return { x, y, width: Math.max(a.x + a.width, b.x + b.width) - x, height: Math.max(a.y + a.height, b.y + b.height) - y };
      })
    : null;
  cues.push({ t, name, box });
  return box;
}

/** Waits until `s` seconds after the chapter's cut, then runs `step`; one already late runs at once. */
export async function at(s: number, step: () => unknown) {
  await wait(((chapter - frame) * 1000) / FPS + s * 1000);
  await step();
}

/** A patch to the film layer (`site/film`). */
export const film = (one: FilmState) => page.evaluate((state) => (window as unknown as { __film: (patch: FilmState) => void }).__film(state), one);

type Takeaway = components["schemas"]["Takeaway"];
/** The answer `scene` holds: its newest desk's, which `ui/takeaway` serves. */
export const takeawayOf = (scene: Scene) => newestTakeaway(scene.tree);

/** `takeaway` framed whole at `s`, as the agent posts it: the card reveals its facts a second apart from 0.6 s on, and the
 *  `held`, when the card has been read and something may replace it (2.5 s after its last fact, 3.0 s
 *  with `next`). */
export function landing(s: number, takeaway: Takeaway): { steps: [number, () => unknown][]; held: number } {
  const last = takeaway.facts.length ? s + 0.6 + takeaway.facts.length - 1 : s;
  // Stamped at its post, as the kernel stamps one: the card is keyed on `at_utc`, and the mock stamps every takeaway alike.
  return { steps: [[s, () => framed({ [`desk/${takeaway.desk}/takeaway`]: { ...takeaway, at_utc: NOW + s } })]], held: last + (takeaway.next ? 3 : 2.5) };
}

/** The pointer onto the composer's send button, pressed (the film layer takes no pointer, so the press is the ring alone),
 *  then back to its rest beside the steps after: left where the button was, it would hover the pane drawn there next. */
export async function send() {
  await glide(await centre("film.send"), 500);
  await ring(true);
  await wait(160);
  await ring(false);
  void spawn(() => glide(rest(), 900));
}

/** `draw(t)` every 40 ms over `s` seconds, `t` from 0 to 1, as the storyboard's counters run. */
export async function tween(s: number, draw: (t: number) => Promise<unknown>) {
  const start = frame;
  for (let t = 0; t < 1; await wait(40)) {
    t = Math.min((frame - start) / (s * FPS), 1);
    await draw(t);
  }
}

export const ring = (on: boolean) => page.evaluate(drawPointer, { x: tip[0], y: tip[1], ring: on });

/** The pointer, and the mouse with it, eased to `to` over `ms`, a step a frame; unrounded, so a drag lands on a price. */
export async function glide(to: Point, ms: number, ring = false) {
  const from = tip;
  const start = frame;
  for (let t = 0; t < 1; ) {
    await wait(1000 / FPS);
    t = Math.min(((frame - start) * 1000) / FPS / ms, 1);
    const ease = t * t * (3 - 2 * t);
    tip = [from[0] + (to[0] - from[0]) * ease, from[1] + (to[1] - from[1]) * ease];
    await page.mouse.move(...tip);
    await page.evaluate(drawPointer, { x: tip[0], y: tip[1], ring });
  }
}

/** A control by its `data-eid`, or a locator where it has none. */
const control = (target: string | Locator) => (typeof target === "string" ? page.locator(`[data-eid="${target}"]`) : target).first();

/** `target`, once drawn: looked for each frame, as film time runs (an auto-wait would hold film time still), for up to 3 s. */
async function drawn(target: string | Locator): Promise<Locator> {
  const one = control(target);
  for (let k = 0; !(await one.count()); k++) {
    if (k === 3 * FPS) throw new Error(`${one} is not drawn after 3 s`);
    await wait(1000 / FPS);
  }
  return one;
}

export async function centre(target: string | Locator): Promise<Point> {
  const box = (await (await drawn(target)).boundingBox())!;
  return [box.x + box.width / 2, box.y + box.height / 2];
}

/** A chart pill's left end: an open ticket floats over the right of a staged draft's pills. */
export async function leftEnd(eid: string): Promise<Point> {
  const box = (await (await drawn(eid)).boundingBox())!;
  return [box.x + 12, box.y + box.height / 2];
}

/** The window y of `price` on pane `pane`'s chart, from its price axis: two tick labels' centres and their prices, linear. */
export function yOf(pane: number, price: number): Promise<number> {
  return page.evaluate(
    ({ pane, price }) => {
      const ticks = [...document.querySelectorAll(`.pane[data-pane-id="${pane}"] .axis-p .tk`)].map((tk) => {
        const box = tk.getBoundingClientRect();
        return { y: box.top + box.height / 2, p: Number(tk.textContent!.replace(/[^\d.-]/g, "")) };
      });
      const [a, b] = [ticks[0]!, ticks.at(-1)!];
      if (a.p === b.p) throw new Error(`pane ${pane}'s axis has under two prices`);
      return a.y + ((price - a.p) * (b.y - a.y)) / (b.p - a.p);
    },
    { pane, price },
  );
}

/** Glides to `target`, rings, presses it. */
export async function press(target: string | Locator, ms = 800) {
  await glide(await centre(target), ms);
  await ring(true);
  await page.mouse.click(...tip);
  await wait(160);
  await ring(false);
}

/** `from` (a control, or a point) pressed and held, dragged to `to` over `ms` and released. */
export async function drag(from: string | Locator | Point, to: Point, ms: number) {
  await glide(Array.isArray(from) ? from : await centre(from), 800);
  await ring(true);
  await page.mouse.down();
  await wait(150);
  await glide(to, ms, true);
  await page.mouse.up();
  await ring(false);
}

/** The forming bar of `symbol` on `timeframe`, the desk's chart's, moved every 120 ms between `low` and `high`, its day's last
 *  with it, as prints move it; run in the page, for as long as the page lives. */
export function ticking({ symbol, timeframe, low, high }: { symbol: string; timeframe: string; low: number; high: number }) {
  type Bar = { t: number; o: number; h: number; l: number; c: number; v: number };
  const w = window as unknown as { __tree: Record<string, { rows?: Bar[]; chart_pane_id?: number }>; __bar: (frame: object) => void; __quote: (symbol: string, patch: object) => void };
  const [layout, { chart_pane_id }] = Object.entries(w.__tree).find(([path, node]) => path.endsWith("/layout") && node?.chart_pane_id)!;
  const bar = w.__tree[layout.replace(/layout$/, `chart/${chart_pane_id}/series`)]!.rows!.at(-1)!;
  let [k, h, l, v] = [0, bar.h, bar.l, bar.v];
  setInterval(() => {
    k++;
    const c = Math.round((low + ((high - low) * (1 + Math.sin(k * 0.7) * 0.6 + Math.sin(k * 0.23) * 0.4)) / 2) * 4) / 4;
    [h, l, v] = [Math.max(h, c), Math.min(l, c), v + 1 + (k % 5)];
    w.__bar({ symbol, timeframe, t: bar.t, o: bar.o, h, l, c, v, closed: false });
    w.__quote(symbol, { last: c.toFixed(2) });
  }, 120);
}

/** The frames, 120 a second, as H.264. */
function encode(stem: string): void {
  const args = ["-v", "error", "-y", "-framerate", String(FPS), "-i", join(dir, "f%05d.jpg"), "-pix_fmt", "yuv420p", "-c:v", "libx264", "-crf", "18", "-movflags", "+faststart", `${stem}.mp4`];
  if (spawnSync("ffmpeg", args, { stdio: "inherit" }).status !== 0) throw new Error(`ffmpeg failed: ${stem}.mp4`);
}

let base = "";

/** `reel` filmed on the mock served at `app`, written to `<stem>.mp4`, `.json` (the marks) and `.cues.json`. */
export async function shoot(stem: string, app: string, reel: () => Promise<void>) {
  base = app;
  // A take starts from nothing: one process may shoot several (the kit's tests), and a failed take leaves its state.
  [frame, wall, next, rolling, live, stepping, tip, chapter] = [-1, 0, undefined, false, 1, false, REST, 0];
  marks.fill(null);
  for (const list of [cues, errors, parked]) list.length = 0;
  dir = mkdtempSync(join(tmpdir(), "taji-film-"));
  try {
    // A capture is at the window's own scale, not the emulated one: without the flag, 1440×900 of a page drawn at 2×.
    // Headless: every frame is stepped and captured, so no window is needed.
    browser = await chromium.launch({ channel: "chrome", headless: true, args: ["--force-device-scale-factor=2"] });
    try {
      context = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2, timezoneId: "America/Los_Angeles" });
      await context.addInitScript(pinHost);
      await context.addInitScript(() => ((window as unknown as { __agentPace: number }).__agentPace = 140));
      await reel();
      cut();
    } finally {
      await browser.close();
    }
    if (errors.length) throw new Error([...new Set(errors)].join("\n"));
    encode(stem);
    writeFileSync(`${stem}.json`, JSON.stringify(marks));
    writeFileSync(`${stem}.cues.json`, JSON.stringify(cues));
    const frames = frame + 1;
    console.log(`${stem}: ${frames} frames in ${(frames / FPS).toFixed(2)} s at ${FPS} a second, ${(wall / frames).toFixed(1)} ms a frame, marks ${JSON.stringify(marks)}`);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}
