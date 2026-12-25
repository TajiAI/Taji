// `frame_gate.sh`'s `csp`, `own` and `refused` rows, in Taji's own window (`window/`, attached to the gate's kernel as
// `ui/walk/window.ts` launches it) on the desk the `draws` row left with an `outsider.levels` pane. `csp`: in that
// pane's frame a `fetch`, a `WebSocket` and an image of the kernel's own origin each fail on a policy violation, where
// the page loads the same fetch and image (one of `ui/dist`'s). `own`: `echo`'s pane, added from the gallery, posts its own verb
// `echo/say` and shows its node. `refused`: each probe button shows its refusal, and `echo`'s pane, closed and added
// again (a new frame reading the node afresh), still shows the `own` row's text.
// Closing the window quits Taji. Each check one `PASS|FAIL  <words>` line.
//
//   bun walk/frame/floor.ts <base url> <text>   (env TAJI_WIRE, TAJI_STATE_DIR, TAJI_BIN)
import { readdirSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { _electron, type Frame, type Page } from "playwright-core";
import { within } from "../within";

const [base, text] = process.argv.slice(2) as [string, string];
const ROOT = join(import.meta.dir, "../../..");
const WAIT = 60_000;
// An image the page's bundle carries, served under `/app/` by the kernel built from it.
const IMAGE = `/app/assets/${readdirSync(join(ROOT, "ui/dist/assets")).find((name) => name.endsWith(".svg"))}`;

let failed = 0;
const line = (ok: boolean, words: string) => {
  if (!ok) failed++;
  console.log(`${ok ? "PASS" : "FAIL"}  ${words}`);
};

async function frameAt(page: Page, path: string): Promise<Frame> {
  for (const end = Date.now() + WAIT; Date.now() < end; await page.waitForTimeout(100)) {
    const frame = page.frames().find((one) => one.url().includes(path));
    if (frame) return frame;
  }
  throw new Error(`no frame at ${path}`);
}

/** The frame of the shown iframe at `path`: `echo`'s hidden home frame, where its items run, holds the same URL as its pane's. */
async function shownFrame(page: Page, path: string): Promise<Frame> {
  const held = await page.waitForSelector(`iframe.framed[src*="${path}"]`, { timeout: WAIT });
  const frame = await held.contentFrame();
  if (!frame) throw new Error(`no frame at ${path}`);
  return frame;
}

/** The text at `eid` in `frame` once it is not empty. */
async function said(frame: Frame, eid: string): Promise<string> {
  const at = frame.locator(`[data-eid="${eid}"]`);
  await at.filter({ hasText: /\S/ }).waitFor({ timeout: WAIT });
  return (await at.innerText()).trim();
}

/** `kind` added to the layout from the dock's gallery, the gallery closed again. The dock opens by its key: focus in it holds it, where a pointer has 300 ms to reach it. */
async function addKind(page: Page, kind: string) {
  await page.locator('[data-eid="dock.handle"]').press("ControlOrMeta+Alt+KeyB", { timeout: WAIT });
  await page.locator('[data-eid="dock"] .dock-app:focus').waitFor({ timeout: WAIT });
  await page.locator('[data-eid="dock.library"]').click({ timeout: WAIT });
  await page.locator(`[data-eid="gallery.card.${kind}"]`).click({ timeout: WAIT });
  await page.keyboard.press("Escape");
}

const electron = createRequire(join(ROOT, "window/package.json"))("electron") as string;
const app = await within(_electron.launch({ executablePath: electron, args: [join(ROOT, "window")], chromiumSandbox: true, env: { ...process.env } as Record<string, string> }), 60_000, "Electron's launch");
try {
  const page = await within(app.firstWindow(), 60_000, "the first window");
  await page.waitForURL((u) => u.toString().startsWith(`${base}/app/`), { timeout: 60_000 });
  const outsider = await frameAt(page, "/plugin/outsider/frame");

  const control = await page.evaluate(
    async ([origin, image]) => {
      const fetched = await fetch(`${origin}/app/`).then((r) => r.status, String);
      const loaded = await new Promise<boolean>((done) => Object.assign(new Image(), { onload: () => done(true), onerror: () => done(false), src: `${origin}${image}` }));
      return { fetched, loaded };
    },
    [base, IMAGE] as const,
  );
  const framed = await outsider.evaluate(
    async ([origin, image, wait]) => {
      const seen: string[] = [];
      document.addEventListener("securitypolicyviolation", (e) => seen.push(e.effectiveDirective));
      const fetched = await fetch(`${origin}/app/`).then(() => "fetched", () => "failed");
      const socket = await new Promise<string>((done) => {
        const ws = new WebSocket(`${origin.replace(/^http/, "ws")}/ws/live`);
        ws.onopen = () => done("opened");
        ws.onerror = () => done("failed");
      });
      const loaded = await new Promise<string>((done) => Object.assign(new Image(), { onload: () => done("loaded"), onerror: () => done("failed"), src: `${origin}${image}` }));
      // A violation is told in a task of its own, after the refusal it names.
      for (const end = Date.now() + wait; seen.length < 3 && Date.now() < end; ) await new Promise((wake) => setTimeout(wake, 20));
      return { fetched, socket, loaded, seen: seen.sort() };
    },
    [base, IMAGE, WAIT] as const,
  );
  line(
    control.fetched === 200 && control.loaded && framed.fetched === "failed" && framed.socket === "failed" && framed.loaded === "failed" && framed.seen.join(" ") === "connect-src connect-src img-src",
    `csp: the page fetches /app/ (${control.fetched}) and loads ${IMAGE} (${control.loaded}); the frame's fetch ${framed.fetched}, WebSocket ${framed.socket}, image ${framed.loaded}, violations ${framed.seen.join(", ") || "none"}`,
  );

  await addKind(page, "echo.say");
  const echo = await shownFrame(page, "/plugin/echo/frame");
  await echo.locator('[data-eid="echo.say.text"]').fill(text, { timeout: WAIT });
  await echo.locator('[data-eid="echo.say.send"]').click();
  await echo.locator('[data-eid="echo.said"]').filter({ hasText: text }).waitFor({ timeout: WAIT }).catch(() => {});
  const shown = await echo.locator('[data-eid="echo.said"]').innerText();
  line(shown === text, `own: echo's pane posts echo/say and its node shows "${shown}"`);

  await echo.locator('[data-eid="echo.probe.ask"]').click();
  const asked = await said(echo, "echo.probe.ask.said");
  line(asked === "403 scope", `refused: echo's outsider/ask is ${asked}`);
  for (const [probe, want, what] of [
    ["place", "403 scope", "trading/taji_sim/draft/place"],
    ["link", "403 scope", "a read of link"],
    ["quotes", "403 scope", "a get of quotes"],
    ["say", "403 scope", "outsider's echo/say"],
  ] as const) {
    await outsider.locator(`[data-eid="outsider.probe.${probe}"]`).click({ timeout: WAIT });
    const answer = await said(outsider, `outsider.probe.${probe}.said`);
    line(answer === want, `refused: ${what} is ${answer}`);
  }
  await page.locator('.pane[data-kind="echo.say"] [data-eid="pane.close"]').click({ timeout: WAIT });
  await page.waitForFunction((src) => ![...document.querySelectorAll(`iframe[src*="${src}"]`)].some((one) => !one.closest("[hidden]")), "/plugin/echo/frame", { timeout: WAIT });
  await addKind(page, "echo.say");
  const again = await shownFrame(page, "/plugin/echo/frame");
  const still = await said(again, "echo.said");
  line(still === text, `refused: echo's pane, added again, shows its node "${still}"`);
} catch (e) {
  line(false, `the floor rows threw: ${String(e)}`);
} finally {
  await within(app.close(), 60_000, "Electron's close").catch(() => app.process().kill("SIGKILL"));
}
process.exit(failed);
