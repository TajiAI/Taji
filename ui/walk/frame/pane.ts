// `pane_gate.sh`'s window rows, in Taji's own window (`window/`, attached to the gate's kernel as `ui/walk/window.ts`
// launches it), every write and `add_pane` through the wire on `GATE_TOKEN`: `gatepane` (`written/gatepane/`) is written
// as version 1 with the window open and its pane, added to the desk, mounts with no relaunch from its module and draws
// its props and the five name-held members' answers in its own table; its frame's `fetch` of the kernel's origin fails
// on its policy; version 2, written with other text, replaces its frame with no relaunch and reads back what version 1 kept,
// and draws the count version 1 was bumped to (`usePaneState`) and the offset its rows were scrolled to (`useScrollRegion`),
// the pane never without a frame nor showing a sentence through the swap, no capture of its box one flat colour, the last
// of version 1 and the first of version 2 written under `SEAT_SHOTS`;
// `GET /read/ui/capture?pane=<id>&as=text` answers the figure the gate planted in `gatepane`'s setting in its text, still
// with a plain browser page connected beside the window, and the one planted in `gatechart` (`written/gatechart/`, a
// `Chart`) in its labels; a click on `gateask`'s (`written/gateask/`) button drafts its question and a chip of its rows
// in the shown, focused composer and sends nothing; `gatethrow` (`written/gatethrow/`), whose pane throws as it renders, reads its fault in health
// at its source line; `gatedraft` (`written/gatedraft/`), drafted in one call, floats as an answer, takes a revision in place with
// its count, refuses one that does not bundle, and on a click of Keep is stored `@1` and docked; a `taji.view` and the code its
// Eject opens draw the same parts, which Dismiss ends; Pop out draws the kept pane in a mini-monitor; `gateloop` (`written/gateloop/`), whose pane never yields after its first paint, leaves the page
// answering `page.evaluate` inside 2 s, and `gate_tick`'s (`written/gate_tick/`, an id holding `_`) count, up each
// animation frame, still going up in its own frames process on `gate-0tick.localhost`; within 9 s of its loop
// `gateloop`'s pane says it was stopped, as its health's `window` row does, and its Restart
// mounts it again in a new frames process. Closing the window quits Taji. Each check one `PASS|FAIL  <words>` line.
//
//   bun walk/frame/pane.ts <base url> <desk> <anchor pane>   (env TAJI_WIRE, TAJI_STATE_DIR, TAJI_BIN, GATE_TOKEN, SEAT_SHOTS)
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join, relative } from "node:path";
import { _electron, chromium, type ElectronApplication, type ElementHandle, type Frame, type Page } from "playwright-core";
import { within } from "../within";

const [base, desk, anchor] = process.argv.slice(2) as [string, string, string];
const { GATE_TOKEN: TOKEN = "", SEAT_SHOTS: SHOTS = "" } = process.env;
const ROOT = join(import.meta.dir, "../../..");
const WAIT = 30_000;
/** A write lays the checkers from npm on a fresh Taji home. */
const WRITE_MS = 600_000;
const KEPT = "plugin.gatepane.kept";
/** The figure the gate plants in each pane's setting and looks for in what the pane drew. */
const FIGURE = 731.25;
const frameOf = (kind: string) => `.pane[data-kind="${kind}"] iframe.framed[src*="/plugin/${kind.split(".")[0]}/frame"]`;
/** What a hung plugin's panes and health say once Taji stopped it, by its name or its id. */
const STOPPED = /\b(Gate loop|gateloop) stopped responding, so Taji stopped it\./;
const sleep = (ms: number) => new Promise((wake) => setTimeout(wake, ms));

let failed = 0;
const line = (ok: boolean, words: string) => {
  if (!ok) failed++;
  console.log(`${ok ? "PASS" : "FAIL"}  ${words}`);
};

async function call(path: string, body?: unknown) {
  const r = await fetch(`${base}${path}`, {
    method: body === undefined ? "GET" : "POST",
    headers: { "x-taji-token": TOKEN, "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  return { status: r.status, body: (await r.json().catch(() => null)) as Record<string, unknown> | null };
}

/** `written/<id>/`'s files as a write takes them, `ui/plugin.tsx`'s `VERSION` set to `version`. */
function files(id: string, version: number) {
  const dir = join(import.meta.dir, "written", id);
  return (readdirSync(dir, { recursive: true, withFileTypes: true }) as { name: string; parentPath: string; isFile(): boolean }[])
    .filter((entry) => entry.isFile())
    .map((entry) => {
      const path = relative(dir, join(entry.parentPath, entry.name));
      const text = readFileSync(join(dir, path), "utf8");
      return { path, text: path === "ui/plugin.tsx" ? text.replace("const VERSION: number = 1;", `const VERSION: number = ${version};`) : text };
    });
}

/** `id`'s version `version` written on `head`; the answer in words and whether it seated `<id>@<version>`. */
async function write(id: string, version: number, head: number | null) {
  const answer = await within(call(`/verb/plugins/${id}/write`, { base: head, files: files(id, version), note: `version ${version}` }), WRITE_MS, `${id}'s write`);
  const ok = answer.status === 200 && answer.body?.name === `${id}@${version}` && answer.body?.seated === version;
  return { ok, said: `${answer.status} ${ok ? answer.body?.name : JSON.stringify(answer.body).slice(0, 600)}` };
}

/** The shown frame of `kind`'s pane and its element once its `eid` reads `want`, else null at `WAIT`. The iframe is looked up
 *  afresh on each try: one write may move the plugin's row more than once, and each move makes the frame again. */
async function paneFrame(page: Page, kind: string, eid: string, want: string): Promise<{ held: ElementHandle; frame: Frame } | null> {
  for (const end = Date.now() + WAIT; Date.now() < end; await page.waitForTimeout(100)) {
    const held = await page.$(frameOf(kind));
    const frame = await held?.contentFrame().catch(() => null);
    const text = await frame?.locator(`[data-eid="${eid}"]`).innerText({ timeout: 500 }).catch(() => null);
    if (held && frame && text === want) return { held, frame };
  }
  return null;
}

/** What `kind`'s pane shows in the window, for a row that did not find what it wanted. */
const paneText = (page: Page, kind: string) => page.locator(`.pane[data-kind="${kind}"]`).innerText({ timeout: 2000 }).catch(() => "no pane");

/** `kind`'s pane added where the kernel finds room, and its id once its frame holds `selector`; the add's status beside it. */
async function addPane(page: Page, kind: string, selector: string) {
  const placed = await call(`/verb/desk/${desk}/layout/add_pane`, { kind });
  const paneId = (placed.body?.pane_ids as number[] | undefined)?.[0];
  for (const end = Date.now() + WAIT; Date.now() < end; await page.waitForTimeout(100)) {
    const frame = await (await page.$(frameOf(kind)))?.contentFrame().catch(() => null);
    if (frame && (await frame.$(selector).catch(() => null))) return { status: placed.status, paneId };
  }
  return { status: placed.status, paneId: undefined };
}

/** `GET /read/ui/capture?pane=<pane>&as=text`, asked until `found` holds of its answer or `WAIT`; the last answer in words. */
async function textOf(pane: number | undefined, found: (body: Record<string, unknown>) => boolean) {
  let said = "no pane";
  for (const end = Date.now() + WAIT; pane !== undefined && Date.now() < end; await new Promise((wake) => setTimeout(wake, 250))) {
    const read = await call(`/read/ui/capture?pane=${pane}&as=text`);
    said = `${read.status} ${JSON.stringify(read.body).slice(0, 400)}`;
    if (read.status === 200 && read.body && found(read.body)) return { ok: true, said };
  }
  return { ok: false, said };
}
const written = (id: string) => (body: Record<string, unknown>) => JSON.stringify(body.drawn_by) === JSON.stringify({ plugin: id, source: "written" });

/** The text of `gatepane.<name>` in `frame`. */
const cell = (frame: Frame, name: string) => frame.locator(`[data-eid="gatepane.${name}"]`).innerText({ timeout: WAIT });
/** The module `#root` names, as the document the kernel served says. */
const moduleOf = (frame: Frame) => frame.evaluate(() => document.getElementById("root")?.dataset.module ?? "");

/** The window's frames whose URL holds `part`, each with its process, read in Electron's main: a frames process that
 *  dies marks Playwright's whole page crashed, and main's reach outlives it. */
const framesOf = (app: ElectronApplication, part: string) =>
  within(
    app.evaluate(({ BrowserWindow }, part) =>
      BrowserWindow.getAllWindows().flatMap((w) =>
        w.webContents.mainFrame.framesInSubtree.filter((f) => !f.detached && f.url.includes(part)).map((f) => ({ url: f.url, pid: f.osProcessId })),
      ), part),
    5000,
    `the frames under ${part}`,
  ).catch(() => [] as { url: string; pid: number }[]);
/** `js`'s answer in the window's first frame whose URL holds `part` and whose process is not `not`, through main; a throw
 *  at `ms`, as from a frame whose thread never yields. */
const runIn = (app: ElectronApplication, part: string, js: string, ms = 1000, not = -1) =>
  within(
    app.evaluate(({ BrowserWindow }, [part, js, not]) => {
      const all = BrowserWindow.getAllWindows().flatMap((w) => w.webContents.mainFrame.framesInSubtree);
      const frame = all.find((f) => !f.detached && f.url.includes(part as string) && f.osProcessId !== not);
      return frame ? frame.executeJavaScript(js as string) : Promise.reject(new Error(`no frame under ${part}`));
    }, [part, js, not] as const),
    ms,
    `${part}'s frame`,
  );

type Rect = { x: number; y: number; width: number; height: number };
/** The window's pixels in `r` (page coordinates), captured in main: whether every one is within 2/255 of the first, and the PNG. */
const shoot = (app: ElectronApplication, r: Rect) =>
  app.evaluate(async ({ BrowserWindow }, r) => {
    const image = await BrowserWindow.getAllWindows()[0]!.webContents.capturePage({ x: Math.round(r.x), y: Math.round(r.y), width: Math.floor(r.width), height: Math.floor(r.height) });
    const px = image.toBitmap();
    let flat = true;
    for (let i = 4; flat && i < px.length; i += 4) flat = Math.max(Math.abs(px[i]! - px[0]!), Math.abs(px[i + 1]! - px[1]!), Math.abs(px[i + 2]! - px[2]!)) <= 2;
    return { flat, png: image.toPNG().toString("base64") };
  }, r);
/** Each change of the gatepane pane's frames, in the window: how many `iframe.framed` it holds and whether a sentence shows. */
type Seated = { t: number; frames: number; off: boolean };

const electron = createRequire(join(ROOT, "window/package.json"))("electron") as string;
const app = await within(_electron.launch({ executablePath: electron, args: [join(ROOT, "window")], chromiumSandbox: true, env: { ...process.env } as Record<string, string> }), 60_000, "Electron's launch");
try {
  const page = await within(app.firstWindow(), 60_000, "the first window");
  await page.waitForURL((u) => u.toString().startsWith(`${base}/app/`), { timeout: 60_000 });
  await page.waitForSelector('[data-eid="toolbar.layouts"]', { timeout: WAIT });
  const launched = await page.evaluate(() => performance.timeOrigin);
  for (const id of ["gatepane", "gatechart"]) await call("/verb/ui/settings/set", { key: `plugin.${id}.figure`, value: FIGURE });

  const first = await write("gatepane", 1, null);
  line(first.ok, `gatepane written over the wire with the window open: ${first.said}`);
  const placed = await call(`/verb/desk/${desk}/layout/add_pane`, { anchor_pane_id: Number(anchor), position: "right", kind: "gatepane.board" });
  const paneId = (placed.body?.pane_ids as number[] | undefined)?.[0];
  const one = await paneFrame(page, "gatepane.board", "gatepane.title", "gatepane version 1");
  if (!one) throw new Error(`gatepane's pane drew no "gatepane version 1": add_pane ${placed.status}, the pane shows ${JSON.stringify(await paneText(page, "gatepane.board"))}`);
  const module = await moduleOf(one.frame);
  line(placed.status === 200 && module.endsWith("/1/plugin.js"), `its pane mounts with no relaunch: add_pane ${placed.status}, its frame draws "gatepane version 1" from ${module}`);

  // Each read settles, answered or refused by the floor; none is left pending.
  await one.frame.waitForFunction(() => ![...document.querySelectorAll("td")].some((td) => td.textContent === "pending"), null, { timeout: WAIT }).catch(() => null);
  const names = ["place", "paneId", "definePlugin", "useProduct news", "useRows earnings", "useNode ui", "read ui/settings"];
  const drawn = Object.fromEntries(await Promise.all(names.map(async (name) => [name, await cell(one.frame, name)] as const)));
  line(
    drawn.place !== "" &&
      drawn.paneId === String(paneId) &&
      drawn.definePlugin === "gatepane.board" &&
      drawn["useNode ui"] === "answered" &&
      drawn["read ui/settings"]!.startsWith("answered") &&
      [drawn["useProduct news"], drawn["useRows earnings"]].every((said) => said === "answered" || said!.startsWith("refused")),
    `it reads its props and calls the five name-held members, drawn in its own table: ${JSON.stringify(drawn)}`,
  );

  const control = await page.evaluate((origin) => fetch(`${origin}/app/`).then((r) => r.status, String), base);
  const framed = await one.frame.evaluate(async (origin) => {
    const seen: string[] = [];
    document.addEventListener("securitypolicyviolation", (e) => seen.push(e.effectiveDirective));
    const fetched = await fetch(`${origin}/app/`).then(() => "fetched", () => "failed");
    await new Promise((wake) => setTimeout(wake, 200));
    return { fetched, seen };
  }, base);
  line(
    control === 200 && framed.fetched === "failed" && framed.seen.join(" ") === "connect-src",
    `its frame's fetch of the kernel's origin fails on its policy: the page's ${control}, the frame's ${framed.fetched}, violations ${framed.seen.join(", ") || "none"}`,
  );

  let kept: unknown;
  for (const end = Date.now() + WAIT; Date.now() < end && kept === undefined; await page.waitForTimeout(100)) kept = (await call("/read/ui/settings")).body?.[KEPT];

  // Declared state in version 1, then the pane watched and captured every 50 ms through the write of version 2.
  for (let i = 0; i < 3; i++) await one.frame.locator('[data-eid="gatepane.bump"]').click({ timeout: WAIT });
  await one.frame.locator('[data-eid="gatepane.rows"]').evaluate((el) => void (el.scrollTop = 400));
  await page.waitForTimeout(300);
  const BOARD = '.pane[data-kind="gatepane.board"]';
  await page.evaluate((selector) => {
    const pane = document.querySelector(selector)!;
    const log: { t: number; frames: number; off: boolean }[] = [];
    const note = () => void log.push({ t: Date.now(), frames: pane.querySelectorAll("iframe.framed").length, off: pane.querySelector(".framed-off") !== null });
    note();
    new MutationObserver(note).observe(pane, { childList: true, subtree: true, attributes: true });
    (window as unknown as { seated: typeof log }).seated = log;
  }, BOARD);
  const box = await page.locator(`${BOARD} .framed-seats`).boundingBox();
  // The newest captures alone are kept whole: the swap is at the end of the write.
  const shots: { t0: number; t1: number; png: string }[] = [];
  let [taken, flats, shooting] = [0, 0, box !== null];
  const shooter = (async () => {
    while (shooting) {
      const t0 = Date.now();
      const shot = await shoot(app, box!).catch(() => null);
      if (shot) {
        taken++;
        if (shot.flat) flats++;
        shots.push({ t0, t1: Date.now(), png: shot.png });
        if (shots.length > 40) shots.shift();
      }
      await sleep(Math.max(0, 50 - (Date.now() - t0)));
    }
  })();

  const second = await write("gatepane", 2, 1);
  const unmounted = await page.waitForFunction((el) => !el.isConnected, one.held, { timeout: WAIT }).then(() => true, () => false);
  const two = await paneFrame(page, "gatepane.board", "gatepane.title", "gatepane version 2");
  await sleep(200);
  shooting = false;
  await shooter;
  const again = two ? { module: await moduleOf(two.frame), kept: await cell(two.frame, "kept") } : null;
  const relaunched = (await page.evaluate(() => performance.timeOrigin)) !== launched;
  line(
    second.ok && unmounted && again !== null && again.module.endsWith("/2/plugin.js") && !relaunched,
    `version 2 replaces its frame with no relaunch: write ${second.said}, ${unmounted ? "its version 1 frame gone" : "its version 1 frame still there"}, ${again ? `its frame draws "gatepane version 2" from ${again.module}` : `no frame draws "gatepane version 2"; the pane shows ${JSON.stringify(await paneText(page, "gatepane.board"))}`}, the page ${relaunched ? "reloaded" : "the same document"}`,
  );
  line(kept === "kept by version 1" && again?.kept === "kept by version 1", `what version 1 kept reads back in version 2: the kernel holds ${JSON.stringify(kept)}, version 2 draws ${JSON.stringify(again?.kept)}`);

  const carried = two ? { count: await cell(two.frame, "count"), top: await two.frame.locator('[data-eid="gatepane.rows"]').evaluate((el) => el.scrollTop) } : null;
  line(carried?.count === "3" && carried.top === 400, `version 2 draws the count version 1 was bumped to and its rows' offset: count ${carried?.count ?? "no frame"}, scrollTop ${carried?.top ?? "no frame"}`);
  const seated = await page.evaluate(() => (window as unknown as { seated: Seated[] }).seated);
  const counts = seated.map((one) => one.frames);
  line(
    !counts.includes(0) && counts.includes(2) && counts.at(-1) === 1 && !seated.some((one) => one.off),
    `through the swap the pane always holds a frame, two while version 2 loads, then one, and never a sentence: frame counts ${counts.filter((n, i) => n !== counts[i - 1]).join(" → ")}, ${seated.filter((one) => one.off).length} sentences`,
  );
  const promoted = seated.find((one, i) => i > 0 && one.frames === 1 && seated[i - 1]!.frames === 2)?.t;
  const last1 = promoted === undefined ? undefined : shots.filter((one) => one.t1 < promoted).at(-1);
  const first2 = promoted === undefined ? undefined : shots.find((one) => one.t0 > promoted);
  if (SHOTS && last1 && first2) {
    mkdirSync(SHOTS, { recursive: true });
    writeFileSync(join(SHOTS, "version-1.png"), Buffer.from(last1.png, "base64"));
    writeFileSync(join(SHOTS, "version-2.png"), Buffer.from(first2.png, "base64"));
  }
  line(
    taken > 0 && flats === 0 && last1 !== undefined && first2 !== undefined,
    `no capture of the pane's box through the swap is one flat colour: ${flats} of ${taken} flat, ${last1 && first2 ? `the last of version 1 and the first of version 2 ${SHOTS ? `written under ${SHOTS}` : "not written: SEAT_SHOTS unset"}` : "no capture on both sides of the swap"}`,
  );

  const planted = (body: Record<string, unknown>) => written("gatepane")(body) && String(body.text).includes(String(FIGURE));
  const text = await textOf(paneId, planted);
  line(text.ok, `as=text of gatepane holds the figure planted in its setting, drawn by gatepane, written: ${text.said}`);

  const opened = await call("/verb/ui/open", {});
  const browser = await chromium.launch();
  try {
    const plain = await browser.newPage();
    await plain.goto(String(opened.body?.url), { waitUntil: "load" });
    const up = await plain.waitForSelector('[data-eid="toolbar.layouts"]', { timeout: WAIT }).then(() => true, () => false);
    const beside = await textOf(paneId, planted);
    line(opened.status === 200 && up && beside.ok, `with a plain browser page connected beside the window, as=text still answers the pane's text: ui/open ${opened.status}, the plain page ${up ? "up" : "never showed its toolbar"}, ${beside.said}`);
  } finally {
    await browser.close();
  }

  const chart = await write("gatechart", 1, null);
  const charted = await addPane(page, "gatechart.board", '[role="button"]');
  const labelled = await textOf(charted.paneId, (body) => written("gatechart")(body) && (body.labels as string[]).some((label) => label.includes(String(FIGURE))));
  line(chart.ok && charted.status === 200 && labelled.ok, `as=text of a written Chart pane holds the planted figure in its labels: write ${chart.said}, add_pane ${charted.status}, ${labelled.said}`);

  const sends: string[] = [];
  page.on("request", (request) => void (request.url().includes("/verb/agent/send") && sends.push(request.url())));
  const asking = await write("gateask", 1, null);
  const asker = await addPane(page, "gateask.board", '[data-eid="gateask.ask"]');
  await (await (await page.$(frameOf("gateask.board")))?.contentFrame())?.locator('[data-eid="gateask.ask"]').click({ timeout: WAIT });
  const drew = (await paneFrame(page, "gateask.board", "gateask.said", "asked")) !== null;
  const ROWS = JSON.stringify([{ symbol: "equity:QRV" }]);
  let draft: { text?: string; chips?: { uri: string; name: string; text?: string }[] } | undefined;
  for (const end = Date.now() + WAIT; Date.now() < end && !draft?.chips?.length; await page.waitForTimeout(100)) draft = (await call("/read/ui/settings")).body?.[`taji.agent.draft.${desk}`] as typeof draft;
  const chip = draft?.chips?.find((one) => /^taji:\/\/plugin\/gateask\/ask\/\d+$/.test(one.uri));
  line(
    asking.ok && asker.status === 200 && drew && draft?.text === "Why is this row moving?" && chip?.text === ROWS,
    `a click on a written pane's button asks: write ${asking.said}, add_pane ${asker.status}, the pane ${drew ? "drew asked" : `said ${JSON.stringify(await (await (await page.$(frameOf("gateask.board")))?.contentFrame())?.locator('[data-eid="gateask.said"]').innerText({ timeout: 2000 }).catch(() => null))}`}, the desk's draft ${JSON.stringify(draft)}`,
  );
  let composer: { value: string | null; focused: boolean; chips: string[] } | undefined;
  for (const end = Date.now() + WAIT; Date.now() < end && !(composer?.focused && composer.chips.length); await page.waitForTimeout(100)) {
    composer = await page.evaluate(() => {
      const shown = (all: NodeListOf<HTMLElement>) => [...all].filter((one) => !one.closest("[inert]"));
      const field = shown(document.querySelectorAll<HTMLTextAreaElement>('[data-slot="aui_composer-shell"] textarea'))[0] as HTMLTextAreaElement | undefined;
      return { value: field?.value ?? null, focused: field !== undefined && document.activeElement === field, chips: shown(document.querySelectorAll('[data-eid="agent.mention.chip"]')).map((one) => one.textContent ?? "") };
    });
  }
  line(
    composer?.value === "Why is this row moving?" && composer.focused && composer.chips.includes("gateask · ask"),
    `the composer is shown and focused with the draft and its chip: ${JSON.stringify(composer)}`,
  );
  await page.waitForTimeout(1000);
  line(sends.length === 0, `nothing is sent without Enter: ${sends.length} /verb/agent/send requests`);

  const source = readFileSync(join(import.meta.dir, "written/gatethrow/ui/plugin.tsx"), "utf8").split("\n");
  const at = source.findIndex((text) => text.includes('throw new Error("gatethrow threw on purpose")')) + 1;
  const thrown = await write("gatethrow", 1, null);
  const threw = await call(`/verb/desk/${desk}/layout/add_pane`, { kind: "gatethrow.board" });
  let fault: Record<string, unknown> | undefined;
  for (const end = Date.now() + WAIT; Date.now() < end && !fault; await page.waitForTimeout(250)) {
    const health = await call("/read/plugins/gatethrow/health");
    const window = (health.body?.processes as { name: string; faults: Record<string, unknown>[] }[] | undefined)?.find((row) => row.name === "window");
    fault = window?.faults.find((one) => one.kind === "throw" && one.line !== null);
  }
  line(
    thrown.ok && threw.status === 200 && fault?.where === "ui/plugin.tsx" && fault.line === at,
    `a pane that throws reads its fault in health at its source line ui/plugin.tsx:${at}: write ${thrown.said}, add_pane ${threw.status}, ${fault ? `${fault.where}:${fault.line}:${fault.column} ${JSON.stringify(fault.message)}` : "no placed fault"}`,
  );

  // Drafts: one call floats a pane, a revision seats in its open answer, and Keep, Dismiss and Eject are real clicks.
  const drafting = (version: number, change = (tsx: string) => tsx) =>
    call("/verb/plugins/gatedraft/provisional", { tsx: change(String(files("gatedraft", version)[0]!.text)), title: "Gate draft", desk });
  const answers = async () => ((await call(`/read/desk/${desk}/layout`)).body?.answers ?? []) as { pane_id: number; kind: string }[];
  const headOf = async (id: string) =>
    (((await call("/read/plugins")).body ?? []) as unknown as { id: string; written?: { head: number | null } }[]).find((row) => row.id === id);
  const shotOf = async (name: string, on = page) => SHOTS && (mkdirSync(SHOTS, { recursive: true }), await on.screenshot({ path: join(SHOTS, `${name}.png`) }).catch(() => null));
  const began = performance.now();
  const drafted = await drafting(1);
  const bundled = Math.round(performance.now() - began);
  const floated = await paneFrame(page, "gatedraft.pane", "gatedraft.title", "gatedraft version 1");
  const drewIn = Math.round(performance.now() - began);
  const [answer] = await answers();
  line(
    drafted.status === 200 && floated !== null && answer?.kind === "gatedraft.pane" && (await headOf("gatedraft"))?.written?.head === null,
    `a draft floats from one call, stored nowhere: provisional ${drafted.status} in ${bundled} ms, drawn in ${drewIn} ms, the desk's answer ${JSON.stringify(answer)}`,
  );
  for (let i = 0; i < 3; i++) await floated?.frame.locator('[data-eid="gatedraft.bump"]').click({ timeout: WAIT });
  await page.waitForTimeout(300);
  const revised = await drafting(2);
  const redrawn2 = await paneFrame(page, "gatedraft.pane", "gatedraft.title", "gatedraft version 2");
  const count2 = await redrawn2?.frame.locator('[data-eid="gatedraft.count"]').innerText({ timeout: WAIT });
  const after2 = await answers();
  line(
    revised.status === 200 && count2 === "3" && after2.length === 1 && after2[0]!.pane_id === answer?.pane_id,
    `a revision draws in the same answer with its count kept: provisional ${revised.status}, count ${count2 ?? "no frame"}, the desk's answers ${JSON.stringify(after2)}`,
  );
  const broken = await drafting(3, (tsx) => tsx.replace("</Section>", "</Sectio>"));
  const still2 = await redrawn2?.frame.locator('[data-eid="gatedraft.title"]').innerText({ timeout: 2000 }).catch(() => null);
  line(broken.status === 422 && JSON.stringify(broken.body).includes("ui/plugin.tsx") && still2 === "gatedraft version 2", `a revision that does not bundle is refused at its line and what showed stays: ${broken.status} ${JSON.stringify(broken.body).slice(0, 200)}, showing ${still2}`);
  await shotOf("draft");
  await page.locator('[data-eid="answer.keep"]').click({ timeout: WAIT });
  let docked: { paneId: number; kind: string } | undefined;
  for (const end = Date.now() + WRITE_MS; Date.now() < end && !docked; await page.waitForTimeout(250)) {
    docked = (((await call(`/read/desk/${desk}/layout`)).body?.panes ?? []) as { paneId: number; kind: string }[]).find((one) => one.kind === "gatedraft.pane");
  }
  const keptDraft = await paneFrame(page, "gatedraft.pane", "gatedraft.title", "gatedraft version 2");
  line(
    docked !== undefined && docked.paneId === answer?.pane_id && keptDraft !== null && (await answers()).length === 0 && (await headOf("gatedraft"))?.written?.head === 1,
    `Keep checks the draft, stores gatedraft@1 and docks its answer: ${JSON.stringify(docked)}, head ${(await headOf("gatedraft"))?.written?.head}, ${keptDraft ? "drawn" : "not drawn"}`,
  );

  // A view drawn by Taji, then the same view as code: one set of parts.
  const VIEW = {
    title: "Gate view",
    params: { days: { type: "number", default: 30, min: 0, max: 90 } },
    root: { type: "section", title: "Gate section", children: [{ type: "slider", param: "days", label: "Gate days" }] },
  };
  const viewed = await call(`/verb/desk/${desk}/layout/add_pane`, { kind: "taji.view", provisional: true, props: VIEW });
  const card = page.locator('[data-eid="answer"][data-kind="taji.view"]');
  const viewText = await card.innerText({ timeout: WAIT }).catch(() => "no view");
  await shotOf("view");
  await card.locator('[data-eid="stock.view.eject_answer"]').click({ timeout: WAIT }).catch(() => null);
  let ejected: string | undefined;
  for (const end = Date.now() + WAIT; Date.now() < end && !ejected?.includes("Gate days"); await page.waitForTimeout(100)) {
    const code = (await answers()).find((one) => one.kind.endsWith(".pane"));
    ejected = code && (await (await (await page.$(frameOf(code.kind)))?.contentFrame())?.locator("body").innerText({ timeout: 500 }).catch(() => undefined));
  }
  await shotOf("view-ejected");
  line(
    viewed.status === 200 && ["Gate section", "Gate days"].every((words) => viewText.includes(words) && ejected?.includes(words)),
    `a view and the code ejected from it draw the same parts: add_pane ${viewed.status}, the view ${JSON.stringify(viewText.slice(0, 200))}, the code ${JSON.stringify(ejected?.slice(0, 200))}`,
  );
  const ejectedId = (await answers()).find((one) => one.kind.endsWith(".pane"))?.kind.split(".")[0];
  await page.locator('[data-eid="answer.dismiss"]').click({ timeout: WAIT });
  let gone = false;
  for (const end = Date.now() + WAIT; Date.now() < end && !gone; await page.waitForTimeout(100)) gone = ejectedId !== undefined && (await headOf(ejectedId)) === undefined;
  line(gone, `Dismiss ends a draft with its files: ${ejectedId} ${gone ? "is no plugin now" : "still stands"}`);

  const popped = app.waitForEvent("window", { timeout: WAIT }).catch(() => null);
  await page.locator('.pane[data-kind="gatedraft.pane"] [data-eid="pane.popout"]').click({ timeout: WAIT });
  const mini = await popped;
  const mirrored = mini && (await paneFrame(mini, "gatedraft.pane", "gatedraft.title", "gatedraft version 2"));
  await (mini && shotOf("popped-out", mini));
  line(mirrored !== null && mini !== null && mini.url().includes("view=monitor"), `Pop out draws the pane alone in a window of its own: ${mini ? new URL(mini.url()).search : "no window"}`);
  await mini?.close();

  const tick = await write("gate_tick", 1, null);
  const ticker = await addPane(page, "gate_tick.board", '[data-eid="gate_tick.count"]');
  const COUNT = `document.querySelector('[data-eid="gate_tick.count"]')?.textContent ?? ""`;
  const counted = async () => Number(await runIn(app, "/plugin/gate_tick/frame", COUNT).catch(() => NaN));
  const alone = await counted();
  const loop = await write("gateloop", 1, null);
  // No anchor: the kernel picks the stack with room.
  const added = await call(`/verb/desk/${desk}/layout/add_pane`, { kind: "gateloop.board" });
  const painted = (await paneFrame(page, "gateloop.board", "gateloop.drawn", "gateloop drew, then loops")) !== null;
  const loopsAt = Date.now() + 500;
  const looper = (await framesOf(app, "/plugin/gateloop/frame"))[0]?.pid ?? -1;
  // Its loop starts 500 ms after its first paint.
  await page.waitForTimeout(1500);
  const asked = performance.now();
  const answered = await within(page.evaluate(() => document.title), 2000, "page.evaluate").then(
    (title) => `answered ${JSON.stringify(title)} in ${Math.round(performance.now() - asked)} ms`,
    (e: unknown) => String(e),
  );
  line(loop.ok && added.status === 200 && painted && answered.startsWith("answered"), `a written pane looping after its first paint leaves the page answering: write ${loop.said}, add_pane ${added.status}, ${painted ? "painted" : "no paint"}, page.evaluate ${answered}`);

  // From here on every read of the window goes through main: once Taji kills a frames process, Playwright's page is crashed.
  const before = await counted();
  await sleep(1000);
  const after = await counted();
  const [ticking] = await framesOf(app, "/plugin/gate_tick/frame");
  // Its id holds `_`, no DNS name's character: its frames host loads and runs in a process of its own all the same.
  const host = ticking ? new URL(ticking.url).hostname : "none";
  line(
    tick.ok && ticker.status === 200 && ticker.paneId !== undefined && after > before && host === "gate-0tick.localhost" && ticking!.pid !== looper,
    `another written pane keeps painting while gateloop loops: write ${tick.said}, add_pane ${ticker.status}, its count ${alone} before gateloop, then ${before} and ${after} a second later (NaN: its frame did not answer within 1 s), on ${host} in frames process ${ticking?.pid}, gateloop's ${looper}`,
  );

  const PANE = `document.querySelector('.pane[data-kind="gateloop.board"]')?.innerText ?? "no pane"`;
  let shown = "";
  // Detection is up to 1 s to the next ping plus 5 s unanswered; the rest is the kill, the fault and a paint.
  while (!STOPPED.test(shown) && Date.now() < loopsAt + 9000) {
    shown = String(await runIn(app, `${base}/app/`, PANE).catch((e: unknown) => String(e)));
    if (!STOPPED.test(shown)) await sleep(100);
  }
  const said = STOPPED.test(shown) ? `${((Date.now() - loopsAt) / 1000).toFixed(1)} s after its loop began` : "not within 9 s of its loop";
  let stopped: Record<string, unknown> | undefined;
  for (const end = Date.now() + WAIT; Date.now() < end && !stopped && STOPPED.test(shown); await sleep(250)) {
    const health = await call("/read/plugins/gateloop/health");
    const window = (health.body?.processes as { name: string; faults: Record<string, unknown>[] }[] | undefined)?.find((row) => row.name === "window");
    stopped = window?.faults.find((one) => STOPPED.test(String(one.message)));
  }
  line(
    STOPPED.test(shown) && stopped !== undefined,
    `the looping pane says Taji stopped it, ${said}, and so does its health's window row: the pane shows ${JSON.stringify(shown.slice(0, 200))}, health ${stopped ? `${stopped.kind} ${JSON.stringify(stopped.message)}` : "holds no such fault"}`,
  );

  const RESTART = `(() => { const b = [...document.querySelectorAll('.pane[data-kind="gateloop.board"] button')].find((b) => b.textContent.trim() === "Restart"); b?.click(); return b !== undefined; })()`;
  const restarted = STOPPED.test(shown) && (await runIn(app, `${base}/app/`, RESTART).catch(() => false)) === true;
  let redrawn = "";
  // Its loop starts 500 ms after it paints: each try asks for its drawing briefly.
  for (const end = Date.now() + WAIT; restarted && Date.now() < end && redrawn !== "gateloop drew, then loops"; await sleep(50)) {
    redrawn = String(await runIn(app, "/plugin/gateloop/frame", `document.querySelector('[data-eid="gateloop.drawn"]')?.textContent ?? ""`, 300, looper).catch(() => ""));
  }
  const fresh = (await framesOf(app, "/plugin/gateloop/frame")).map((f) => f.pid);
  line(
    restarted && redrawn === "gateloop drew, then loops" && !fresh.includes(looper),
    `Restart mounts the stopped pane again in a new frames process: ${restarted ? "Restart clicked" : "no Restart button"}, ${redrawn ? `it drew ${JSON.stringify(redrawn)}` : "it drew nothing"}, its frames process ${looper} then ${fresh.join(", ") || "none"}`,
  );
} catch (e) {
  line(false, `the written rows threw: ${String(e)}`);
} finally {
  await within(app.close(), 30_000, "Electron's close").catch(() => app.process().kill("SIGKILL"));
}
process.exit(failed);
