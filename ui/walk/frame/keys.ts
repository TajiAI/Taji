// `frame_gate.sh`'s `keys` row, in Taji's own window (`window/`, attached to the gate's kernel as `ui/walk/window.ts`
// launches it) on the desk holding a chart and an `outsider.levels` pane, whose frame takes every chord
// (`preventDefault`). A click in the frame focuses its pane (`data-active`); ⌥↵ typed there maximizes the pane and again restores the grid;
// its pick button, above the table its rows grow, opens the host's symbol search, and the recent row the gate seeded,
// picked, is what `pickSymbol()` answers in the frame.
// Closing the window quits Taji. Each check one `PASS|FAIL  <words>` line.
//
//   bun walk/frame/keys.ts <base url> <item>   (env TAJI_WIRE, TAJI_STATE_DIR, TAJI_BIN)
import { createRequire } from "node:module";
import { join } from "node:path";
import { _electron, type Frame, type Page } from "playwright-core";
import { within } from "../within";

const [base, item] = process.argv.slice(2) as [string, string];
const ROOT = join(import.meta.dir, "../../..");
const WAIT = 60_000;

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

/** `read` once it answers `want`, else its last answer after `ms`. */
async function until<T>(read: () => Promise<T>, want: T, ms = WAIT): Promise<T> {
  let seen = await read();
  for (const end = Date.now() + ms; seen !== want && Date.now() < end; await new Promise((wake) => setTimeout(wake, 100))) seen = await read();
  return seen;
}

const electron = createRequire(join(ROOT, "window/package.json"))("electron") as string;
const app = await within(_electron.launch({ executablePath: electron, args: [join(ROOT, "window")], chromiumSandbox: true, env: { ...process.env } as Record<string, string> }), 60_000, "Electron's launch");
try {
  const page = await within(app.firstWindow(), 60_000, "the first window");
  await page.waitForURL((u) => u.toString().startsWith(`${base}/app/`), { timeout: 60_000 });
  const outsider = await frameAt(page, "/plugin/outsider/frame");
  const levels = outsider.locator('[data-eid="outsider.levels"]');
  await levels.waitFor({ timeout: WAIT });
  const pane = page.locator('[data-eid="pane"][data-kind="outsider.levels"]');
  // A maximized pane leaves the `keep` panes mounted but `inert`.
  const panes = () => page.locator('[data-eid="pane"]:not([inert])').count();

  await page.locator('[data-eid="pane"][data-kind="chart"]').click({ timeout: WAIT });
  const before = await until(() => pane.getAttribute("data-active"), "false");
  await levels.click();
  const after = await until(() => pane.getAttribute("data-active"), "true");
  line(before === "false" && after === "true", `keys: a click in the frame focuses its pane: data-active ${before} then ${after}`);

  const shown = await panes();
  await levels.click();
  await page.keyboard.press("Alt+Enter");
  const maximized = await until(panes, 1);
  const alone = await pane.count();
  await page.keyboard.press("Alt+Enter");
  const restored = await until(panes, shown);
  line(
    shown > 1 && maximized === 1 && alone === 1 && restored === shown,
    `keys: ⌥↵, which the pane prevents, maximizes it and again restores the grid: ${shown} panes, then ${maximized} (its own ${alone}), then ${restored}`,
  );

  const pick = outsider.locator('[data-eid="outsider.pick"]');
  // The table grows when its history and live rows land, at no moment this walk waits for: a button below it moves under the click.
  const [button, table] = await Promise.all([pick.boundingBox({ timeout: WAIT }), levels.boundingBox({ timeout: WAIT })]);
  line(!!button && !!table && button.y + button.height <= table.y, `keys: the pick button sits above the levels table, which grows as its rows land: button at ${button?.y}, table at ${table?.y}`);
  await pick.click({ timeout: WAIT });
  const search = page.locator('[data-eid="search"]');
  const opened = await search.waitFor({ timeout: WAIT }).then(() => true, () => false);
  if (opened) await search.locator(".row").first().click({ timeout: WAIT }).catch(() => {});
  const said = outsider.locator('[data-eid="outsider.pick.said"]');
  await said.filter({ hasText: /\S/ }).waitFor({ timeout: WAIT }).catch(() => {});
  const picked = (await said.innerText()).trim();
  line(opened && picked === item, `keys: pickSymbol() opens the host's search (${opened ? "open" : "not open"}) and answers its pick: ${picked || "nothing"}`);
} catch (e) {
  line(false, `the keys rows threw: ${String(e)}`);
} finally {
  await within(app.close(), 60_000, "Electron's close").catch(() => app.process().kill("SIGKILL"));
}
process.exit(failed);
