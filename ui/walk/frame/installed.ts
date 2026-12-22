// `frame_gate.sh`'s `installed` row, in Taji's own window (`window/`, attached to the gate's kernel as `ui/walk/window.ts`
// launches it) over a kernel with no `TAJI_PLUGINS` and the gate's registry: with the window open, `echo` is installed
// over the wire on a `sheet` token and its pane, added to the desk, mounts with no relaunch, its frame drawing
// `echo.say`; disabling it unmounts its frame; `solo`, a window half with no process, installs and a `solo.hello` pane added to the
// desk draws its row; its `solo.chart` pane's `Chart` states rects, shows a figure in its tooltip, picks on Enter, and the capture of
// the pane (`GET /read/ui/capture?pane=`) is a PNG holding the tiles' colours, saved as `<out dir>/chart-capture.png`. Closing the window quits Taji. Each check one `PASS|FAIL  <words>` line.
//
//   bun walk/frame/installed.ts <base url> <desk> <anchor pane> <out dir>   (env TAJI_WIRE, TAJI_STATE_DIR, TAJI_BIN, GATE_TOKEN, GATE_SHEET)
import { createRequire } from "node:module";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { _electron, type Page } from "playwright-core";
import { within } from "../within";

const [base, desk, anchor, out] = process.argv.slice(2) as [string, string, string, string];
const { GATE_TOKEN: TOKEN = "", GATE_SHEET: SHEET = "" } = process.env;
const ROOT = join(import.meta.dir, "../../..");
const WAIT = 30_000;
const frameOf = (id: string) => `iframe.framed[src*="/plugin/${id}/frame"]`;

let failed = 0;
const line = (ok: boolean, words: string) => {
  if (!ok) failed++;
  console.log(`${ok ? "PASS" : "FAIL"}  ${words}`);
};

async function call(token: string, path: string, body?: unknown) {
  const r = await fetch(`${base}${path}`, {
    method: body === undefined ? "GET" : "POST",
    headers: { "x-taji-token": token, "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  return `${r.status} ${await r.text()}`;
}
/** Installs the index's offer of `id` on its own digest; the answer's status and body. */
async function install(id: string) {
  const index = JSON.parse((await call(SHEET, "/read/plugins/index")).slice(4)) as { id: string; version: string; digest: string }[];
  const offer = index.find((one) => one.id === id);
  return offer ? call(SHEET, "/verb/plugins/install", { id, version: offer.version, consent: offer.digest }) : `no offer of ${id}`;
}
/** The text of `eid` in the frame `selector` holds, once both are there; the miss in words otherwise. */
async function drawn(page: Page, selector: string, eid: string) {
  const held = await page.waitForSelector(selector, { timeout: WAIT }).catch(() => null);
  const frame = await held?.contentFrame();
  if (!frame) return { ok: false, said: `no ${selector}` };
  const row = await frame.waitForSelector(`[data-eid="${eid}"]`, { timeout: WAIT }).catch(() => null);
  return row ? { ok: true, said: `${eid} drawn: ${JSON.stringify(await row.innerText())}` } : { ok: false, said: `the frame drew no ${eid}` };
}
const gone = (page: Page, selector: string) => page.waitForSelector(selector, { state: "detached", timeout: WAIT }).then(() => true, () => false);

const electron = createRequire(join(ROOT, "window/package.json"))("electron") as string;
const app = await within(_electron.launch({ executablePath: electron, args: [join(ROOT, "window")], chromiumSandbox: true, env: { ...process.env } as Record<string, string> }), 60_000, "Electron's launch");
try {
  const page = await within(app.firstWindow(), 60_000, "the first window");
  await page.waitForURL((u) => u.toString().startsWith(`${base}/app/`), { timeout: 60_000 });
  await page.waitForSelector('[data-eid="toolbar.layouts"]', { timeout: WAIT });
  line((await page.locator(frameOf("echo")).count()) === 0, "before the install the window has no echo frame");

  const echo = await install("echo");
  line(echo.startsWith("200 "), `echo installed over the wire with the window open: ${echo.slice(0, 120)}`);
  const placed = await call(TOKEN, `/verb/desk/${desk}/layout/add_pane`, { anchor_pane_id: Number(anchor), position: "right", kind: "echo.say" });
  const said = await drawn(page, `.pane[data-kind="echo.say"] ${frameOf("echo")}`, "echo.say");
  line(placed.startsWith("200 ") && said.ok, `echo's pane mounts with no relaunch: add_pane ${placed.slice(0, 4)}, its frame with ${said.said}`);

  const off = await call(SHEET, "/verb/plugins/disable", { id: "echo" });
  const unmounted = await gone(page, frameOf("echo"));
  line(off.startsWith("200 ") && unmounted, `disable: ${off.slice(0, 4)}, ${unmounted ? "its frame unmounted" : "its frame still there"}`);

  const solo = await install("solo");
  // No anchor: the chart and the disabled echo's pane are narrow, so the kernel picks the stack with room.
  const added = await call(TOKEN, `/verb/desk/${desk}/layout/add_pane`, { kind: "solo.hello" });
  const hello = await drawn(page, `.pane[data-kind="solo.hello"] ${frameOf("solo")}`, "solo.hello");
  line(solo.startsWith("200 ") && added.startsWith("200 ") && hello.ok, `solo installs (${solo.slice(0, 4)}), add_pane solo.hello ${added.slice(0, 4)}, its pane's frame: ${hello.said}`);

  const mapAdded = await call(TOKEN, `/verb/desk/${desk}/layout/add_pane`, { kind: "solo.chart" });
  const mapFrame = (await (await page.waitForSelector(`.pane[data-kind="solo.chart"] ${frameOf("solo")}`, { timeout: WAIT }).catch(() => null))?.contentFrame()) ?? null;
  const tiles = mapFrame?.locator(".chart-tile");
  const shapes = await mapFrame?.waitForSelector("[data-chart-shapes]", { timeout: WAIT }).catch(() => null);
  await mapFrame?.waitForFunction(() => JSON.parse(document.querySelector("[data-chart-shapes]")!.getAttribute("data-chart-shapes")!).rects > 0, null, { timeout: WAIT }).catch(() => null);
  const stated = shapes ? (JSON.parse((await shapes.getAttribute("data-chart-shapes"))!) as { rects: number; labels: number }) : null;
  line(mapAdded.startsWith("200 ") && stated !== null && stated.rects >= 3, `add_pane solo.chart ${mapAdded.slice(0, 4)}, its Chart states ${JSON.stringify(stated)}`);

  // A rect's tooltip shows under the pointer; Enter on a focused rect picks its row, which the pane writes under the chart.
  // Hovered again, a pixel on, until it shows: a redraw under a pointer at rest takes it down.
  let tipText = "";
  for (const end = Date.now() + WAIT, at = { x: 8, y: 8 }; mapFrame && tiles && !tipText && Date.now() < end; at.x = at.x === 8 ? 9 : 8) {
    await tiles.first().hover({ position: at });
    tipText = await mapFrame.waitForFunction(() => document.querySelector(".chart-tip")?.textContent || null, null, { timeout: 500 }).then((text) => text.jsonValue().then(String), () => "");
  }
  line(/\$[\d.,]+[KMBT]?|\d%/.test(tipText), `hovering a rect shows its tooltip: ${JSON.stringify(tipText)}`);
  await tiles?.first().focus();
  await page.keyboard.press("Enter");
  const picked = await mapFrame?.waitForFunction(() => document.querySelector('[data-eid="solo.chart.picked"]')!.textContent!.length > 0, null, { timeout: WAIT }).then(() => mapFrame.locator('[data-eid="solo.chart.picked"]').innerText(), () => "");
  line(picked !== undefined && picked !== "", `Enter on the focused rect picks its row: ${JSON.stringify(picked)}`);

  const paneId = (JSON.parse((await call(TOKEN, `/read/desk/${desk}/layout`)).slice(4)) as { panes: { paneId: number; kind: string }[] }).panes.find((p) => p.kind === "solo.chart")?.paneId;
  const shot = await fetch(`${base}/read/ui/capture?pane=${paneId}`, { headers: { "x-taji-token": TOKEN } });
  const png = Buffer.from(await shot.arrayBuffer());
  writeFileSync(join(out, "chart-capture.png"), png);
  const tileColours = (await tiles?.evaluateAll((els) => [...new Set(els.map((el) => getComputedStyle(el).backgroundColor))])) ?? [];
  const found = await page.evaluate(
    async ({ b64, wanted }) => {
      const bitmap = await createImageBitmap(new Blob([Uint8Array.from(atob(b64), (c) => c.charCodeAt(0))], { type: "image/png" }));
      const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
      const ctx = canvas.getContext("2d")!;
      ctx.drawImage(bitmap, 0, 0);
      const seen = new Set<string>();
      const px = ctx.getImageData(0, 0, bitmap.width, bitmap.height).data;
      for (let i = 0; i < px.length; i += 4) seen.add(`rgb(${px[i]}, ${px[i + 1]}, ${px[i + 2]})`);
      return wanted.filter((colour) => seen.has(colour));
    },
    { b64: png.toString("base64"), wanted: tileColours },
  );
  line(shot.status === 200 && shot.headers.get("content-type") === "image/png" && found.length >= 3, `capture of the solo.chart pane: ${shot.status}, ${png.length} bytes, ${found.length} of its ${tileColours.length} tile colours in the PNG`);
} catch (e) {
  line(false, `the installed row threw: ${String(e)}`);
} finally {
  await within(app.close(), 30_000, "Electron's close").catch(() => app.process().kill("SIGKILL"));
}
process.exit(failed);
