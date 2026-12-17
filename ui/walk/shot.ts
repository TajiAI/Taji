// One pane's picture for the docs, on the active desk. A chart is shot in headless Chromium once its bars and any plugin layer are drawn, at
// 1440 by 900 and scale 2, its live clock and liveness line hidden, as they say when the shot was taken, not what it
// shows. Any other pane is shot in Taji's own window (`window/`, attached to the kernel as `ui/walk/window.ts` launches
// it), the only page that mounts a plugin's frame, at 1440 by 900 and the display's scale (a page's emulated scale
// does not reach the frame's process), once nothing in it is `data-pending` and a plugin's frame shows its body. With
// `TAJI_CLOCK` set, as the kernel reads it (`docs_capture.sh` passes its own), the page's clock is the kernel's: `<instant>` fixes `Date` at
// that instant with timers running, `<instant>@<unix seconds>` starts at the instant's moment now and flows.
// A pane showing a fault (`.lg-fault`) or a stale layer is refused, naming each mark: no picture of a failure is taken.
// Both pages prefer reduced motion, so an animation (the orb) is one still frame and a recapture draws it the same.
//
//   bun ui/walk/shot.ts <base url> <token> <out png> <pane id>   (a pane not a chart: env TAJI_WIRE, TAJI_STATE_DIR, TAJI_BIN)
import { createRequire } from "node:module";
import { join } from "node:path";
import { _electron, chromium, type Locator } from "playwright-core";
import { within } from "./within";

const [base, token, out, paneId] = process.argv.slice(2) as [string, string, string, string];
const ROOT = join(import.meta.dir, "../..");
const pin = process.env.TAJI_CLOCK;
type Clock = Pick<import("playwright-core").Page["clock"], "install" | "setFixedTime">;
// Sets a page's clock to the kernel's: fixed for a bare instant, else the instant plus the real time since its anchor.
const pinClock = async (clock: Clock, value: string) => {
  const [instant, anchor] = value.split("@");
  if (anchor === undefined) return clock.setFixedTime(new Date(instant!));
  if (anchor === "" || Number.isNaN(Number(anchor))) throw new Error(`TAJI_CLOCK=${JSON.stringify(value)} is not <RFC 3339 instant>[@<unix seconds>]`);
  return clock.install({ time: new Date(Date.parse(instant!) + Date.now() - Number(anchor) * 1000) });
};
// A picture of a pane that says it is faulted or stale documents a failure: refuse it, naming each mark.
const refuseMarks = async (pane: Locator) => {
  const marks = await pane.locator('.lg-fault, [data-eid="pane.legend.stale"]').evaluateAll((els) =>
    els.map((el) => (el.getAttribute("aria-label") ?? el.textContent ?? "") + (el.getAttribute("data-tip") ? `: ${el.getAttribute("data-tip")}` : "")),
  );
  if (marks.length) throw new Error(`pane ${paneId} shows ${marks.length} fault or stale mark(s), no picture taken:\n${marks.join("\n")}`);
};
const asked = async (method: string, path: string, body: object = {}) => {
  const answer = await fetch(`${base}${path}`, { method, headers: { "x-taji-token": token, "content-type": "application/json" }, ...(method === "POST" && { body: JSON.stringify(body) }) });
  if (!answer.ok) throw new Error(`${path} answered ${answer.status}: ${await answer.text()}`);
  return answer.json();
};
const { active } = (await asked("GET", "/")) as { active: string };
const { panes } = (await asked("GET", `/read/desk/${active}/layout`)) as { panes: { paneId: number; kind: string; origin?: unknown }[] };
const listed = panes.find((one) => String(one.paneId) === paneId);
const kind = listed?.kind;
if (!kind) throw new Error(`desk ${active} has no pane ${paneId}`);
const PANE = `[data-eid="pane"][data-pane-id="${paneId}"]`;
// An installed plugin's pane, a `GET /read/plugins` row's `ui.panes`, draws in a frame (`ui/src/shell/installed.tsx`).
const plugins = (await asked("GET", "/read/plugins")) as { ui?: { panes: { kind: string }[] } | null }[];
const framed = plugins.some((row) => row.ui?.panes.some((one) => one.kind === kind));

if (kind === "chart") {
  const { url } = (await asked("POST", "/verb/ui/open")) as { url: string };
  // Headless Chromium draws WebGL on SwiftShader, the CPU, unless told to use the GPU: a live chart's frames
  // then take a second each, and a pane is never still across the two frames an element shot waits for.
  const browser = await chromium.launch({ headless: true, args: ["--enable-gpu"] });
  try {
    const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2, reducedMotion: "reduce" });
    page.on("pageerror", (e) => console.error("pageerror:", e.message));
    if (pin) await pinClock(page.clock, pin);
    await page.goto(`${url}&view=desk`, { waitUntil: "domcontentloaded" });
    const pane = page.locator(PANE);
    await pane.locator("canvas[data-bars]").first().waitFor({ timeout: 30_000 });
    await page.waitForFunction(
      (sel) => Number(document.querySelector(sel)?.getAttribute("data-bars") ?? 0) > 0 && document.querySelector("[data-pending]") === null,
      `${PANE} canvas[data-bars]`,
      { timeout: 30_000 },
    );
    // A plugin layer (the layout row's `origin`, or a legend row with a plugin badge) draws once its own read of its product
    // answers, after the bars and, over a long span, tens of seconds later: wait until the window shows one drawn, a level's
    // label or a raster's, circles' or rects' `data-layer-shapes`. The badge alone mounts after the bars count on some runs.
    await page.waitForFunction(
      ([sel, layered]) => {
        const pane = document.querySelector(sel);
        if (!layered && !pane?.querySelector('[data-eid="pane.legend.plugin"]')) return true;
        return pane?.querySelector('[data-eid="pane.layer.label"]') != null || Boolean(pane?.querySelector<HTMLElement>("canvas[data-bars]")?.dataset.layerShapes);
      },
      [PANE, listed?.origin != null] as const,
      { timeout: 90_000 },
    );
    // The page's CSP refuses an injected stylesheet; an element's own style is not one.
    await pane.locator('[data-eid="pane.legend.liveness"], [data-eid="bottom.zone"] .num').evaluateAll((els) => els.forEach((el) => ((el as HTMLElement).style.visibility = "hidden")));
    // The last frame lands after the bars count: one more beat before the picture.
    await page.waitForTimeout(1500);
    await refuseMarks(pane);
    await pane.screenshot({ path: out });
  } finally {
    await browser.close();
  }
} else {
  // A first run's window opens on the welcome; continued past it (`ui/src/shell/first.ts`), on the desk.
  await asked("POST", "/verb/ui/settings/set", { key: "taji.welcomed", value: true });
  const electron = createRequire(join(ROOT, "window/package.json"))("electron") as string;
  // `chromiumSandbox`: as `window.ts` launches it, for the reason it gives.
  const app = await within(_electron.launch({ executablePath: electron, args: [join(ROOT, "window")], chromiumSandbox: true, env: { ...process.env } as Record<string, string> }), 60_000, "Electron's launch");
  try {
    const page = await within(app.firstWindow(), 60_000, "the first window");
    page.on("pageerror", (e) => console.error("pageerror:", e.message));
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.waitForURL((u) => u.toString().startsWith(`${base}/app/`), { timeout: 60_000 });
    // The window loads before a clock can be installed on its context: loaded anew on a fresh nonce (a reload's has been
    // spent), the page runs on the kernel's time from its start.
    if (pin) {
      await pinClock(app.context().clock, pin);
      const { url } = (await asked("POST", "/verb/ui/open")) as { url: string };
      await page.goto(url, { waitUntil: "domcontentloaded" });
    }
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.setContentSize(1440, 900));
    const pane = page.locator(PANE);
    await pane.waitFor({ timeout: 30_000 });
    await page.waitForFunction(() => document.querySelector("[data-pending]") === null, null, { timeout: 30_000 });
    if (framed) await (await pane.locator("iframe.framed").elementHandle({ timeout: 30_000 }))!.contentFrame().then((frame) => frame!.waitForSelector("#root > *", { timeout: 30_000 }));
    await refuseMarks(pane);
    await pane.screenshot({ path: out });
  } finally {
    await within(app.close(), 30_000, "Electron's close").catch(() => app.process().kill("SIGKILL"));
  }
}
