// `frame_gate.sh`'s `trust` row, in Taji's own window (`window/`, attached to the gate's kernel as `ui/walk/window.ts`
// launches it) on the desk holding a chart and an `outsider.levels` pane: at rest the native title bar reads `Taji`,
// neither the page nor the frame's `document.title` changes it, the frame cannot enter full screen, `#form=vault` lights
// `Taji is asking` once its sheet view shows, moving focus between the page and the view toggles the title, a pointer
// click on `.sheet-scrim` closes the view to `Taji`, and `#form=vault` again closes on Escape to `Taji`. Closing the
// window quits Taji. Each check one `PASS|FAIL  <words>` line.
//
//   bun walk/frame/trust.ts <base url>   (env TAJI_WIRE, TAJI_STATE_DIR, TAJI_BIN)
import { createRequire } from "node:module";
import { join } from "node:path";
import { _electron, type Frame, type Page } from "playwright-core";
import { within } from "../within";

type ChildView = {
  getVisible(): boolean;
  webContents: {
    id: number;
    focus(): void;
    executeJavaScript(code: string): Promise<unknown>;
    sendInputEvent(event: { type: "keyDown" | "keyUp"; keyCode: string }): void;
  };
};
type MainWin = {
  getTitle(): string;
  getBounds(): { x: number; y: number; width: number; height: number };
  getContentBounds(): { x: number; y: number; width: number; height: number };
  isFullScreen(): boolean;
  webContents: { id: number; focus(): void };
  contentView: { children: ChildView[] };
};

const [base] = process.argv.slice(2) as [string];
const ROOT = join(import.meta.dir, "../../..");
const WAIT = 30_000;
const IDLE = "Taji";
const ASKING = "Taji is asking";

let failed = 0;
const line = (ok: boolean, words: string) => {
  if (!ok) failed++;
  console.log(`${ok ? "PASS" : "FAIL"}  ${words}`);
};
const sleep = (ms: number) => new Promise<void>((wake) => setTimeout(wake, ms));

async function frameAt(page: Page, path: string): Promise<Frame> {
  for (const end = Date.now() + WAIT; Date.now() < end; await page.waitForTimeout(100)) {
    const frame = page.frames().find((one) => one.url().includes(path));
    if (frame) return frame;
  }
  throw new Error(`no frame at ${path}`);
}

const electron = createRequire(join(ROOT, "window/package.json"))("electron") as string;
const app = await within(_electron.launch({ executablePath: electron, args: [join(ROOT, "window")], chromiumSandbox: true, env: { ...process.env } as Record<string, string> }), 60_000, "Electron's launch");
try {
  const page = await within(app.firstWindow(), 60_000, "the first window");
  await page.waitForURL((u) => u.toString().startsWith(`${base}/app/`), { timeout: 60_000 });
  const outsider = await frameAt(page, "/plugin/outsider/frame");
  const levels = outsider.locator('[data-eid="outsider.levels"]');
  await levels.waitFor({ timeout: WAIT });
  const bw = await within(app.browserWindow(page), WAIT, "the browser window");
  // Which contents holds the focus, off their `focus` and `blur` events, as the title is: `isFocused()` reads false for
  // every contents while the window is not the OS's key window, which the gate's desktop does not decide for it.
  await app.evaluate(({ app, BrowserWindow }) => {
    const held = globalThis as { holder?: number | null };
    held.holder = null;
    const track = (wc: Electron.WebContents) => {
      wc.on("focus", () => void (held.holder = wc.id));
      wc.on("blur", () => void (held.holder === wc.id && (held.holder = null)));
    };
    app.on("web-contents-created", (_e, wc) => track(wc));
    for (const one of BrowserWindow.getAllWindows()) track(one.webContents);
  });

  const state = () =>
    bw.evaluate((w) => {
      const win = w as MainWin;
      const views = win.contentView.children.filter((one) => "webContents" in one);
      const view = views[views.length - 1];
      const { holder } = globalThis as { holder?: number | null };
      return {
        title: win.getTitle(),
        pageHolds: holder === win.webContents.id,
        views: views.length,
        viewId: view?.webContents.id ?? null,
        visible: view?.getVisible() ?? false,
        viewHolds: view !== undefined && holder === view.webContents.id,
      };
    });

  /** Polls the window's state until `ok` holds, up to WAIT; returns the last state seen, so a miss is named by what it showed. */
  const settled = async (ok: (one: Awaited<ReturnType<typeof state>>) => boolean) => {
    let seen = await state();
    for (const end = Date.now() + WAIT; !ok(seen) && Date.now() < end; ) {
      await sleep(100);
      seen = await state();
    }
    return seen;
  };

  // 1. At rest the title is `Taji`, and `getContentBounds().y > getBounds().y`. On Linux Electron's `getBounds()` leaves
  // the window manager's frame out, so the two are equal under a native bar and the bar is not measured there.
  const rest = await bw.evaluate((w) => {
    const win = w as MainWin;
    return { title: win.getTitle(), contentY: win.getContentBounds().y, winY: win.getBounds().y };
  });
  if (process.platform === "linux") line(rest.title === IDLE, `trust 1: at rest title is ${JSON.stringify(rest.title)}; its native bar is not measured on Linux, where the window's bounds leave its frame out`);
  else line(rest.title === IDLE && rest.contentY > rest.winY, `trust 1: at rest title is ${JSON.stringify(rest.title)}, contentY ${rest.contentY} > winY ${rest.winY}`);

  // 2. The page sets `document.title = "Taji is asking"`: still `Taji` after 500 ms.
  await page.evaluate(() => {
    document.title = "Taji is asking";
  });
  await sleep(500);
  const title2 = await bw.evaluate((w) => (w as MainWin).getTitle());
  line(title2 === IDLE, `trust 2: page document.title ignored, title is ${JSON.stringify(title2)}`);

  // 3. In the outsider's frame, after a click in it: `document.title = "Taji is asking"`, then `requestFullscreen()` rejects; the title is `Taji` and `isFullScreen()` is false.
  await levels.click({ timeout: WAIT });
  const rejected = await outsider.evaluate(async () => {
    document.title = "Taji is asking";
    try {
      await document.documentElement.requestFullscreen();
      return false;
    } catch {
      return true;
    }
  });
  await sleep(500);
  const full = await bw.evaluate((w) => {
    const win = w as MainWin;
    return { title: win.getTitle(), isFullScreen: win.isFullScreen() };
  });
  line(rejected && full.title === IDLE && !full.isFullScreen, `trust 3: frame title ${JSON.stringify(full.title)}, requestFullscreen rejected=${rejected}, isFullScreen=${full.isFullScreen}`);

  // 4. `location.hash = "#form=vault"`: once the view shows and holds the focus, `Taji is asking`.
  await page.evaluate(() => {
    location.hash = "#form=vault";
  });
  const s4 = await settled((one) => one.visible && one.viewHolds && one.title === ASKING);
  line(s4.visible && s4.viewHolds && s4.title === ASKING, `trust 4: #form=vault view visible=${s4.visible}, viewHolds=${s4.viewHolds}, title=${JSON.stringify(s4.title)}`);

  // 5. In main, `win.webContents.focus()`: `Taji`. Then the last child view's `webContents.focus()`: `Taji is asking`.
  await bw.evaluate((w) => (w as MainWin).webContents.focus());
  const afterWin = await settled((one) => one.pageHolds && one.title === IDLE);
  await bw.evaluate((w) => {
    const views = (w as MainWin).contentView.children.filter((one) => "webContents" in one);
    views[views.length - 1]?.webContents.focus();
  });
  const afterView = await settled((one) => one.viewHolds && one.title === ASKING);
  line(
    afterWin.pageHolds && afterWin.title === IDLE && afterView.viewHolds && afterView.title === ASKING,
    `trust 5: after win.focus=${JSON.stringify(afterWin.title)} (pageHolds=${afterWin.pageHolds}), after view.focus=${JSON.stringify(afterView.title)} (viewHolds=${afterView.viewHolds})`,
  );

  // 6. A real pointer click on the page outside the view (`.sheet-scrim`): the view is gone and the title is `Taji`.
  await page.locator(".sheet-scrim").click({ position: { x: 100, y: 100 }, timeout: WAIT });
  const s6 = await settled((one) => one.views === 0 && one.title === IDLE);
  line(s6.views === 0 && s6.title === IDLE, `trust 6: click on .sheet-scrim, views=${s6.views}, title=${JSON.stringify(s6.title)}`);

  // 7. `#form=vault` again, the view shown and focused (`Taji is asking`), then Escape: the view closes and the title is `Taji`.
  await page.evaluate(() => {
    location.hash = "#form=vault";
  });
  const beforeEsc = await settled((one) => one.visible && one.viewHolds && one.title === ASKING);
  // `viewHolds` is the browser process's focus event, a few ms ahead of the page's own focus and first frame; a key sent
  // before them reaches no listener. A person cannot press that fast, so the gate waits for a frame the page drew.
  const escViewId = await bw.evaluate(async (w) => {
    const views = (w as MainWin).contentView.children.filter((one) => "webContents" in one);
    const view = views[views.length - 1];
    if (!view) return null;
    await view.webContents.executeJavaScript("new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))");
    view.webContents.sendInputEvent({ type: "keyDown", keyCode: "Escape" });
    view.webContents.sendInputEvent({ type: "keyUp", keyCode: "Escape" });
    return view.webContents.id;
  });
  const afterEsc = await settled((one) => one.views === 0 && one.title === IDLE);
  const ok7 = beforeEsc.visible && beforeEsc.viewHolds && beforeEsc.title === ASKING && afterEsc.views === 0 && afterEsc.title === IDLE;
  line(
    ok7,
    `trust 7: reopened visible=${beforeEsc.visible} viewHolds=${beforeEsc.viewHolds} (${JSON.stringify(beforeEsc.title)}), after Escape views=${afterEsc.views}, title=${JSON.stringify(afterEsc.title)}${ok7 ? "" : `, viewId before=${escViewId ?? beforeEsc.viewId} after=${afterEsc.viewId}`}`,
  );
} catch (e) {
  line(false, `the trust rows threw: ${String(e)}`);
} finally {
  await within(app.close(), 30_000, "Electron's close").catch(() => app.process().kill("SIGKILL"));
}
process.exit(failed);
