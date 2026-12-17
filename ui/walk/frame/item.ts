// `frame_gate.sh`'s `item` row, in Taji's own window (`window/`, attached to the gate's kernel as `ui/walk/window.ts`
// launches it) on the desk whose chart the gate gave a symbol, `echo` installed with its item `echo.mark`: a right-click
// on the chart's plot draws the item under the menu's own rows, and a click on it runs it in `echo`'s home frame, so the
// node `echo` says the chart's symbol. Closing the window quits Taji. Each check one `PASS|FAIL  <words>` line.
//
//   bun walk/frame/item.ts <base url> <symbol>   (env TAJI_WIRE, TAJI_STATE_DIR, TAJI_BIN, GATE_TOKEN)
import { createRequire } from "node:module";
import { join } from "node:path";
import { _electron } from "playwright-core";
import { within } from "../within";

const [base, symbol] = process.argv.slice(2) as [string, string];
const { GATE_TOKEN: TOKEN = "" } = process.env;
const ROOT = join(import.meta.dir, "../../..");
const WAIT = 30_000;
const ITEM = '[data-eid="pane.menu.item.echo.mark"]';

let failed = 0;
const line = (ok: boolean, words: string) => {
  if (!ok) failed++;
  console.log(`${ok ? "PASS" : "FAIL"}  ${words}`);
};

/** The text of node `echo`, "" while it has none. */
const echoed = async () => ((await (await fetch(`${base}/read/echo`, { headers: { "x-taji-token": TOKEN } })).json()) as { text?: string | null } | null)?.text ?? "";

const electron = createRequire(join(ROOT, "window/package.json"))("electron") as string;
const app = await within(_electron.launch({ executablePath: electron, args: [join(ROOT, "window")], chromiumSandbox: true, env: { ...process.env } as Record<string, string> }), 60_000, "Electron's launch");
try {
  const page = await within(app.firstWindow(), 60_000, "the first window");
  await page.waitForURL((u) => u.toString().startsWith(`${base}/app/`), { timeout: 60_000 });
  const chart = page.locator('[data-eid="pane"][data-kind="chart"]');
  await chart.waitFor({ timeout: WAIT });
  line((await echoed()) !== symbol, "before the click the node echo does not say the symbol");
  await chart.click({ button: "right", timeout: WAIT });
  const row = await page.waitForSelector(ITEM, { timeout: WAIT }).catch(() => null);
  line(row !== null, `right-click on the chart shows echo's item: ${row ? JSON.stringify(await row.innerText()) : "no row"}`);
  await row?.click();
  let said = await echoed();
  for (const end = Date.now() + 10_000; said === "" && Date.now() < end; await page.waitForTimeout(100)) said = await echoed();
  line(said === symbol, `a click runs it in echo's home frame: the node echo says "${said}" (want "${symbol}")`);
} catch (e) {
  line(false, `the item row threw: ${String(e)}`);
} finally {
  await within(app.close(), 30_000, "Electron's close").catch(() => app.process().kill("SIGKILL"));
}
process.exit(failed);
