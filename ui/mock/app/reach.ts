// Every scene's reach: the prod mock (`prod.ts`) in headless Chrome, one fresh page per scene at its own size, the scene
// played (`play.ts`) and its animations finished (`eidrows.ts`), as the eid dump settles it. Per scene two rows, then
// three scenes more under each preference:
//   mount: no `pageerror` and no `console.error` from load to the settled page; the shot is `<out>/<id>.png`.
//   axe: no `serious` or `critical` violation of WCAG 2.0 to 2.2 A and AA (axe-core's WCAG tags;
//     https://github.com/dequelabs/axe-core); a violation held on purpose is a named row of
//     `ACCEPTED` (`<scene> <rule>`) with its reason, as `src/tokens.test.ts` does for a pair, or one rule's targets
//     inside a selector in every scene, a row of `HELD`. The page's top document
//     only: a frame (the link sheet's, a plugin's sandbox) is not entered.
//   legend: on a scene whose plot canvas has a raster layer (`data-layer-shapes` holding `:raster:`), every visible
//     legend text (identity, OHLC, study and layer rows) holds 4.5:1 against what lies behind it: the plot sampled with the
//     legend hidden under the text's box, then the legend's own boxes (`--ground` at 90% over a raster) laid over it, the
//     worst sample of a text judged; the halo is no ground. WCAG 1.4.3. Axe cannot see a canvas.
//   touch: on a scene with `touch` (the phone's), as it stands, no sideways overflow, no figure (`.num`, `.lg-ohlc`) cut by its box, no
//     target under 44x44, no two targets closer than 8px (16px beside a `data-commit` one; a target an open popup covers is
//     out of the gap check, one covered by anything else is not), no target of an open modal dialog a tap at its centre
//     misses; the measures of
//     `measureTouch`; on a `phone-desk*` scene the front chart's plot keeps >= 55% of the viewport's height, on a
//     `phone-theatre*` one with a chart in front >= 85%. A held one is a row of `TOUCH_HELD`.
//   inside: on a scene with `inside`, each element its pairs name lies wholly inside what is seen of its box's content box,
//     so a floating ticket's Submit under its pane's edge, or a field pushed past its row, fails.
//   prefs: `VARIANTS` under forced colours, reduced transparency, reduced motion and more contrast (`MODES`; shots
//     `<out>/<id>.<mode>.png`): each mounts clean with its media query matching (else Chrome did not take the
//     emulation and the row would pass on nothing), and under reduced transparency no element's computed
//     `backdrop-filter` is other than `none`. Reduced transparency is CDP's `Emulation.setEmulatedMedia`: Playwright's
//     `emulateMedia` has no such field (playwright-core's types.d.ts).
//   layers: on a scene with a chart layer, none the chart switched off by an error (its legend row's `data-layer-error`:
//     a refused stream, a builder that threw, a slow build, a shader off), but one the scene's `off` lists.
//   rings: on a scene whose newest takeaway (`ui/takeaway`) has anchors and is not held back by a working turn that posted none, each lies 4 px inside one of its `agent.takeaway.ring`s,
//     within 2 px, its box found in the page from the DOM as the product finds it (`src/agent/takeaway/anchor.ts`): the
//     pane's rect, a row's `[data-row]` (a strip at its pane's edge when scrolled past it), or a level's `pane.anchor` mark in its pane snapped to a `pane.layer.tag` within 6 px. A spot's ring is 16 px
//     across. A ring left where its anchor was, or never drawn, fails.
//   cover: on such a scene the takeaway (`agent.takeaway`) overlaps none of its anchors nor the shown composer
//     (`.prompt:not([data-hide]) .prompt-slide`), and none of its notes (`agent.takeaway.note`) overlaps an anchor, the card or another note.
//   thread: on a scene whose `hands` hold a `working` hand on a session its active desk's `agent/chats` lists, with
//     `taji.agent` unset or empty and no `phone`, the working card's `agent.thread.row` reads the row its chat's frames
//     fold to (`src/agent/takeaway/turn.ts`, the first such row's hand), or with no row no `agent.thread` is drawn.
//
// `--engine webkit` is the phone's engine instead: Playwright's WebKit with its iPhone descriptor, every scene with a
// `phone` twice (the default backend, then `&gl=1`, the WebGL2 fallback), `mount` and `touch` rows only. It catches
// engine-level faults; a pass on a real iPhone stays the gate for iOS behaviour.
//
//   bun run mock/app/reach.ts <out dir> [--scenes <glob>[,<glob>…]] [--pages <cores, at most 4>] [--scale 1] [--engine webkit]     exit code = FAIL count
//
// One line per row, PASS or FAIL with each violation by rule and its first targets, then one `cause` line per distinct
// failure with the rows it fails; the exit code is the FAIL count. A browser call that gets no answer within its bound
// (`bounded.ts`) fails its scene's row naming the phase, and the run goes on: a fresh page, a fresh browser if it died.
import { mkdirSync, rmSync } from "node:fs";
import { availableParallelism } from "node:os";
import { fileURLToPath } from "node:url";
import { chromium, devices, webkit, type Browser, type Page } from "playwright-core";
import { bounded } from "./bounded";
import { HANG_MS, openScene, why } from "./play";
import { serveProd } from "./prod";
import { PACKED } from "./packed";
import { SCENES, type Scene } from "./scenes";
import { newestTakeaway } from "./kernel";
import type { components } from "@taji/wire";
import { EMPTY, fold } from "../../src/agent/transcript";
import { postedIn, rowOf, turnOf } from "../../src/agent/takeaway/turn";

const args = process.argv.slice(2);
const flag = (name: string) => (args.includes(name) ? args[args.indexOf(name) + 1] : undefined);
const out = args[0];
if (!out || out.startsWith("--")) throw new Error("usage: reach.ts <out dir> [--scenes <glob>[,<glob>…]] [--pages <cores, at most 4>] [--scale 1] [--engine webkit]");
const glob = flag("--scenes");
const matches = (glob?.split(",") ?? ["*"]).map((one) => new RegExp(`^${one.replace(/[.+^${}()|[\]\\]/g, "\\$&").replaceAll("*", ".*").replaceAll("?", ".")}$`));
// No more pages than cores: a 3-vCPU runner starved four pages' clicks past their wait.
const PAGES = Number(flag("--pages") ?? Math.min(4, availableParallelism()));
const SCALE = Number(flag("--scale") ?? 1);
const WEBKIT = flag("--engine") === "webkit";
const SETTLE_MS = HANG_MS;
const AXE = fileURLToPath(import.meta.resolve("axe-core/axe.min.js"));
const TAGS = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"];

/** `<scene> <rule>` held on purpose, each with its reason. */
const ACCEPTED: Record<string, string> = {
  "chart-style-menu-footprint target-size": "the open bar style menu, dropped from its toolbar button, lies 5px right of the legend's interval: a popup beside a pane's legend, gone with it, not a small target",
};

/** A rule's targets held in every scene, inside a selector, each with its reason. */
const HELD: { rule: string; within: string; why: string }[] = [
  {
    rule: "aria-hidden-focus",
    within: "[data-base-ui-focus-guard]",
    // Base UI's FocusGuard (utils/FocusGuard.mjs) is a visually hidden sentinel that moves focus back into the popup
    // the moment it takes it; axe passes it only when its modal heuristic finds a backdrop under every probe point.
    why: "a focus-trap sentinel: focus never rests on it, so no hidden element holds focus",
  },
  {
    rule: "aria-hidden-focus",
    within: '.toast[role="alertdialog"]',
    // Base UI's ToastRoot hides a high-priority toast while the viewport is unfocused, its words read by the viewport's hidden role="alert" copy (ToastViewport.mjs).
    why: "focus entering the toasts lifts the hiding, so focus never rests on a hidden toast; shown, its words would be read twice",
  },
  {
    rule: "target-size",
    within: '[data-eid="ladder.rows"]',
    // A ladder's worth is the prices it shows at once, so its rows keep a 20px step.
    why: "WCAG 2.2 2.5.8's Equivalent exception: Buy and Sell Mkt and the ticket place the same order at any price with 24px targets",
  },
  {
    rule: "target-size",
    within: '[data-eid="pane.events"]',
    // The chart's event badges are 19x20 on a 22px step (events.tsx), touching on close bars.
    why: "WCAG 2.2 2.5.8's Equivalent exception: Calendar lists the earnings, dividends and splits, Filings and News the rest",
  },
  {
    rule: "color-contrast",
    within: ".art-map",
    why: "WCAG 2.2 1.4.3's Incidental exception: a picture of a heatmap, hidden from a reader, whose words say nothing the card does not",
  },
];

type Check = "overflow" | "cut" | "small" | "tight" | "plot" | "dead";
/** A touch measure's element held in every touch scene, inside a selector, each with its reason: the bar is `HELD`'s. For
 *  `tight`, either of the two targets inside it. */
const TOUCH_HELD: { check: Check; within: string; why: string }[] = [
  // The row takes the tap, its whole 56px height (`packages/kit/base.css`, `.row-go`): the button is the keyboard's way to that act.
  { check: "small", within: ".row-go", why: "the keyboard's button over a row that takes the tap itself" },
  { check: "tight", within: ".row-go", why: "the keyboard's button over a row that takes the tap itself" },
];

/** The frame, Connections, a link sheet and the look scenes. */
const VARIANTS = ["frame", "first", "connections", "link-alpaca", "look-frame", "look-mac", "look-mac-confirm", "stock-card-v2"];
const MODES = {
  "forced-colors": { query: "(forced-colors: active)", emulate: { forcedColors: "active" } },
  "reduced-transparency": { query: "(prefers-reduced-transparency: reduce)", emulate: null },
  "reduced-motion": { query: "(prefers-reduced-motion: reduce)", emulate: { reducedMotion: "reduce" } },
  "more-contrast": { query: "(prefers-contrast: more)", emulate: { contrast: "more" } },
} as const;
type Mode = keyof typeof MODES;

type Row = { name: string; fails: string[] };
type Violation = { id: string; impact: string; targets: string[] };

/** The scene settled on a fresh page (`openScene`), `mode`'s preference on. */
const open = (browser: Browser, base: string, scene: Scene, mode: Mode | null, gl = false) =>
  openScene(browser, base, scene, {
    scale: SCALE,
    device: WEBKIT ? devices["iPhone 15"] : undefined,
    gl,
    // The one emulation CDP call carries every feature, as it replaces the last.
    media: async (page) => {
      if (mode === "reduced-transparency") {
        const cdp = await page.context().newCDPSession(page);
        await cdp.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-transparency", value: "reduce" }, { name: "prefers-reduced-motion", value: "reduce" }] });
      } else await page.emulateMedia({ reducedMotion: "reduce", ...(mode && MODES[mode].emulate) });
    },
    settle: true,
  });

/** `rows` once `page` is closed; a close with no answer fails the first of them. */
async function closed<R extends Row[]>(page: Page, rows: R): Promise<R> {
  await bounded("close", page.close(), SETTLE_MS).catch((e) => rows[0]!.fails.push(why(e)));
  return rows;
}

/** Each chart layer switched off by an error, its legend row's name and the error, in the page; null with no layer's row (its plugin badge). */
const layerErrors = () =>
  document.querySelector('[data-eid="pane.legend.plugin"]')
    ? [...document.querySelectorAll<HTMLElement>("[data-layer-error]")].map((el) => ({ name: el.dataset.name!, error: el.dataset.layerError! }))
    : null;

type Box = [number, number, number, number];
type TakeawayAnchor = components["schemas"]["TakeawayAnchor"];
type Rings = { rings: Box[]; at: (Box | null)[]; card: Box | null; avoid: Box[]; notes: Box[] };
/** The takeaway's rings, each anchor's box found from the DOM, its card and the shown composer's, window px, in the page. */
const takeawayRings = (to: TakeawayAnchor[]): Rings => {
  const box = (el: Element): Box => {
    const b = el.getBoundingClientRect();
    return [b.left, b.top, b.width, b.height];
  };
  // A row's box (its children's with `display: contents`), and its pane's view: the pane cut by each scrolling ancestor between.
  const rowBox = (el: Element): Box => {
    const own = box(el);
    if (own[2] || own[3] || !el.children.length) return own;
    const all = [...el.children].map(box);
    const [l, t] = [Math.min(...all.map((a) => a[0])), Math.min(...all.map((a) => a[1]))];
    return [l, t, Math.max(...all.map((a) => a[0] + a[2])) - l, Math.max(...all.map((a) => a[1] + a[3])) - t];
  };
  const viewOf = (el: Element, pane: Element): Box => {
    let [l, t, r, b] = [-Infinity, -Infinity, Infinity, Infinity];
    for (let up = el.parentElement; up && up !== pane.parentElement; up = up.parentElement) {
      const { overflowX, overflowY } = getComputedStyle(up);
      if (up !== pane && overflowX === "visible" && overflowY === "visible") continue;
      const [x, y, w, h] = box(up);
      [l, t, r, b] = [Math.max(l, x), Math.max(t, y), Math.min(r, x + w), Math.min(b, y + h)];
    }
    return [l, t, r - l, b - t];
  };
  const at = to.map(({ pane, price, row }) => {
    const el = document.querySelector(`.fr-center .pane[data-pane-id="${pane}"]:not([inert])`);
    // A row: its box cut 4 px inside its pane's view at the sides, or past the view's top or bottom a 22 px strip 8 px in from that edge.
    if (el && row) {
      const one = el.querySelector(`[data-row="${CSS.escape(row)}"]`);
      if (!one) return null;
      const [[x, y, w, h], [vx, vy, vw, vh]] = [rowBox(one), viewOf(one, el)];
      if (y - 4 < vy) return [vx + 8, vy + 4, vw - 16, 22] as Box;
      if (y + h + 4 > vy + vh) return [vx + 8, vy + vh - 26, vw - 16, 22] as Box;
      const [l, r] = [Math.max(x, vx + 4), Math.min(x + w, vx + vw - 4)];
      return [l, y, r - l, h] as Box;
    }
    if (!el || price === null) return el && box(el);
    const mark = el.querySelector(`[data-eid="pane.anchor"][data-price="${String(price)}"]`);
    if (!mark) return null;
    const m = box(mark);
    const tag = [...el.querySelectorAll('[data-eid="pane.layer.tag"]')].map(box).find((t) => Math.abs(t[1] + t[3] / 2 - (m[1] + m[3] / 2)) <= 6);
    return tag ?? m;
  });
  const card = document.querySelector('[data-eid="agent.takeaway"]');
  const composer = document.querySelector(".prompt:not([data-hide]) .prompt-slide");
  return { rings: [...document.querySelectorAll('[data-eid="agent.takeaway.ring"]')].map(box), at, card: card && box(card), avoid: composer ? [box(composer)] : [], notes: [...document.querySelectorAll('[data-eid="agent.takeaway.note"]')].map(box) };
};
/** The working hand's turn on a scene the `thread` row applies to, its items folded off its chat's frames; undefined where it does not apply. */
function turnAt(scene: Scene) {
  if (scene.phone || scene.settings?.["taji.agent"]) return undefined;
  const desk = (scene.tree[""] as { active?: string } | undefined)?.active;
  const listed = (scene.tree[`agent/chats/${desk}`] as { session: string }[] | undefined) ?? [];
  const hand = listed.map((chat) => scene.hands?.find((one) => one.state === "working" && one.session === chat.session)).find(Boolean);
  if (!hand) return undefined;
  const frames = Object.values(scene.chats ?? {}).find((chat) => chat.session === hand.session)?.frames ?? [];
  return { hand, items: turnOf(frames.reduce((at, [event, data]) => fold(at, event, data), EMPTY)).items };
}

/** The `thread` row's expected status row on a scene it applies to, null for no card; undefined where it does not apply. */
function threadOf(scene: Scene): string | null | undefined {
  const turn = turnAt(scene);
  return turn && (rowOf(turn.items, turn.hand.last?.text ?? null)?.text ?? null);
}

/** Whether a working turn that has posted no takeaway holds the takeaway back (`Takeaway.tsx`'s `held`). */
function heldBack(scene: Scene): boolean {
  const turn = turnAt(scene);
  return turn !== undefined && !postedIn(turn.items, turn.hand.agent, "ui/takeaway");
}
/** The `thread` row's failures in the page: the drawn row's text other than `want`, or a card drawn where none is due. */
const threadFails = (want: string | null): string[] => {
  const row = document.querySelector('[data-eid="agent.thread.row"]')?.textContent ?? null;
  if (want === null) return document.querySelector('[data-eid="agent.thread"]') ? [`a working card reading ${JSON.stringify(row)}, none due`] : [];
  return row === want ? [] : [`the working card's row reads ${JSON.stringify(row)}, not ${JSON.stringify(want)}`];
};
const over = (a: Box, b: Box) => a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3];
/** `rings`' and `cover`'s failures: each anchor with no ring 4 px out of it (a spot's 16 px across) within 2 px, and the card over an anchor or over what it avoids, a note over an anchor or the card, two notes overlapping. */
function ringFails(to: unknown[], { rings, at, card, avoid, notes }: Rings): { rings: string[]; cover: string[] } {
  return {
    rings: to.flatMap((one, i) => {
      const b = at[i];
      if (!b) return [`anchor not drawn: ${JSON.stringify(one)}`];
      const want = b[2] || b[3] ? [b[0] - 4, b[1] - 4, b[2] + 8, b[3] + 8] : [b[0] - 8, b[1] - 8, 16, 16];
      return rings.some((ring) => want.every((v, k) => Math.abs(v - ring[k]!) <= 2)) ? [] : [`no ring within 2 px of ${want.map((v) => v.toFixed(1))} on ${JSON.stringify(one)}`];
    }),
    cover: [
      ...(!card
        ? ["no card"]
        : [...to.flatMap((one, i) => (at[i] && over(card, at[i]) ? [`the card covers ${JSON.stringify(one)}`] : [])), ...avoid.filter((b) => over(card, b)).map(() => "the card covers the composer")]),
      ...notes.flatMap((note, n) => [
        ...to.flatMap((one, i) => (at[i] && over(note, at[i]) ? [`a note covers ${JSON.stringify(one)}`] : [])),
        ...(card && over(note, card) ? ["a note covers the card"] : []),
        ...notes.slice(n + 1).filter((other) => over(note, other)).map(() => "two notes overlap"),
      ]),
    ],
  };
}

/** The touch measures, run in the page: each check's failures, empty when it holds. */
const measureTouch = ({ held, floor }: { held: { check: string; within: string }[]; floor: { share: number; always: boolean } | null }) => {
  const vw = innerWidth, vh = innerHeight;
  const vis = (el: Element) => (el as HTMLElement).checkVisibility({ visibilityProperty: true, opacityProperty: true }) && el.getClientRects().length > 0;
  const name = (el: Element) => (el as HTMLElement).dataset.eid || el.id || `${el.tagName.toLowerCase()}.${el.className}`;
  const holds = (check: string, ...els: Element[]) => held.some((h) => h.check === check && els.some((el) => el.closest(h.within)));
  // inside an element's own sideways scroller is not the page overflowing
  const scrolls = (el: Element) => { for (let p = el.parentElement; p; p = p.parentElement) { const o = getComputedStyle(p).overflowX; if ((o === "auto" || o === "scroll") && p.scrollWidth > p.clientWidth) return true; } return false; };
  // what of an element its clipping ancestors leave
  const clipped = (el: Element) => {
    const b = el.getBoundingClientRect();
    let l = b.left, t = b.top, r = b.right, bt = b.bottom;
    for (let p = el.parentElement; p; p = p.parentElement) {
      const cs = getComputedStyle(p);
      if (cs.overflowX === "visible" && cs.overflowY === "visible") continue;
      const q = p.getBoundingClientRect();
      l = Math.max(l, q.left); t = Math.max(t, q.top); r = Math.min(r, q.right); bt = Math.min(bt, q.bottom);
    }
    return { l, t, r, b: bt, width: b.width };
  };
  // what of an element its clipping ancestors and the viewport leave on screen
  const seen = (el: Element) => {
    const c = clipped(el);
    const l = Math.max(c.l, 0), t = Math.max(c.t, 0), r = Math.min(c.r, vw), bt = Math.min(c.b, vh);
    return r - l > 0.5 && bt - t > 0.5 ? { l, t, r, b: bt, cutX: r - l < c.width - 0.5 } : null;
  };
  // the layer in front (the modal dialog, else the page): what lies under a modal dialog is inert, no target
  const layer = document.querySelector("dialog:modal") ?? document.body;
  const front = (el: Element) => (layer === document.body ? !el.closest("dialog") : layer.contains(el));
  const overflow: string[] = [], cut: string[] = [];
  if (document.documentElement.scrollWidth > vw || document.body.scrollWidth > vw) overflow.push(`document ${Math.max(document.documentElement.scrollWidth, document.body.scrollWidth)}>${vw}`);
  for (const el of document.querySelectorAll("body *")) {
    if (!vis(el)) continue;
    // past the viewport after its ancestors' clip: a visually hidden announcement (1px, `overflow:hidden`) runs past nothing
    const r = clipped(el);
    // a liquikit pane's glass reaches past its box as ink overflow only (`glass-pane.css`): it never scrolls the page
    if (r.r - r.l > 0.5 && (r.r > vw + 0.5 || r.l < -0.5) && !scrolls(el) && !el.closest(".glass-pane__glass") && !holds("overflow", el)) overflow.push(`${name(el)} ${Math.round(r.l)}..${Math.round(r.r)}`);
    // a figure (the app's `.num`: tabular figures in the mono face, and the legend's OHLC line) never loses a digit: not to an ellipsis, not to its box's edge
    if (el.matches(".num, .lg-ohlc") && !scrolls(el) && !holds("cut", el) && ((el as HTMLElement).scrollWidth > (el as HTMLElement).clientWidth + 1 && getComputedStyle(el).overflowX !== "visible" || seen(el)?.cutX)) cut.push(`${name(el)} "${el.textContent!.trim().slice(0, 16)}"`);
  }
  const TARGET = 'button:not(:disabled), a[href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [role="button"]:not([aria-disabled="true"]), [role="tab"]';
  const small: string[] = [];
  // a form's mirror (Base UI's hidden input) is out of the tab order and hidden from assistive tech: no target; nor is a
  // focus-trap sentinel, which WebKit gives `role="button"` (floating-ui's FocusGuard) and `HELD` names for axe
  const mirror = (el: Element) => el.matches('[aria-hidden="true"][tabindex="-1"], [data-base-ui-focus-guard]');
  for (const el of layer.querySelectorAll(TARGET)) {
    if (!vis(el) || !front(el) || mirror(el) || holds("small", el)) continue;
    const r = ((el.matches("input,select") && el.closest("label")) || el).getBoundingClientRect();
    if (r.width < 43.5 || r.height < 43.5) small.push(`${Math.round(r.width)}x${Math.round(r.height)} ${name(el)}`);
  }
  // gaps among the targets of the layer in front: 8px between any two, 16px where one is a commit. One whose centre an
  // open popup covers (a modal dialog, a popover, Base UI's floating popup or its modal backdrop) cannot be touched
  // there; one covered by anything else is still measured.
  // Base UI's Dialog.Popup (the link sheet) is a modal dialog drawn without `<dialog>`: `role="dialog"`, `data-open`
  const POPUP = 'dialog:modal, [role="dialog"][data-open], :popover-open, [data-open][data-side], [data-base-ui-inert]';
  const under = (el: Element, r: { l: number; t: number; r: number; b: number }) => {
    const at = document.elementFromPoint((r.l + r.r) / 2, (r.t + r.b) / 2);
    const popup = at && !el.contains(at) && !at.contains(el) ? at.closest(POPUP) : null;
    return !!popup && !popup.contains(el);
  };
  const T = [...layer.querySelectorAll(TARGET)].filter((el) => vis(el) && front(el) && !mirror(el)).map((el) => ({ el, r: seen(el)! })).filter((x) => x.r && !under(x.el, x.r));
  const tight: string[] = [];
  for (let i = 0; i < T.length; i++) for (let j = i + 1; j < T.length; j++) {
    const a = T[i]!.r, b = T[j]!.r, ea = T[i]!.el, eb = T[j]!.el;
    if (ea.contains(eb) || eb.contains(ea) || holds("tight", ea, eb)) continue;
    const gap = Math.max(Math.max(a.l, b.l) - Math.min(a.r, b.r), Math.max(a.t, b.t) - Math.min(a.b, b.b), 0);
    const need = [ea, eb].some((e) => e.matches("[data-commit]")) ? 16 : 8;
    if (gap < need - 0.5) tight.push(`${Math.round(gap)}<${need} ${name(ea)}|${name(eb)}`);
  }
  // the front chart's plot (`.chart > .plot`, the shown pane's) as much of the height as the skeleton's leaves it
  const plot: string[] = [];
  const drawn = [...document.querySelectorAll('.pane:not([inert]) .chart > .plot')].map((el) => seen(el)).find((r) => r);
  // Desk always has a chart in front; theatre only when its front pane is one
  if (floor && (drawn || floor.always)) {
    const share = drawn ? (drawn.b - drawn.t) / vh : 0;
    if (share < floor.share) plot.push(`${Math.round(share * 100)}%<${floor.share * 100}%`);
  }
  // a tap at a modal dialog's target, inside the dialog's box and the viewport, lands in a modal dialog: a host's
  // `pointer-events:none` inherited sends it through to the page (one scrolled out of view, or under a dialog stacked
  // over its own, is not judged)
  const dead = [...document.querySelectorAll("dialog:modal")].flatMap((dialog) => {
    const box = dialog.getBoundingClientRect();
    return [...dialog.querySelectorAll(TARGET)]
      .filter((el) => vis(el) && !mirror(el))
      .filter((el) => {
        const r = el.getBoundingClientRect();
        const x = r.left + r.width / 2, y = r.top + r.height / 2;
        if (x < box.left || x > box.right || y < box.top || y > box.bottom || y < 0 || y > innerHeight) return false;
        const at = document.elementFromPoint(x, y);
        return !at?.closest("dialog:modal");
      })
      .map(name);
  });
  return { overflow, cut, small, tight, plot, dead };
};

/** Each `[element, box]` pair's elements outside what its box's content box leaves seen, in the page. */
const measureInside = (pairs: [string, string][]) =>
  pairs.flatMap(([item, box]) => {
    const outer = document.querySelector(box);
    const els = [...document.querySelectorAll(item)];
    if (!outer || !els.length) return [`${outer ? item : box} not found`];
    const b = outer.getBoundingClientRect(), cs = getComputedStyle(outer);
    const px = (side: string) => parseFloat(cs.getPropertyValue(`border-${side}-width`)) + parseFloat(cs.getPropertyValue(`padding-${side}`));
    let l = b.left + px("left"), t = b.top + px("top"), r = b.right - px("right"), bt = b.bottom - px("bottom");
    // The top layer (a modal dialog, an open popover) escapes the clips of the elements it sits in.
    const above = outer.closest(":modal, :popover-open")?.parentElement ?? null;
    for (let p = outer.parentElement; p && p !== above; p = p.parentElement) {
      const ps = getComputedStyle(p);
      if (ps.overflowX === "visible" && ps.overflowY === "visible") continue;
      const q = p.getBoundingClientRect();
      l = Math.max(l, q.left); t = Math.max(t, q.top); r = Math.min(r, q.right); bt = Math.min(bt, q.bottom);
    }
    l = Math.max(l, 0); t = Math.max(t, 0); r = Math.min(r, innerWidth); bt = Math.min(bt, innerHeight);
    const at = (x: { left: number; top: number; right: number; bottom: number }) => `${Math.round(x.left)},${Math.round(x.top)}..${Math.round(x.right)},${Math.round(x.bottom)}`;
    return els
      .map((el) => el.getBoundingClientRect())
      .filter((e) => e.left < l - 0.5 || e.top < t - 0.5 || e.right > r + 0.5 || e.bottom > bt + 0.5)
      .map((e) => `${item} ${at(e)} outside ${box} ${at({ left: l, top: t, right: r, bottom: bt })}`);
  });

/** A legend text over a raster layer, in the page: each text's box, ink and the boxes behind it, and the legend hidden
 *  for the shot of the plot alone. Null where the scene has no raster layer. */
const legendTexts = () => {
  const chart = document.querySelector('.chart > .plot canvas[data-layer-shapes*=":raster:"]')?.closest(".chart");
  if (!chart) return null;
  const texts: { text: string; box: number[]; ink: string; behind: string[] }[] = [];
  for (const legend of chart.querySelectorAll<HTMLElement>(".legend")) {
    for (const walker = document.createTreeWalker(legend, NodeFilter.SHOW_TEXT); walker.nextNode(); ) {
      const node = walker.currentNode, el = node.parentElement!;
      if (!node.textContent!.trim() || !el.checkVisibility({ visibilityProperty: true, opacityProperty: true })) continue;
      const range = document.createRange();
      range.selectNodeContents(node);
      const r = range.getBoundingClientRect();
      if (r.width < 1 || r.height < 1) continue;
      const behind: string[] = [];
      for (let p: Element | null = el; p && p !== legend.parentElement; p = p.parentElement) behind.unshift(getComputedStyle(p).backgroundColor);
      texts.push({ text: `${el.className || el.tagName.toLowerCase()} "${node.textContent!.trim().slice(0, 16)}"`, box: [r.left, r.top, r.right, r.bottom], ink: getComputedStyle(el).color, behind });
    }
    legend.style.visibility = "hidden";
  }
  return texts;
};

/** The worst contrast of each text over the plot's pixels (`png`, the viewport at `scale`), in the page. */
const legendContrast = async ({ texts, png, scale }: { texts: Awaited<ReturnType<typeof legendTexts>> & {}; png: string; scale: number }) => {
  const img = new Image();
  img.src = `data:image/png;base64,${png}`;
  await img.decode();
  const canvas = document.createElement("canvas");
  canvas.width = img.width;
  canvas.height = img.height;
  const g = canvas.getContext("2d")!;
  g.drawImage(img, 0, 0);
  // computed colours are `rgb()` or `color(srgb r g b / a)`
  const parse = (css: string) => {
    const n = (/[(]([^)]*)[)]/.exec(css)?.[1] ?? "").replace("srgb", "").split(/[\s,/]+/).filter(Boolean).map(Number);
    const unit = css.startsWith("color(") ? 255 : 1;
    return [n[0]! * unit, n[1]! * unit, n[2]! * unit, n[3] ?? 1];
  };
  const over = (top: number[], under: number[]) => [0, 1, 2].map((i) => top[i]! * top[3]! + under[i]! * (1 - top[3]!)).concat(1);
  const lum = (c: number[]) => [0, 1, 2].reduce((sum, i) => { const v = c[i]! / 255; return sum + [0.2126, 0.7152, 0.0722][i]! * (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4); }, 0);
  return texts.map((t) => {
    let worst = Infinity;
    for (let i = 0; i < 8; i++) for (let j = 0; j < 3; j++) {
      const x = Math.min(img.width - 1, Math.floor((t.box[0]! + ((t.box[2]! - t.box[0]!) * (i + 0.5)) / 8) * scale));
      const y = Math.min(img.height - 1, Math.floor((t.box[1]! + ((t.box[3]! - t.box[1]!) * (j + 0.5)) / 3) * scale));
      const [r, gr, b] = g.getImageData(x, y, 1, 1).data;
      const bg = t.behind.map(parse).reduce((under, box) => over(box, under), [r!, gr!, b!, 1]);
      const ink = over(parse(t.ink), bg);
      const [hi, lo] = [lum(ink), lum(bg)].sort((a, b) => b - a);
      worst = Math.min(worst, (hi! + 0.05) / (lo! + 0.05));
    }
    return { text: t.text, ratio: worst };
  });
};

/** The first targets of a touch check's failures. */
const touchFails = (found: Record<Check, string[]>) =>
  (Object.keys(found) as Check[]).filter((check) => found[check].length).map((check) => `${TOUCH_LABEL[check]} x${found[check].length}: ${found[check].slice(0, 4).join(" | ")}`);
const TOUCH_LABEL: Record<Check, string> = { overflow: "sideways overflow", cut: "figure cut", small: "target under 44x44", tight: "targets too close", plot: "plot under its share of the height", dead: "target a tap misses" };

/** An error's message with its whole call log: what Playwright was waiting for and every step it took. */
const shot = (id: string, mode: Mode | null) => `${out}/${id}${mode ? `.${mode}` : ""}.png`;

async function sceneRows(browser: Browser, base: string, scene: Scene, gl = false): Promise<Row[]> {
  const id = gl ? `${scene.id}.gl` : scene.id;
  let opened: Awaited<ReturnType<typeof open>>;
  try {
    opened = await open(browser, base, scene, null, gl);
  } catch (e) {
    return [{ name: `mount ${id}`, fails: [why(e)] }];
  }
  const { page, errors } = opened;
  try {
    await page.screenshot({ path: shot(id, null) });
    const rows: Row[] = [{ name: `mount ${id}`, fails: [...new Set(errors)] }];
    if (!WEBKIT) try {
      await bounded("axe", page.addScriptTag({ path: AXE }), SETTLE_MS);
      const found = await bounded("axe", page.evaluate(async ({ tags, held }) => {
        const w = window as unknown as {
          axe: { run: (ctx: Document, o: unknown) => Promise<{ violations: { id: string; impact: string; nodes: { target: unknown[] }[] }[] }> };
          __pwClock: { builtins: Pick<Window, "setTimeout" | "clearTimeout"> };
        };
        // axe waits on timers of its own, which the page's held clock (`play.ts` `holdClock`) would never run: while it reads, they are the browser's.
        const paged = { setTimeout: window.setTimeout, clearTimeout: window.clearTimeout };
        Object.assign(window, { setTimeout: w.__pwClock.builtins.setTimeout, clearTimeout: w.__pwClock.builtins.clearTimeout });
        const result = await w.axe.run(document, { runOnly: { type: "tag", values: tags } }).finally(() => Object.assign(window, paged));
        return result.violations
          .filter((v) => v.impact === "serious" || v.impact === "critical")
          .map((v): Violation => ({
            id: v.id,
            impact: v.impact,
            targets: v.nodes
              .map((n) => n.target.flat().join(" "))
              .filter((target) => !held.some((h) => h.rule === v.id && document.querySelector(target)?.closest(h.within))),
          }))
          .filter((v) => v.targets.length > 0);
      }, { tags: TAGS, held: HELD }), SETTLE_MS);
      const fails = found.filter((v) => !ACCEPTED[`${scene.id} ${v.id}`]).map((v) => `${v.impact} ${v.id} x${v.targets.length}: ${v.targets.slice(0, 3).join(" | ")}`);
      rows.push({ name: `axe ${id}`, fails });
    } catch (e) {
      rows.push({ name: `axe ${id}`, fails: [why(e)] });
    }
    if (!WEBKIT) try {
      const texts = await bounded("legend", page.evaluate(legendTexts), SETTLE_MS);
      if (texts) {
        const png = (await page.screenshot()).toString("base64");
        const low = (await bounded("legend", page.evaluate(legendContrast, { texts, png, scale: SCALE }), SETTLE_MS)).filter((t) => t.ratio < 4.5);
        rows.push({ name: `legend ${id}`, fails: low.length ? [`legend text under 4.5:1 x${low.length}: ${low.slice(0, 4).map((t) => `${t.text} ${t.ratio.toFixed(2)}`).join(" | ")}`] : [] });
      }
    } catch (e) {
      rows.push({ name: `legend ${id}`, fails: [why(e)] });
    }
    if (!WEBKIT) try {
      const off = await bounded("layers", page.evaluate(layerErrors), SETTLE_MS);
      if (off) rows.push({ name: `layers ${id}`, fails: off.filter((one) => !scene.off?.includes(one.name)).map((one) => `layer ${one.name} off: ${one.error}`) });
    } catch (e) {
      rows.push({ name: `layers ${id}`, fails: [why(e)] });
    }
    const takeaway = newestTakeaway(scene.tree).facts.flatMap((fact) => fact.to);
    if (!WEBKIT && takeaway.length && !heldBack(scene)) try {
      const found = ringFails(takeaway, await bounded("rings", page.evaluate(takeawayRings, takeaway), SETTLE_MS));
      rows.push({ name: `rings ${id}`, fails: found.rings });
      rows.push({ name: `cover ${id}`, fails: found.cover });
    } catch (e) {
      rows.push({ name: `rings ${id}`, fails: [why(e)] });
    }
    const thread = threadOf(scene);
    if (!WEBKIT && thread !== undefined) try {
      rows.push({ name: `thread ${id}`, fails: await bounded("thread", page.evaluate(threadFails, thread), SETTLE_MS) });
    } catch (e) {
      rows.push({ name: `thread ${id}`, fails: [why(e)] });
    }
    if (scene.inside) {
      try {
        rows.push({ name: `inside ${id}`, fails: await page.evaluate(measureInside, scene.inside) });
      } catch (e) {
        rows.push({ name: `inside ${id}`, fails: [why(e)] });
      }
    }
    if (scene.touch) {
      try {
        rows.push({ name: `touch ${id}`, fails: touchFails(await bounded("touch", page.evaluate(measureTouch, { held: TOUCH_HELD, floor: scene.id.startsWith("phone-desk") ? { share: 0.55, always: true } : scene.id.startsWith("phone-theatre") ? { share: 0.85, always: false } : null }), SETTLE_MS)) });
      } catch (e) {
        rows.push({ name: `touch ${id}`, fails: [why(e)] });
      }
    }
    return await closed(page, rows);
  } catch (e) {
    return closed(page, [{ name: `mount ${id}`, fails: [why(e)] }]);
  }
}

async function modeRow(browser: Browser, base: string, scene: Scene, mode: Mode): Promise<Row> {
  const name = `${mode} ${scene.id}`;
  let opened: Awaited<ReturnType<typeof open>>;
  try {
    opened = await open(browser, base, scene, mode);
  } catch (e) {
    return { name, fails: [why(e)] };
  }
  const { page, errors } = opened;
  try {
    await page.screenshot({ path: shot(scene.id, mode) });
    const fails = [...new Set(errors)];
    if (!(await bounded("prefs", page.evaluate((q) => matchMedia(q).matches, MODES[mode].query), SETTLE_MS))) fails.push(`${MODES[mode].query} does not match: the emulation did not take`);
    if (mode === "reduced-transparency") {
      const blurred = await bounded("prefs", page.evaluate(() => {
        const seen: string[] = [];
        for (const el of document.querySelectorAll("*")) {
          const filter = getComputedStyle(el).backdropFilter;
          if (filter && filter !== "none") seen.push(`${el.tagName.toLowerCase()}${el.className && typeof el.className === "string" ? `.${el.className.trim().split(/\s+/).join(".")}` : ""} ${filter}`);
        }
        return seen;
      }), SETTLE_MS);
      if (blurred.length) fails.push(`backdrop-filter on ${blurred.length} element(s): ${[...new Set(blurred)].slice(0, 3).join(" | ")}`);
    }
    return (await closed(page, [{ name, fails }]))[0]!;
  } catch (e) {
    return (await closed(page, [{ name, fails: [why(e)] }]))[0]!;
  }
}

const scenes = SCENES.filter((scene) => matches.some((match) => match.test(scene.id)) && (!WEBKIT || scene.phone));
if (!scenes.length) throw new Error(`no scene matches ${glob}`);
rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
const { base, close } = await serveProd(undefined, [], { plugins: PACKED });
const launch = () => (WEBKIT ? webkit.launch() : chromium.launch({ channel: "chrome", headless: true }));
let browser = await launch();
let relaunch: Promise<Browser> | null = null;
/** The browser, a fresh one if it died: each page that waits for it shares one launch. */
const live = async () => {
  if (!browser.isConnected()) browser = await (relaunch ??= launch().finally(() => (relaunch = null)));
  return browser;
};
let fails = 0;
let rows = 0;
const causes = new Map<string, Set<string>>();
/** What a failure is, apart from where: a violation by rule, a touch check by its label, a mock kernel gap by route (ids, queries and asset hashes dropped). */
const causeOf = (kind: string, why: string) =>
  `${kind} ${/^(serious|critical) (\S+) x/.exec(why)?.slice(1, 3).join(" ") ?? (kind === "touch" || kind === "legend" ? why.split(" x")[0] : undefined) ?? why.replace(/[0-9a-f]{8}-[0-9a-f-]{27}/g, "<id>").replace(/\?\S*/, "").replace(/-[A-Za-z0-9_]{8}\./, ".")}`;
const report = ({ name, fails: why }: Row) => {
  rows++;
  if (why.length) fails++;
  for (const one of why) {
    const key = causeOf(/^(mount|axe|legend|touch|inside|layers|lead) /.test(name) ? name.split(" ")[0]! : "prefs", one);
    causes.set(key, (causes.get(key) ?? new Set()).add(name));
  }
  console.log(why.length ? `FAIL ${name}: ${why.join("; ")}` : `PASS ${name}`);
};
try {
  const queue: (() => Promise<Row[]>)[] = [];
  for (const scene of scenes) {
    queue.push(async () => sceneRows(await live(), base, scene));
    if (WEBKIT) queue.push(async () => sceneRows(await live(), base, scene, true));
    else if (VARIANTS.includes(scene.id)) for (const mode of Object.keys(MODES) as Mode[]) queue.push(async () => [await modeRow(await live(), base, scene, mode)]);
  }
  await Promise.all(
    Array.from({ length: PAGES }, async () => {
      for (let job = queue.shift(); job; job = queue.shift()) (await job()).forEach(report);
    }),
  );
} finally {
  await bounded("browser.close", browser.close(), SETTLE_MS);
  await close();
}
for (const [cause, names] of [...causes].sort((a, b) => b[1].size - a[1].size)) console.log(`cause ${names.size} rows: ${cause}`);
console.log(`${rows} rows, ${fails} FAIL: ${out}`);
process.exit(fails);
