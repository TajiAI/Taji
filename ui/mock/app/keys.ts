// Keyboard reach, focus ring, Esc/return, and activation checks on the production build over the fake kernel:
// drives `frame`, `connections`, `connections-compare` and `desk-book` with the keyboard only (no pointer for keyboard checks, plus pointer
// focus suppression under `html[data-input="pointer"]`), and writes `<out dir>/keys.tsv` with one row per check
// (`scene`, `check`, `status`, `detail`). Exit code is the FAIL count.
//
//   bun run mock/app/keys.ts <out dir>
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { chromium, type Browser, type Page } from "playwright-core";
import { pinHost } from "./eidrows";
import { HANG_MS, holdClock, loaded, play, quiet, screenOf, until } from "./play";
import { serveProd } from "./prod";
import { NOW, SCENES, type Scene } from "./scenes";

const REACH_SCENES = ["frame", "connections", "connections-compare", "desk-book"] as const;
const MAX_TABS = 400;

export type Row = { scene: string; check: string; status: "PASS" | "FAIL"; detail: string };

const clean = (text: string) => text.replaceAll("\\", "\\\\").replaceAll("\t", "\\t").replaceAll("\n", "\\n");

export function formatRow(row: Row): string {
  return [row.scene, row.check, row.status, row.detail].map(clean).join("\t");
}

async function openScene(browser: Browser, base: string, id: string): Promise<Page> {
  const scene: Scene | undefined = SCENES.find((one) => one.id === id);
  if (!scene) throw new Error(`missing scene "${id}"`);
  const page = await browser.newPage({
    ...screenOf(scene),
    deviceScaleFactor: 1,
    reducedMotion: "reduce",
    timezoneId: "America/Los_Angeles",
  });
  page.setDefaultTimeout(HANG_MS);
  await holdClock(page, scene.now ?? NOW);
  await page.addInitScript(pinHost);
  await page.goto(`${base}?scene=${scene.id}`, { waitUntil: "load" });
  await loaded(page);
  await play(page, scene, { states: true });
  return page;
}

/** The page after its pending work has landed: the document's images in and its DOM still through a step of its time (`play.ts` `quiet`). */
async function settle(page: Page): Promise<void> {
  await loaded(page);
  await quiet(page);
}

/** Whether `selector` shows once the page has settled after the keypress that should (or should not) have opened it. */
async function shown(page: Page, selector: string): Promise<boolean> {
  await settle(page);
  return page.locator(selector).first().isVisible();
}

/** Reset focus to a temporary sentinel at the top of `document.body` so the first `Tab` lands on the page's first stop. */
async function resetFocusToStart(page: Page): Promise<void> {
  await page.evaluate(() => {
    delete document.documentElement.dataset.input;
    (document.activeElement as HTMLElement | null)?.blur?.();
    const sentinel = document.createElement("button");
    sentinel.type = "button";
    sentinel.dataset.keySentinel = "1";
    sentinel.style.cssText = "position:fixed;top:0;left:0;width:1px;height:1px;opacity:0;pointer-events:none";
    document.body.prepend(sentinel);
    sentinel.focus();
  });
}

async function removeSentinel(page: Page): Promise<void> {
  await page.evaluate(() => {
    document.querySelector('[data-key-sentinel="1"]')?.remove();
  });
}

export type VisitedControl = {
  eid: string;
  tag: string;
  role: string | null;
  region: string;
  /** The pane a flowed control sits in; the raster order is read inside one pane, never across the grid. */
  group: string | null;
  /** Placed by data (price, time, the axis), not by reading order: only its place in the Tab sequence is checked. */
  overlay: boolean;
  top: number;
  left: number;
  hiddenOrInert: boolean;
  hiddenReason: string | null;
  hasRing: boolean;
  ringWhere: string;
  ringDetail: string;
};

type ExpectedControl = {
  region: string;
  eid: string;
  inComposite: boolean;
  compositeRole: string | null;
  tabIndex: number;
};

type ReachData = {
  visited: VisitedControl[];
  wrapped: boolean;
  trapReason: string | null;
  missed: { region: string; eid: string; reason: string }[];
  orderIssues: string[];
};

const IN_PAGE_HELPERS = () => {
  const describe = (el: Element): string => {
    const own = el.getAttribute("data-eid");
    if (own) return own;
    const anc = el.closest("[data-eid]")?.getAttribute("data-eid");
    const tag = el.tagName.toLowerCase();
    const role = el.getAttribute("role");
    const label = el.getAttribute("aria-label") || el.textContent?.trim().slice(0, 24) || "";
    const cls = typeof (el as HTMLElement).className === "string" ? (el as HTMLElement).className.trim().split(/\s+/).filter(Boolean)[0] : "";
    const head = `${tag}${cls ? `.${cls}` : ""}${role ? `[role=${role}]` : ""}${label ? `(${JSON.stringify(label)})` : ""}`;
    return anc ? `${head}@${anc}` : head;
  };

  const regionOf = (el: Element): string => {
    if (el.closest(".prompt")) return "prompt";
    if (el.closest('[data-eid="side"]')) return "side";
    if (el.closest(".fr-top")) return "toolbar";
    if (el.closest('[data-eid="connections"]')) return "connections";
    if (el.closest(".fr-center")) return "center";
    return "other";
  };

  /** Scroll-compensated coordinates so auto-scroll on focus does not invert reading order. */
  const docCoords = (el: Element): { top: number; left: number } => {
    const r = el.getBoundingClientRect();
    let scrollTop = window.scrollY;
    let scrollLeft = window.scrollX;
    for (let p = el.parentElement; p; p = p.parentElement) {
      scrollTop += p.scrollTop;
      scrollLeft += p.scrollLeft;
    }
    return { top: Math.round(r.top + scrollTop), left: Math.round(r.left + scrollLeft) };
  };

  const hiddenReasonOf = (el: Element): string | null => {
    if (el.closest("[inert]")) return "inside [inert]";
    if (el.closest('[aria-hidden="true"]')) return "inside [aria-hidden=true]";
    if (el.closest("[hidden]")) return "inside [hidden]";
    if (!el.checkVisibility({ checkOpacity: false, checkVisibilityCSS: true })) return "css-hidden";
    const r = el.getBoundingClientRect();
    if (r.width <= 0 || r.height <= 0) return `zero-rect(${r.width}x${r.height})`;
    return null;
  };

  const ringOf = (el: Element, restBoxShadow: string): { has: boolean; where: string; detail: string } => {
    const checkStyle = (target: Element, pseudo?: string): string | null => {
      const s = getComputedStyle(target, pseudo);
      const os = s.outlineStyle;
      const ow = parseFloat(s.outlineWidth);
      if (os !== "none" && ow >= 1) return `outline:${ow}px ${os} ${s.outlineColor}`;
      if (!pseudo && s.boxShadow !== "none" && s.boxShadow !== restBoxShadow) return `box-shadow:${s.boxShadow}`;
      if (pseudo && s.boxShadow !== "none") return `box-shadow:${s.boxShadow}`;
      return null;
    };
    const self = checkStyle(el);
    if (self) return { has: true, where: "self", detail: self };
    const before = checkStyle(el, "::before");
    if (before) return { has: true, where: "::before", detail: before };
    const after = checkStyle(el, "::after");
    if (after) return { has: true, where: "::after", detail: after };
    if (el.classList.contains("glass-switch__input")) {
      const track = el.parentElement?.querySelector(".glass-switch__track");
      if (track) {
        const trackHit = checkStyle(track);
        if (trackHit) return { has: true, where: "sibling(.glass-switch__track)", detail: trackHit };
      }
    }
    const cs = getComputedStyle(el);
    return { has: false, where: "none", detail: `outline:${cs.outlineWidth} ${cs.outlineStyle}, box-shadow:${cs.boxShadow}` };
  };

  return { describe, regionOf, docCoords, hiddenReasonOf, ringOf };
};

async function runReachAndRing(page: Page, sceneId: string): Promise<ReachData> {
  await resetFocusToStart(page);

  await page.evaluate(() => {
    (window as unknown as { __keysRefs: Element[] }).__keysRefs = [];
  });

  const visited: VisitedControl[] = [];
  let wrapped = false;
  let trapReason: string | null = null;
  let bodyBeats = 0;

  for (let step = 0; step < MAX_TABS; step++) {
    await page.keyboard.press("Tab");
    if (step === 0) await removeSentinel(page);

    const snap = await page.evaluate(
      ({ helpersSrc }) => {
        const { describe, regionOf, docCoords, hiddenReasonOf, ringOf } = eval(`(${helpersSrc})`)();
        const refs = (window as unknown as { __keysRefs: Element[] }).__keysRefs;
        const el = document.activeElement;
        if (!el || el === document.body || el === document.documentElement) {
          return { kind: "body" as const };
        }
        const firstIdx = refs.indexOf(el);
        if (firstIdx === 0 && refs.length > 0) {
          return { kind: "wrapped" as const };
        }
        if (firstIdx > 0) {
          return { kind: "repeat" as const, eid: describe(el), at: firstIdx };
        }
        refs.push(el);
        const { top, left } = docCoords(el);
        const hiddenReason = hiddenReasonOf(el);
        const ring = ringOf(el, "none");
        return {
          kind: "item" as const,
          item: {
            eid: describe(el),
            tag: el.tagName.toLowerCase(),
            role: el.getAttribute("role"),
            region: regionOf(el),
            // a pane, or a showcase card of the bento: each read top to bottom on its own
            group: el.closest("[data-pane-id]")?.getAttribute("data-pane-id") ?? el.closest(".show")?.getAttribute("data-eid") ?? null,
            overlay: el.closest(".chart") !== null,
            top,
            left,
            hiddenOrInert: hiddenReason !== null,
            hiddenReason,
            hasRing: ring.has,
            ringWhere: ring.where,
            ringDetail: ring.detail,
          },
        };
      },
      { helpersSrc: IN_PAGE_HELPERS.toString() },
    );

    if (snap.kind === "wrapped") {
      wrapped = true;
      break;
    }
    if (snap.kind === "body") {
      bodyBeats++;
      if (bodyBeats > 3) {
        trapReason = "Tab stayed on document.body";
        break;
      }
      continue;
    }
    bodyBeats = 0;
    if (snap.kind === "repeat") {
      trapReason = `focus trapped/cycled at ${snap.eid} (index ${snap.at}) without returning to start`;
      break;
    }
    visited.push(snap.item);
  }

  if (!wrapped && !trapReason) {
    trapReason = `exceeded ${MAX_TABS} Tabs without returning to start`;
  }

  // Re-verify box-shadow-only rings against rest state (avoids false-passing resting pill shadows when outline is none).
  const restShadows = await page.evaluate(() => {
    const refs = (window as unknown as { __keysRefs: Element[] }).__keysRefs;
    (document.activeElement as HTMLElement | null)?.blur?.();
    return refs.map((el) => getComputedStyle(el).boxShadow);
  });
  for (let i = 0; i < visited.length; i++) {
    const item = visited[i]!;
    if (item.hasRing && item.ringWhere === "self" && item.ringDetail.startsWith("box-shadow:")) {
      const rest = restShadows[i];
      if (item.ringDetail === `box-shadow:${rest}`) {
        item.hasRing = false;
        item.ringWhere = "none";
        item.ringDetail = `box-shadow unchanged from rest (${rest})`;
      }
    }
  }

  // Snapshot all visible enabled interactive controls in the toolbar, the book and a page BEFORE walking
  // composites with arrow keys (since `tablist` with `activateOnFocus` changes the active panel on ArrowRight).
  const unvisitedExpected: ExpectedControl[] = await page.evaluate(
    ({ helpersSrc, sceneId }) => {
      const { describe, hiddenReasonOf } = eval(`(${helpersSrc})`)();
      const refs = new Set((window as unknown as { __keysRefs: Element[] }).__keysRefs);

      const regions: [string, string[]][] = [
        ["toolbar", [".fr-top"]],
        ["open", ['[data-eid="trading"]', ...(sceneId.startsWith("connections") ? ['[data-eid="connections"] .connections-page'] : [])]],
      ];

      const selector = [
        "a[href]",
        "button:not(:disabled)",
        'input:not(:disabled):not([type="hidden"])',
        "select:not(:disabled)",
        "textarea:not(:disabled)",
        '[tabindex]:not([tabindex="-1"])',
        '[role="button"]:not([aria-disabled="true"])',
        '[role="tab"]:not([aria-disabled="true"])',
        '[role="switch"]:not([aria-disabled="true"])',
        '[role="combobox"]:not([aria-disabled="true"])',
        '[role="slider"]:not([aria-disabled="true"])',
        '[role="separator"]',
      ].join(",");

      const out: ExpectedControl[] = [];
      const seenEl = new Set<Element>();
      for (const [region, sels] of regions) {
        for (const sel of sels) {
          for (const container of document.querySelectorAll(sel)) {
            const list = container.matches(selector) ? [container, ...container.querySelectorAll(selector)] : [...container.querySelectorAll(selector)];
            for (const el of list) {
              if (seenEl.has(el)) continue;
              seenEl.add(el);
              if (hiddenReasonOf(el) !== null) continue;
              if ((el as HTMLButtonElement).disabled || el.getAttribute("aria-disabled") === "true") continue;
              if (refs.has(el)) continue;
              // Buttons with tabIndex=-1 inside a role=grid (e.g. Watchlist row flag buttons) delegate to grid keys.
              if ((el as HTMLElement).tabIndex === -1 && el.closest('[role="grid"]') !== null) continue;
              const comp = el.closest('[role="toolbar"], [role="tablist"]');
              out.push({
                region,
                eid: describe(el),
                inComposite: comp !== null,
                compositeRole: comp?.getAttribute("role") ?? null,
                tabIndex: (el as HTMLElement).tabIndex,
              });
            }
          }
        }
      }
      return out;
    },
    { helpersSrc: IN_PAGE_HELPERS.toString(), sceneId },
  );

  // Walk composite toolbars & tablists with arrow keys to verify roving-tabindex controls inside them are reachable.
  const arrowReached = new Set<string>();
  const composites = await page.evaluate(() => {
    const refs = (window as unknown as { __keysRefs: Element[] }).__keysRefs;
    const seen = new Set<Element>();
    const targets: HTMLElement[] = [];
    const out: { orientation: "horizontal" | "vertical"; count: number }[] = [];
    for (const el of refs) {
      const comp = el.closest('[role="toolbar"], [role="tablist"]');
      if (!comp || seen.has(comp)) continue;
      seen.add(comp);
      targets.push(el as HTMLElement);
      out.push({
        orientation: comp.getAttribute("aria-orientation") === "vertical" ? "vertical" : "horizontal",
        count: comp.querySelectorAll("button, a, [tabindex], [role=tab], [role=button]").length,
      });
    }
    (window as unknown as { __keysComposites?: HTMLElement[] }).__keysComposites = targets;
    return out;
  });

  for (let c = 0; c < composites.length; c++) {
    const comp = composites[c]!;
    await page.evaluate((idx) => {
      delete document.documentElement.dataset.input;
      (window as unknown as { __keysComposites: HTMLElement[] }).__keysComposites[idx]!.focus();
    }, c);
    const key = comp.orientation === "vertical" ? "ArrowDown" : "ArrowRight";
    const steps = Math.max(comp.count + 2, 10);
    for (let s = 0; s < steps; s++) {
      const eid = await page.evaluate(
        ({ helpersSrc }) => {
          const { describe } = eval(`(${helpersSrc})`)();
          const el = document.activeElement;
          return el && el !== document.body ? describe(el) : null;
        },
        { helpersSrc: IN_PAGE_HELPERS.toString() },
      );
      if (eid) arrowReached.add(eid);
      await page.keyboard.press(key);
    }
  }

  const missed = unvisitedExpected
    .filter((item) => !(item.inComposite && arrowReached.has(item.eid)))
    .map((item) => ({
      region: item.region,
      eid: item.eid,
      reason: item.inComposite
        ? `in ${item.compositeRole} but unreachable by Tab or Arrow keys (tabIndex=${item.tabIndex})`
        : `not visited by Tab (tabIndex=${item.tabIndex})`,
    }));

  const orderIssues = checkReadingOrder(visited);
  return { visited, wrapped, trapReason, missed, orderIssues };
}

const REGION_RANK: Record<string, number> = {
  side: 0,
  toolbar: 1,
  center: 3,
  connections: 3,
  prompt: 9,
  other: 9,
};

export function checkReadingOrder(visited: (Pick<VisitedControl, "eid" | "region" | "top" | "left"> & Partial<Pick<VisitedControl, "group" | "overlay">>)[]): string[] {
  const issues: string[] = [];
  const lastInRegion = new Map<string, { eid: string; top: number; left: number }>();
  let maxRank = -1;
  let maxRegion = "";
  for (const item of visited) {
    const rank = REGION_RANK[item.region] ?? 9;
    if (rank < maxRank) {
      issues.push(`${item.eid} (${item.region}) appeared after ${maxRegion}`);
    }
    if (rank > maxRank) {
      maxRank = rank;
      maxRegion = item.region;
    }
    if (item.overlay) continue;
    const place = item.group ? `${item.region}:${item.group}` : item.region;
    const prev = lastInRegion.get(place);
    if (prev) {
      if (item.top < prev.top - 8 || (Math.abs(item.top - prev.top) <= 8 && item.left < prev.left - 2)) {
        issues.push(`${item.eid} (${item.left},${item.top}) before ${prev.eid} (${prev.left},${prev.top}) in ${place}`);
      }
    }
    lastInRegion.set(place, { eid: item.eid, top: item.top, left: item.left });
  }
  return issues;
}

async function checkPointerFocusDrawsNone(page: Page, sceneId: string): Promise<{ pass: boolean; detail: string }> {
  // Drive solely with the pointer so `html[data-input="pointer"]` stays set (a keydown deletes `data-input`).
  // On desk scenes, open the interval menu by click then click its checked radio item so the menu closes and hands
  // focus back to `w.1.interval` while `data-input="pointer"` is active. Connections' cards and Compare each click a
  // control that stays: the free line's Show, Compare's Orders | Data.
  const targetSelector = ({ connections: '[data-eid="cx.data.free.show"]', "connections-compare": '[data-eid="view.flip"]' } as Record<string, string>)[sceneId] ?? '[data-eid="w.1.interval"]';
  const target = page.locator(targetSelector).first();
  if ((await target.count()) === 0) return { pass: false, detail: `no pointer test target ${targetSelector}` };

  const box = await target.boundingBox();
  if (!box) return { pass: false, detail: `${targetSelector} has no boundingBox` };
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
  await settle(page);
  if (!sceneId.startsWith("connections")) {
    const checked = page.locator('[data-eid="w.1.interval.menu"] [role="menuitemradio"][aria-checked="true"]').first();
    if ((await checked.count()) > 0) {
      const itemBox = await checked.boundingBox();
      if (itemBox) {
        await page.mouse.click(itemBox.x + itemBox.width / 2, itemBox.y + itemBox.height / 2);
        await settle(page);
      }
    }
  }
  const res = await page.evaluate((sel) => {
    const input = document.documentElement.dataset.input ?? "";
    const el = document.querySelector(sel) ?? document.activeElement;
    if (!el) return { ok: false, input, checks: ["no element"] };
    const checks: string[] = [];
    for (const [label, node, pseudo] of [
      ["el", el, undefined],
      ["::before", el, "::before"],
      ["::after", el, "::after"],
    ] as const) {
      const s = getComputedStyle(node, pseudo);
      if (s.outlineStyle !== "none" && parseFloat(s.outlineWidth) >= 1) {
        checks.push(`${label} drew ${s.outlineWidth} ${s.outlineStyle} ${s.outlineColor}`);
      }
    }
    return { ok: input === "pointer" && checks.length === 0, input, checks };
  }, targetSelector);

  if (!res.ok) {
    return { pass: false, detail: `data-input=${res.input}; ${res.checks.join(", ") || "failed"}` };
  }
  return { pass: true, detail: `data-input=pointer, no focus outline on ${targetSelector}` };
}

async function checkEscAndReturn(browser: Browser, base: string): Promise<Row[]> {
  const rows: Row[] = [];
  const cases: {
    scene: string;
    name: string;
    trigger: string;
    popup: string;
    openKey: "Enter" | "Space" | "Shift+F10";
    fallbackKey?: "ContextMenu" | "Space";
  }[] = [
    { scene: "frame", name: "esc-return:symbol-search", trigger: '[data-eid="toolbar.symbol"]', popup: '[data-eid="search"]', openKey: "Enter" },
    { scene: "frame", name: "esc-return:interval-menu", trigger: '[data-eid="w.1.interval"]', popup: '[data-eid="w.1.interval.menu"]', openKey: "Enter" },
    { scene: "frame", name: "esc-return:indicators", trigger: '[data-eid="w.1.indicators"]', popup: '[data-eid="indicators"]', openKey: "Enter" },
    { scene: "frame", name: "esc-return:chart-context-menu", trigger: '[data-pane-id] .chart', popup: '.ctxmenu[data-eid="pane.menu"]', openKey: "Shift+F10", fallbackKey: "ContextMenu" },
    { scene: "frame", name: "esc-return:settings", trigger: '[data-eid="w.1.settings"]', popup: '[data-eid="chart.settings"]', openKey: "Enter" },
    { scene: "connections", name: "esc-return:link-sheet", trigger: '[data-eid="prov.ibkr.link"]', popup: '[data-eid="link.sheet"]', openKey: "Space" },
  ];

  for (const c of cases) {
    const page = await openScene(browser, base, c.scene);
    try {
      const found = await page.evaluate((sel) => {
        delete document.documentElement.dataset.input;
        const el = document.querySelector<HTMLElement>(sel);
        if (!el) return false;
        el.scrollIntoView({ block: "center" });
        el.focus();
        return document.activeElement === el;
      }, c.trigger);
      if (!found) {
        rows.push({ scene: c.scene, check: c.name, status: "FAIL", detail: `trigger ${c.trigger} missing or not focusable` });
        continue;
      }

      await page.keyboard.press(c.openKey);
      let opened = await shown(page, c.popup);
      if (!opened && c.fallbackKey) {
        await page.keyboard.press(c.fallbackKey);
        opened = await shown(page, c.popup);
      }
      if (!opened) {
        const msg = c.name === "esc-return:chart-context-menu" ? `unreachable by keyboard (${c.openKey}/${c.fallbackKey}) on ${c.trigger}` : `${c.popup} did not open on ${c.openKey} from ${c.trigger}`;
        rows.push({ scene: c.scene, check: c.name, status: "FAIL", detail: msg });
        continue;
      }

      await page.keyboard.press("Escape");
      const stillOpen = await shown(page, c.popup);
      if (stillOpen) {
        rows.push({ scene: c.scene, check: c.name, status: "FAIL", detail: `${c.popup} stayed open after Escape` });
        continue;
      }

      const returned = await page.evaluate((sel) => {
        const trigger = document.querySelector(sel);
        const active = document.activeElement;
        const activeEid = active?.getAttribute("data-eid") ?? active?.tagName.toLowerCase() ?? "null";
        return { ok: active === trigger, activeEid };
      }, c.trigger);

      if (!returned.ok) {
        rows.push({ scene: c.scene, check: c.name, status: "FAIL", detail: `Escape closed ${c.popup} but focus landed on ${returned.activeEid} instead of ${c.trigger}` });
        continue;
      }

      rows.push({ scene: c.scene, check: c.name, status: "PASS", detail: `opened via ${c.openKey}, Escape closed ${c.popup}, focus returned to ${c.trigger}` });
    } finally {
      await page.close();
    }
  }
  return rows;
}

async function checkActivate(browser: Browser, base: string): Promise<Row[]> {
  const rows: Row[] = [];

  // 1. Enter and Space activate focused buttons (tested on the Watchlist's Add button, then the chart's Maximize toggle).
  {
    const page = await openScene(browser, base, "frame");
    try {
      const issues: string[] = [];

      // A plain button: watchlist.add
      await page.evaluate(() => {
        delete document.documentElement.dataset.input;
        document.querySelector<HTMLElement>('[data-eid="watchlist.add"]')?.focus();
      });
      await page.keyboard.press("Enter");
      if (!(await shown(page, '[data-eid="search"]'))) {
        issues.push("watchlist.add Enter did not open search");
      }
      await page.keyboard.press("Escape");
      await settle(page);

      await page.evaluate(() => document.querySelector<HTMLElement>('[data-eid="watchlist.add"]')?.focus());
      await page.keyboard.press("Space");
      if (!(await shown(page, '[data-eid="search"]'))) {
        issues.push("watchlist.add Space did not open search");
      }
      await page.keyboard.press("Escape");
      await settle(page);

      // A toggle with aria-pressed: the chart's Maximize, drawn while the layout holds more than one pane
      await page.evaluate(() => document.querySelector<HTMLElement>('[data-eid="bottom.maximize"]')?.focus());
      await page.keyboard.press("Enter");
      await settle(page);
      const afterEnter = await page.evaluate(() => document.querySelector('[data-eid="bottom.maximize"]')?.getAttribute("aria-pressed"));
      if (afterEnter !== "true") issues.push(`bottom.maximize Enter did not activate (aria-pressed=${afterEnter})`);

      await page.keyboard.press("Space");
      await settle(page);
      const afterSpace = await page.evaluate(() => document.querySelector('[data-eid="bottom.maximize"]')?.getAttribute("aria-pressed"));
      if (afterSpace !== "false") issues.push(`bottom.maximize Space did not activate (aria-pressed=${afterSpace})`);

      rows.push({
        scene: "frame",
        check: "activate:buttons",
        status: issues.length === 0 ? "PASS" : "FAIL",
        detail: issues.length === 0 ? "Enter and Space activated watchlist.add and bottom.maximize" : issues.join("; "),
      });
    } finally {
      await page.close();
    }
  }

  // 2. Arrow keys move within a menu (interval menu).
  {
    const page = await openScene(browser, base, "frame");
    try {
      await page.evaluate(() => {
        delete document.documentElement.dataset.input;
        document.querySelector<HTMLElement>('[data-eid="w.1.interval"]')?.focus();
      });
      await page.keyboard.press("Enter");
      await until(page, "no interval menu", () => page.locator('[data-eid="w.1.interval.menu"]').isVisible());
      const hits: string[] = [];
      for (const k of ["ArrowDown", "ArrowDown", "ArrowUp"]) {
        await page.keyboard.press(k);
        const h = await page.evaluate(() => {
          const menu = document.querySelector('[data-eid="w.1.interval.menu"]');
          const item = menu?.querySelector("[data-highlighted]") ?? (menu?.contains(document.activeElement) ? document.activeElement : null);
          return item?.getAttribute("data-eid") ?? item?.getAttribute("aria-label") ?? item?.textContent?.trim() ?? "none";
        });
        hits.push(`${k}->${h}`);
      }
      const unique = new Set(hits.map((h) => h.split("->")[1])).size;
      const ok = unique >= 2 && !hits.some((h) => h.endsWith("->none"));
      rows.push({
        scene: "frame",
        check: "activate:menu-arrows",
        status: ok ? "PASS" : "FAIL",
        detail: `w.1.interval.menu: ${hits.join(", ")}`,
      });
    } finally {
      await page.close();
    }
  }

  // 3. Arrow keys move within a tab list (Compare's class tabs).
  {
    const page = await openScene(browser, base, "connections-compare");
    try {
      await page.evaluate(() => {
        delete document.documentElement.dataset.input;
        document.querySelector<HTMLElement>('[data-eid="tab.equity"]')?.focus();
      });
      await page.keyboard.press("ArrowRight");
      await settle(page);
      const afterRight = await page.evaluate(() => ({
        focused: document.activeElement?.getAttribute("data-eid") ?? "none",
        selected: document.querySelector('[data-eid="tabs"] [aria-selected="true"]')?.getAttribute("data-eid") ?? "none",
      }));
      await page.keyboard.press("ArrowLeft");
      await settle(page);
      const afterLeft = await page.evaluate(() => ({
        focused: document.activeElement?.getAttribute("data-eid") ?? "none",
        selected: document.querySelector('[data-eid="tabs"] [aria-selected="true"]')?.getAttribute("data-eid") ?? "none",
      }));
      const ok = afterRight.focused !== "tab.equity" && afterRight.focused !== "none" && afterLeft.focused === "tab.equity";
      rows.push({
        scene: "connections-compare",
        check: "activate:tablist-arrows",
        status: ok ? "PASS" : "FAIL",
        detail: `ArrowRight->${afterRight.focused}(selected:${afterRight.selected}), ArrowLeft->${afterLeft.focused}(selected:${afterLeft.selected})`,
      });
    } finally {
      await page.close();
    }
  }

  return rows;
}

if (import.meta.main) {
  const outDir = process.argv[2];
  if (!outDir || outDir.startsWith("--")) throw new Error("usage: keys.ts <out dir>");
  mkdirSync(outDir, { recursive: true });

  const { base, close } = await serveProd();
  const browser = await chromium.launch({ channel: "chrome", headless: true });
  const rows: Row[] = [];

  try {
    for (const sceneId of REACH_SCENES) {
      const page = await openScene(browser, base, sceneId);
      try {
        const reach = await runReachAndRing(page, sceneId);
        const hiddenHits = reach.visited.filter((v) => v.hiddenOrInert);
        const reachFailures: string[] = [];
        if (!reach.wrapped) reachFailures.push(reach.trapReason ?? "did not wrap to start");
        if (hiddenHits.length > 0) reachFailures.push(`hidden/inert visited: ${hiddenHits.map((h) => `${h.eid}(${h.hiddenReason})`).join(", ")}`);
        if (reach.orderIssues.length > 0) reachFailures.push(`order: ${reach.orderIssues.join("; ")}`);
        if (reach.missed.length > 0) reachFailures.push(`missed: ${reach.missed.map((m) => `${m.region}:${m.eid}[${m.reason}]`).join(", ")}`);

        const orderList = reach.visited.map((v) => v.eid).join(" -> ");
        rows.push({
          scene: sceneId,
          check: "reach",
          status: reachFailures.length === 0 ? "PASS" : "FAIL",
          detail: reachFailures.length === 0 ? `visited=${reach.visited.length}; order=[${orderList}]` : `${reachFailures.join(" | ")}; order=[${orderList}]`,
        });

        const noRing = reach.visited.filter((v) => !v.hasRing);
        const wrapperRings = reach.visited.filter((v) => v.hasRing && (v.ringWhere.startsWith("parent") || v.ringWhere.startsWith("sibling")));
        const ptr = await checkPointerFocusDrawsNone(page, sceneId);
        const ringFailures: string[] = [];
        if (noRing.length > 0) ringFailures.push(`missing ring: ${noRing.map((v) => `${v.eid}(${v.ringDetail})`).join(", ")}`);
        if (wrapperRings.length > 0) ringFailures.push(`non-self ring: ${wrapperRings.map((v) => `${v.eid}[${v.ringWhere}:${v.ringDetail}]`).join(", ")}`);
        if (!ptr.pass) ringFailures.push(`pointer focus: ${ptr.detail}`);
        rows.push({
          scene: sceneId,
          check: "ring",
          status: ringFailures.length === 0 ? "PASS" : "FAIL",
          detail: ringFailures.length === 0 ? `all ${reach.visited.length} tab stops draw ring; ${ptr.detail}` : ringFailures.join(" | "),
        });
      } finally {
        await page.close();
      }
    }

    rows.push(...(await checkEscAndReturn(browser, base)));
    rows.push(...(await checkActivate(browser, base)));
  } finally {
    await browser.close();
    await close();
  }

  const outPath = join(outDir, "keys.tsv");
  const lines = ["scene\tcheck\tstatus\tdetail", ...rows.map(formatRow)];
  writeFileSync(outPath, `${lines.join("\n")}\n`);
  const fails = rows.filter((r) => r.status === "FAIL").length;
  console.log(`${rows.length} checks, ${fails} fails: ${outPath}`);
  for (const r of rows) console.log(`${r.scene}\t${r.check}\t${r.status}\t${r.detail}`);
  process.exitCode = fails;
}
