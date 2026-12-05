// The stall gate: each panel's first paint over the fake kernel, four ways. Stalled, every read but its door's held
// (`?stall=`): the root shows, its frame and pending selectors are there and none of its wrong-state words. Hop 2, only its second
// hop's reads held, the parent answered: the same, past the parent's filled parts. Refused, every read but its door's
// answered the kernel's 500 `io` (`?refuse=`, or only the case's own `refuse`): a refusal is said under the root, or by
// the panel it borrows from (`refused_by`: its own pane, grid or Details), never the frame forever, and a root that mounts
// beside a borrowed refusal still keeps its frame and no forbidden word; a `whole` case keeps its frame and says none. Each
// case first runs answered, nothing held: its root and frame selectors must be there, and it notes each element holding a
// forbidden word (a `—` in a served row, a range's `Oct 12 — 18`). In the other modes a word fails unless the answered page
// held it in the same element with the same text (the element keyed by its nearest `data-eid` and the path below it): a
// door's read answered it, so it is no pending word; the line and the JSON name what was let be (`excused`).
//
//   [STALL_CPU=<n>] [STALL_DELAY=<ms>] bun run mock/app/stall.ts <out.json> [--port P] [--reads] [--contend] [case id...]
//
// No ids runs every case; an unknown id fails. `--reads` prints each run's reads (`__reads`), the source of a case's
// `door` and `hop2_paths`. One line per case and mode, PASS, FAIL or SKIP (a case with no hop 2); the exit code is the
// FAIL count. The budget is "≤ 1 frame after mount, reads stalled": stalled, the page
// times from the root's mount (a MutationObserver), or from a later press's click (a tab the press opens is mounted by
// it), to the first animation frame callback whose root shows every frame and pending selector (a callback, not the
// paint), and fails past FRAME_MS of it however many callbacks ran (`overBudget`): a long first frame fails as a late one
// does, whoever's work it holds; `frame_ms` and `frames` are on the line and in the JSON. The root's own mount,
// up to MOUNT_MS past the door, is not timed. `--contend` adds a fifth mode, the CPU contention `CONTEND=1` puts on a kernel's
// gates (contend.py, a host hog the mock has no hand in) as the page's own: CDP's CPU throttle `STALL_CPU` (default 4,
// perf.ts's 4×) and every read past the door answered `STALL_DELAY` late (default 3,000 ms, past morph.ts's 3 s `late`),
// timed and held as stalled, then held as answered once the reads land.
import { writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import FIRST_PAINT from "../../../engine/crates/taji/tests/fixtures/wire/first-paint.json";
import { REFUSED } from "./kernel";

/**
 * One panel's first paint, a row of `FIRST_PAINT` (engine/crates/taji/src/wire/coverage/panels.rs). `root_eid` is its
 * root's `data-eid`, or null where it has none and `root` is the selector instead; `frame_selectors` must each be under
 * the root (or the root) and shown answered, stalled and in hop 2, `pending_selectors` only stalled (the frame's own
 * empty parts); `forbidden_texts` are the words a pending read must never put in the root's text; `hop2_paths` the
 * regex sources of the reads a parent's answer starts, held in the hop-2 mode. `scene` is what the gate runs, `shot` the
 * scene that pictures the frame under its own stall. `door` (regex sources of whole paths) is answered in every mode:
 * what mounts the panel at all (the Shell's `desks` and `link` for a desk panel), so the stalled and refused modes hold
 * the panel's own reads, not the window's. `settings` opens it (main.ts `__settings`); `hover` is a selector rested on,
 * then `press` what is pressed in order once the door answers, each a selector (`[…]`, `.…`) or an accessible name;
 * `filled` is what the parent's answer shows in the hop-2 mode, `refused` the selectors under the root (or the root) that
 * say this panel's refusal, beside the generic marks (`.unserved`, the kernel's reason, "could not") in the root's text.
 */
export type Case = {
  id: string;
  file: string;
  scene: string;
  shot: string | null;
  root_eid: string | null;
  root: string | null;
  frame_selectors: string[];
  pending_selectors: string[];
  forbidden_texts: string[];
  hop2_paths: string[];
  door: string[];
  settings: Record<string, unknown>;
  hover: string | null;
  press: string[];
  filled: string[];
  refused: string[];
  refuse: string[];
  refused_by: string[];
  whole: boolean;
};

export type Mode = "answered" | "stalled" | "hop2" | "refused" | "contended";
export const MODES: Mode[] = ["answered", "stalled", "hop2", "refused"];

/** One frame at 60 Hz: the budget. */
export const FRAME_MS = 1000 / 60;
/** "≤ 1 frame after mount": held within one frame's time of it. A second animation frame callback landing sooner is
 *  inside it; a first frame past it is not (its work is the page's, unattributed). */
export const overBudget = ({ ms }: { ms: number; frames: number }) => ms > FRAME_MS;
const CPU = Number(process.env.STALL_CPU ?? 4);
const DELAY = Number(process.env.STALL_DELAY ?? 3000);

/** The cases: `first-paint.json`, the kernel's fixture of `FIRST_PAINT` (`write_the_wire_fixture`). */
export const CASES: Case[] = FIRST_PAINT;

/** The reads a mode holds or refuses: every one, or every one but the door's (a whole path, from its start). */
export const butDoor = (door: string[]) => (door.length === 0 ? "all" : `^(?!(?:${door.join("|")}))`);

/** The query a case's mode loads its scene under, null for a mode it has nothing to hold in (no hop 2). */
export function queryOf(one: Case, mode: Mode): string | null {
  const scene = `scene=${encodeURIComponent(one.scene)}`;
  if (mode === "answered") return scene;
  if (mode === "stalled") return `${scene}&stall=${encodeURIComponent(butDoor(one.door))}`;
  if (mode === "refused") return `${scene}&refuse=${encodeURIComponent(one.refuse.length ? `(?:${one.refuse.join("|")})` : butDoor(one.door))}`;
  if (mode === "contended") return `${scene}&stall=${encodeURIComponent(`${DELAY}:${one.door.length ? butDoor(one.door) : "all"}`)}`;
  return one.hop2_paths.length === 0 ? null : `${scene}&stall=${encodeURIComponent(`(?:${one.hop2_paths.join("|")})`)}`;
}

/** One forbidden word where a run showed it: the element's key (its nearest `data-eid`, then tag and index down to it) and
 *  its whole text. A word split across elements is keyed `(spanning)`, its text the count the elements missed. */
export type Spot = { word: string; at: string; text: string };

/** `answered_words` each forbidden word's count on the answered page; `excused` the spots a run let be, each the answered
 *  page's own; `frame_ms` and `frames` the stalled frame's time and animation frame callbacks from the root's mount, or
 *  from the last press before the frame held. */
export type Verdict = { panel: string; mode: Mode; verdict: "PASS" | "FAIL" | "SKIP"; failed: string[]; answered_words?: Record<string, number>; excused?: string[]; frame_ms?: number | null; frames?: number | null; reads?: string[] };

/** A run's forbidden spots against the answered page's: each one fails unless the answered page held the same word in the
 *  same element with the same text, as many times; those are excused. Answered, nothing fails. */
export function judge(mode: Mode, seen: Spot[], answered: Spot[]): { failed: string[]; excused: string[] } {
  const failed: string[] = [];
  const excused: string[] = [];
  if (mode === "answered") return { failed, excused };
  const key = (one: Spot) => `${one.word}\u0000${one.at}\u0000${one.text}`;
  const left = new Map<string, number>();
  for (const one of answered) left.set(key(one), (left.get(key(one)) ?? 0) + 1);
  const bad = new Map<string, Spot[]>();
  for (const one of seen) {
    const n = left.get(key(one)) ?? 0;
    if (n > 0) {
      left.set(key(one), n - 1);
      excused.push(`"${one.word}" at ${one.at} ("${one.text}")`);
    } else bad.set(one.word, [...(bad.get(one.word) ?? []), one]);
  }
  for (const [word, spots] of bad) failed.push(`forbidden "${word}" ×${spots.length} (at ${spots.map((one) => `${one.at} "${one.text}"`).join(", ")})`);
  return { failed, excused };
}

/** Each forbidden word's count over a run's spots. */
export const countsOf = (spots: Spot[]) => spots.reduce<Record<string, number>>((all, one) => ({ ...all, [one.word]: (all[one.word] ?? 0) + 1 }), {});

/** How long a root has to mount, its door answered and its presses pressed; and a refusal or a parent's fill to land. */
const MOUNT_MS = 8000;
const LAND_MS = 4000;
const SETTLE_MS = 500;
const INTRO_MS = 6000;
/** Past the budget a stalled frame is timed this long before it is called never. */
const TIMED_MS = 2000;

async function main() {
  const { chromium } = await import("playwright-core");
  const { createServer } = await import("vite");
  const { SCENES } = await import("./scenes");
  const argv = process.argv.slice(2);
  const [out, ...rest] = argv;
  if (!out || out.startsWith("--")) throw new Error("usage: bun run mock/app/stall.ts <out.json> [--port P] [--reads] [case id...]");
  let port = 0;
  let reads = false;
  let contend = false;
  const ids: string[] = [];
  for (let i = 0; i < rest.length; i++) {
    if (rest[i] === "--port") port = Number(rest[++i]);
    else if (rest[i] === "--reads") reads = true;
    else if (rest[i] === "--contend") contend = true;
    else ids.push(rest[i]!);
  }
  const unknown = ids.filter((id) => !CASES.some((one) => one.id === id));
  if (unknown.length) throw new Error(`no case ${unknown.join(", ")}`);
  const cases = ids.length ? CASES.filter((one) => ids.includes(one.id)) : CASES;
  const sceneOf = (one: Case) => SCENES.find((scene) => scene.id === one.scene);
  for (const one of cases) if (!sceneOf(one)) throw new Error(`case ${one.id}: no scene ${one.scene}`);

  const server = await createServer({ configFile: fileURLToPath(new URL("../../vite.app.config.ts", import.meta.url)), server: { port, strictPort: port !== 0 }, logLevel: "silent" });
  await server.listen();
  const base = server.resolvedUrls!.local[0]!;
  const browser = await chromium.launch({ channel: "chrome", headless: true });
  const verdicts: Verdict[] = [];
  try {
    for (const one of cases) {
      /** The answered page's forbidden spots: what the other modes let be. */
      let answered: Spot[] = [];
      for (const mode of contend ? [...MODES, "contended" as const] : MODES) {
        const query = queryOf(one, mode);
        if (query === null) {
          verdicts.push({ panel: one.id, mode, verdict: "SKIP", failed: ["no hop-2 paths"] });
          console.log(`SKIP ${one.id} ${mode}: no hop-2 paths`);
          continue;
        }
        const { width = 1280, height = 832 } = sceneOf(one)!;
        const page = await browser.newPage({ viewport: { width, height } });
        if (Object.keys(one.settings).length) await page.addInitScript((settings) => ((window as unknown as { __settings: unknown }).__settings = settings), one.settings);
        const timed = mode === "stalled" || mode === "contended";
        if (timed) await page.addInitScript(timeFrame, { root: rootOf(one), sels: [...one.frame_selectors, ...one.pending_selectors] });
        if (mode === "contended") await (await page.context().newCDPSession(page)).send("Emulation.setCPUThrottlingRate", { rate: CPU });
        const failed: string[] = [];
        let excused: string[] = [];
        let frame: { ms: number | null; frames: number | null } | null = null;
        try {
          await page.goto(`${base}?${query}`, { waitUntil: "commit" });
          const { failed: failing, words } = await run(page, one, mode);
          if (timed) {
            frame = await page
              .waitForFunction(() => (window as unknown as { __frame: { ms: number | null } }).__frame.ms !== null, null, { timeout: TIMED_MS })
              .then(
                () => page.evaluate(() => (window as unknown as { __frame: { ms: number; frames: number } }).__frame),
                () => ({ ms: null, frames: null }),
              );
            if (frame.ms === null) failed.push(`frame never held in ${TIMED_MS} ms past the checks`);
            else if (overBudget({ ms: frame.ms, frames: frame.frames! })) failed.push(`frame held ${frame.ms.toFixed(1)} ms (${frame.frames} frames) after mount, over ${FRAME_MS.toFixed(1)}`);
          }
          const judged = judge(mode, words, answered);
          failed.push(...failing, ...judged.failed);
          excused = judged.excused;
          if (mode === "answered") answered = words;
        } catch (error) {
          failed.push(`threw: ${(error as Error).message.split("\n")[0]}`);
        }
        const seen = reads ? await page.evaluate(() => (window as unknown as { __reads?: string[] }).__reads ?? []).catch(() => []) : undefined;
        await page.close();
        const counts = countsOf(answered);
        const verdict: Verdict = { panel: one.id, mode, verdict: failed.length ? "FAIL" : "PASS", failed, ...(mode === "answered" && answered.length ? { answered_words: counts } : {}), ...(excused.length ? { excused } : {}), ...(frame ? { frame_ms: frame.ms === null ? null : Math.round(frame.ms * 10) / 10, frames: frame.frames } : {}), ...(seen ? { reads: seen } : {}) };
        verdicts.push(verdict);
        console.log(`${verdict.verdict} ${one.id} ${mode}${failed.length ? `: ${failed.join("; ")}` : ""}${frame?.ms != null ? ` [frame ${frame.ms.toFixed(1)} ms, ${frame.frames} frames]` : ""}${verdict.answered_words ? ` (answered shows ${Object.entries(verdict.answered_words).map(([word, count]) => `"${word}" ×${count}`).join(", ")})` : ""}${excused.length ? ` (excused ${excused.length})` : ""}`);
        if (seen) console.log(`  reads ${[...new Set(seen)].join(" ")}`);
      }
    }
  } finally {
    await browser.close();
    await server.close();
  }
  const fails = verdicts.filter((one) => one.verdict === "FAIL").length;
  const frames = verdicts.filter((one) => one.mode === "stalled" && typeof one.frame_ms === "number").map((one) => one.frame_ms!);
  const worst = frames.length ? Math.max(...frames) : null;
  writeFileSync(out, `${JSON.stringify({ cases: cases.length, fails, frame_budget: { frames: 1, ms: Math.round(FRAME_MS * 10) / 10 }, worst_frame_ms: worst, ...(contend ? { contend: { cpu: CPU, delay_ms: DELAY } } : {}), verdicts }, null, 2)}\n`);
  console.log(`${fails} FAIL of ${verdicts.filter((one) => one.verdict !== "SKIP").length} runs over ${cases.length} panels`);
  process.exit(fails);
}

/** A case's press: a selector, else an accessible name (a tab, a button, a menu's item, a link), named exactly, else holding the name. */
async function press(page: import("playwright-core").Page, name: string) {
  const named = (exact: boolean) =>
    page
      .getByRole("tab", { name, exact })
      .or(page.getByRole("button", { name, exact }))
      .or(page.getByRole("menuitem", { name, exact }))
      .or(page.getByRole("link", { name, exact }));
  // The exact name wins over names holding it (the right bar's Options over the strip's Sync drawings options).
  let target = /^[[.#]/.test(name) ? page.locator(name).first() : named(true).or(named(false)).first();
  await target.waitFor({ timeout: MOUNT_MS });
  if (!/^[[.#]/.test(name) && (await named(true).count()) > 0) target = named(true).first();
  if ((await target.getAttribute("aria-selected")) !== "true") await target.click();
}

const frames = (page: import("playwright-core").Page) => page.evaluate(() => new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done()))));

/** A case's root as a selector: its `data-eid`, else its class. */
const rootOf = (one: Case) => (one.root_eid === null ? one.root! : `[data-eid="${one.root_eid}"]`);

/**
 * In the page before it loads: the root's mount, seen by a MutationObserver as it is attached (or a click after it, until
 * the frame holds: the press that opens a tab mounts it), and the first animation frame after it whose root shows every
 * one of `sels`; `__frame.ms` the time between (performance.now()), `frames` the frames it took, the first frame 1.
 */
function timeFrame({ root, sels }: { root: string; sels: string[] }) {
  const clock = { mount: null as number | null, ms: null as number | null, frames: 0 };
  (window as unknown as { __frame: typeof clock }).__frame = clock;
  const shown = (el: Element) => {
    const box = el.getBoundingClientRect();
    if (box.width === 0 || box.height === 0) return false;
    for (let at: Element | null = el; at; at = at.parentElement) {
      const style = getComputedStyle(at);
      if (style.visibility === "hidden" || style.display === "none" || Number(style.opacity) === 0) return false;
    }
    return true;
  };
  const mounted = () => {
    if (clock.mount === null && document.querySelector(root)) clock.mount = performance.now();
  };
  const watch = new MutationObserver(mounted);
  watch.observe(document, { childList: true, subtree: true });
  // A capture listener on the document hears a click before the app's own handler commits what it opens.
  const pressed = () => {
    if (clock.ms !== null || clock.mount === null) return;
    clock.mount = performance.now();
    clock.frames = 0;
  };
  document.addEventListener("click", pressed, true);
  const tick = () => {
    mounted();
    if (clock.mount !== null) {
      clock.frames++;
      const at = document.querySelector(root);
      if (at && shown(at) && sels.every((sel) => (at.matches(sel) ? [at] : [...at.querySelectorAll(sel)]).some(shown))) {
        clock.ms = performance.now() - clock.mount;
        watch.disconnect();
        document.removeEventListener("click", pressed, true);
        return;
      }
    }
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
}

/** The assertions of one case's mode, each failing one a line, and where its root shows each forbidden word. */
async function run(page: import("playwright-core").Page, one: Case, mode: Mode): Promise<{ failed: string[]; words: Spot[] }> {
  const root = rootOf(one);
  // The door answers before any press: the stall holds every other read, the Shell's and the panel's, from the start.
  if (one.hover)
    await page
      .locator(one.hover)
      .first()
      .hover({ timeout: MOUNT_MS })
      .catch(() => {
        throw new Error(`hover ${one.hover}: not there in ${MOUNT_MS} ms`);
      });
  for (const name of one.press)
    await press(page, name).catch(() => {
      throw new Error(`press ${name}: not there in ${MOUNT_MS} ms`);
    });
  // Refused, a panel that borrows its reads may never mount: the panel they are borrowed from says their refusal; one that
  // mounts beside it is still held to its frame and its forbidden words.
  if (mode === "refused" && one.refused_by.length) {
    const said = await page
      .waitForFunction(
        (sels) => {
          const seen = (el: Element) => el.getBoundingClientRect().width > 0 && getComputedStyle(el).visibility !== "hidden";
          return sels.some((sel) => [...document.querySelectorAll(sel)].some(seen));
        },
        one.refused_by,
        { timeout: MOUNT_MS },
      )
      .then(
        () => true,
        () => false,
      );
    if (!said) return { failed: [`no refusal said by ${one.refused_by.join(", ")}: the frame forever`], words: [] };
    const mounts = await page.waitForSelector(root, { state: "attached", timeout: SETTLE_MS }).then(
      () => true,
      () => false,
    );
    if (!mounts) return { failed: [], words: [] };
    await frames(page);
    return judgeIn(page, root, one, mode, true);
  }
  const mounted = await page.waitForSelector(root, { state: "attached", timeout: MOUNT_MS }).then(
    () => true,
    () => false,
  );
  if (!mounted) return { failed: [`root ${root} never mounted in ${MOUNT_MS} ms`], words: [] };
  await frames(page);
  // Answered, every read lands and an intro plays out (Connections' 2.4 s): until the frame and the filled parts show, then
  // a settle for the rest of the page's reads. Contended, past the delay its reads land the same way.
  let late = "";
  // Contended, the page is first held as stalled (its words judged so), then as answered once its late reads land.
  const early = mode === "contended" ? await judgeIn(page, root, one, "stalled") : null;
  if (mode === "answered" || mode === "contended")
    await page
      .waitForFunction(
        ({ root, sels }) => {
          const at = document.querySelector(root);
          const seen = (el: Element) => getComputedStyle(el).opacity !== "0" && el.getBoundingClientRect().width > 0;
          return !!at && sels.every((sel) => (at.matches(sel) ? [at] : [...at.querySelectorAll(sel)]).some(seen));
        },
        { root, sels: [...one.frame_selectors, ...one.filled] },
        { timeout: mode === "contended" ? INTRO_MS + DELAY : INTRO_MS },
      )
      .catch(() => (late = `frame not shown in ${mode === "contended" ? INTRO_MS + DELAY : INTRO_MS} ms`))
      .then(() => page.waitForTimeout(SETTLE_MS));
  if (mode === "hop2" && one.filled.length)
    await page.waitForFunction((filled) => filled.every((sel) => document.querySelector(sel)), one.filled, { timeout: LAND_MS }).catch(() => {});
  const marks = { reason: REFUSED.reason, extra: one.refused };
  if (mode === "refused" && !one.whole)
    await page
      .waitForFunction(
        ({ root, marks }) => {
          const at = document.querySelector<HTMLElement>(root);
          const text = at?.innerText ?? "";
          return !!at && (text.includes(marks.reason) || /could not/i.test(text) || !!at.querySelector(".unserved") || marks.extra.some((sel) => at.matches(sel) || !!at.querySelector(sel)));
        },
        { root, marks },
        { timeout: LAND_MS },
      )
      .catch(() => {});
  const result = await judgeIn(page, root, one, mode === "contended" ? "answered" : mode);
  if (late && result.failed.length) result.failed.push(`(answered waited: ${late})`);
  return early ? { failed: [...early.failed.map((line) => `before the reads land: ${line}`), ...result.failed], words: early.words } : result;
}

/**
 * One mode's checks in the page: the root shown, the mode's selectors under it, a refusal said (refused, but a `whole`
 * case or one whose refusal another panel said, `borrowed`: each held as stalled less its pending parts), and each
 * forbidden word's spot. A spot is the element whose own
 * text holds the word, keyed by its nearest `data-eid` (else the root) and each element's tag and index below it.
 */
function judgeIn(page: import("playwright-core").Page, root: string, one: Case, mode: Exclude<Mode, "contended">, borrowed = false): Promise<{ failed: string[]; words: Spot[] }> {
  return page.evaluate(
    ({ root, one, mode, reason, borrowed }) => {
      const failed: string[] = [];
      /** Laid out with a box, and nothing over it hiding it (an opacity 0, a visibility hidden). */
      const shown = (el: Element | null) => {
        if (!el) return false;
        const box = el.getBoundingClientRect();
        if (box.width === 0 || box.height === 0) return false;
        for (let at: Element | null = el; at; at = at.parentElement) {
          const style = getComputedStyle(at);
          if (style.visibility === "hidden" || style.display === "none" || Number(style.opacity) === 0) return false;
        }
        return true;
      };
      const at = document.querySelector<HTMLElement>(root);
      if (!at) return { failed: [`root ${root} gone after two frames`], words: [] as { word: string; at: string; text: string }[] };
      if (!shown(at)) failed.push(`root ${root} not shown (no box, or hidden)`);
      const text = at.innerText;
      const sels =
        mode === "hop2" || mode === "answered"
          ? [...one.frame_selectors, ...one.filled]
          : mode === "stalled"
            ? [...one.frame_selectors, ...one.pending_selectors]
            : one.whole || borrowed
              ? one.frame_selectors
              : [];
      if (mode !== "refused" || shown(at))
        for (const sel of sels) if (!(at.matches(sel) ? shown(at) : [...at.querySelectorAll(sel)].some(shown))) failed.push(`frame ${sel} ${at.matches(sel) || at.querySelector(sel) ? "hidden" : "absent"}`);
      const keyOf = (el: Element) => {
        const steps: string[] = [];
        for (let on: Element | null = el; on && on !== at; on = on.parentElement) {
          const eid = on.getAttribute("data-eid");
          if (eid) return [`[${eid}]`, ...steps].join(" > ");
          const kin = on.parentElement ? [...on.parentElement.children].filter((one) => one.tagName === on!.tagName) : [on];
          steps.unshift(`${on.tagName.toLowerCase()}:${kin.indexOf(on)}`);
        }
        return ["(root)", ...steps].join(" > ");
      };
      const words: { word: string; at: string; text: string }[] = [];
      const own = (el: Element) => [...el.childNodes].filter((node) => node.nodeType === Node.TEXT_NODE).map((node) => node.nodeValue ?? "").join("");
      for (const word of one.forbidden_texts) {
        let found = 0;
        for (const el of [at, ...at.querySelectorAll("*")]) {
          const mine = own(el);
          if (!mine.includes(word) || !el.checkVisibility({ visibilityProperty: true })) continue;
          const n = mine.split(word).length - 1;
          found += n;
          for (let k = 0; k < n; k++) words.push({ word, at: keyOf(el), text: (el.textContent ?? "").trim().slice(0, 80) });
        }
        const all = text.split(word).length - 1;
        if (all > found) words.push({ word, at: "(spanning)", text: String(all - found) });
      }
      const said = text.includes(reason) || /could not/i.test(text) || !!at.querySelector(".unserved") || one.refused.some((sel) => at.matches(sel) || !!at.querySelector(sel));
      if (mode === "refused" && !one.whole && !borrowed && !said) failed.push("no refusal said: the frame forever");
      return { failed, words };
    },
    { root, one, mode, reason: REFUSED.reason, borrowed },
  );
}

if (import.meta.main) await main();
