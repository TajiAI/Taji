// `pane_gate.sh`'s order rows, in the window the gate's fork kernel (booted again on its dirs: samplefeed linked, the
// test clock) starts itself (`ui/window`), keyed: the one window holding this run's by-hand token. The walk never
// launches Electron: it wakes Node's inspector in that window's main process (`SIGUSR1`) and drives the window from
// there, each click a real input event (its debugger's `Input.dispatchMouseEvent`), each read the frame's or the page's own
// (`executeJavaScript`), the page's requests seen through its debugger. Every write and layout verb goes through the
// wire on `GATE_TOKEN`: `gateorder` (`written/gateorder/`, `[ui] trades`) is written as `gateorder@1` and its pane picks a
// paper (not live) account whose approvals are off; a real click on its Place stages a draft and places it, and the place
// parks an approval naming the pane (`pane` `{plugin: "gateorder", version: "1", written: true}`, `agent` null, `why`
// D6's), the pane's answer 202 naming it; a real click on Place again, the same draft, is answered that one approval;
// `approvals/<id>/approve` from inside the frame, through the runtime's `@taji/plugin` as its code would call it, is
// refused 403 (the floor's `scope` or the kernel's `hand`), no `/verb/approvals/` request leaving the window and the
// approval still pending; a real click on the window's Approve sends it on the window's by-hand token, the approval `done`
// and the account's order of its intent `Human`. A real click on a view's Eject drafts it as a pane of its own code; its
// Dismiss ends that draft, and a second one's Keep stores it `@1` and docks it. The window is then stopped by its PID. Each check one `PASS|FAIL  <words>` line.
//
//   bun walk/frame/order.ts <base url> <desk>   (env GATE_TOKEN, KERNEL_PID: the kernel the window is started by)
import { execFileSync } from "node:child_process";
import { readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";
import { READ_MS } from "../../src/shell/useRead";

const [base, desk] = process.argv.slice(2) as [string, string];
const { GATE_TOKEN: TOKEN = "", KERNEL_PID = "" } = process.env;
const WAIT = 30_000;
/** A write lays the checkers from npm on a fresh Taji home. */
const WRITE_MS = 600_000;
const ID = "gateorder";
const KIND = `${ID}.board`;
const FRAME = `.pane[data-kind="${KIND}"] iframe.framed[src*="/plugin/${ID}/frame"]`;
const IN_FRAME = `/plugin/${ID}/frame`;
const IN_PAGE = `${base}/app/`;
const WHO = `${ID}@1`;
const WHY = `Asked from ${WHO}'s pane. A pane's order always waits for you.`;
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
const said = (answer: { status: number; body: unknown }) => `${answer.status} ${JSON.stringify(answer.body).slice(0, 400)}`;

/** `written/gateorder/`'s files as a write takes them. */
function files() {
  const dir = join(import.meta.dir, "written", ID);
  return (readdirSync(dir, { recursive: true, withFileTypes: true }) as { name: string; parentPath: string; isFile(): boolean }[])
    .filter((entry) => entry.isFile())
    .map((entry) => {
      const path = relative(dir, join(entry.parentPath, entry.name));
      return { path, text: readFileSync(join(dir, path), "utf8") };
    });
}

/** The output of `command`, empty where it fails. */
const run = (command: string, args: string[]) => {
  try {
    return execFileSync(command, args, { encoding: "utf8" });
  } catch {
    return "";
  }
};

/** The keyed window `KERNEL_PID` started: its main process, the child of the kernel whose arguments hold `--keyed`. */
function windowPid(): number | null {
  for (const pid of run("pgrep", ["-P", KERNEL_PID]).split("\n").filter(Boolean)) {
    if (/\s--keyed(\s|$)/.test(run("ps", ["-o", "args=", "-p", pid]))) return Number(pid);
  }
  return null;
}

/** The inspector's port once `pid` listens after its `SIGUSR1`, else null at `WAIT`. */
async function inspectorPort(pid: number): Promise<number | null> {
  process.kill(pid, "SIGUSR1");
  for (const end = Date.now() + WAIT; Date.now() < end; await sleep(200)) {
    const port = run("lsof", ["-nP", "-a", "-p", String(pid), "-iTCP", "-sTCP:LISTEN", "-Fn"]).match(/^n127\.0\.0\.1:(\d+)$/m)?.[1];
    if (port) return Number(port);
  }
  return null;
}

/** A session on the main process's inspector: `main(fn, arg)` runs `fn(arg)` there, `require` in scope, and answers its value. */
async function inspect(port: number) {
  const [target] = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()) as { webSocketDebuggerUrl: string }[];
  const ws = new WebSocket(target!.webSocketDebuggerUrl);
  await new Promise((open, fail) => {
    ws.onopen = open;
    ws.onerror = fail;
  });
  let next = 0;
  const waiting = new Map<number, (answer: { result?: { result?: { value?: unknown }; exceptionDetails?: { exception?: { description?: string }; text?: string } } }) => void>();
  ws.onmessage = (m) => {
    const answer = JSON.parse(String(m.data));
    waiting.get(answer.id)?.(answer);
    waiting.delete(answer.id);
  };
  const main = async <A, T>(fn: (arg: A) => T | Promise<T>, arg: A): Promise<T> => {
    const id = ++next;
    const answer = await new Promise<Parameters<NonNullable<ReturnType<typeof waiting.get>>>[0]>((done) => {
      waiting.set(id, done);
      ws.send(JSON.stringify({ id, method: "Runtime.evaluate", params: { expression: `(${fn.toString()})(${JSON.stringify(arg)})`, includeCommandLineAPI: true, awaitPromise: true, returnByValue: true } }));
    });
    const thrown = answer.result?.exceptionDetails;
    if (thrown) throw new Error(thrown.exception?.description ?? thrown.text ?? "threw in main");
    return answer.result?.result?.value as T;
  };
  return { main, close: () => ws.close() };
}
type Main = Awaited<ReturnType<typeof inspect>>["main"];

// Each of these runs in the window's main process: `require` is the inspector's.
declare const require: (id: string) => typeof import("electron");
/** `js` run in the first live frame of the shown `/app/` window whose URL holds `part`. */
const inFrame = ({ part, js }: { part: string; js: string }) => {
  const { BrowserWindow } = require("electron");
  const win = BrowserWindow.getAllWindows().find((w) => w.isVisible() && w.webContents.getURL().includes("/app/"));
  const frame = win?.webContents.mainFrame.framesInSubtree.find((f) => !f.detached && f.url.includes(part));
  return frame ? frame.executeJavaScript(js) : Promise.reject(new Error(`no frame under ${part}`));
};
/** A real left click at `x`, `y` (CSS px of the page) in the shown `/app/` window, through its debugger's input, which
 *  reaches a pane's frame in its own process as `sendInputEvent` does not. */
const clickAt = async ({ x, y }: { x: number; y: number }) => {
  const { BrowserWindow } = require("electron");
  const win = BrowserWindow.getAllWindows().find((w) => w.isVisible() && w.webContents.getURL().includes("/app/"));
  if (!win) throw new Error("no shown window");
  const input = win.webContents.debugger;
  if (!input.isAttached()) input.attach("1.3");
  await input.sendCommand("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
  await input.sendCommand("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", clickCount: 1 });
  await input.sendCommand("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", clickCount: 1 });
  return true;
};
/** The page's requests from here on, each URL kept under `globalThis.gateSeen`, through the window's debugger. */
const watchRequests = () => {
  const { BrowserWindow } = require("electron");
  const win = BrowserWindow.getAllWindows().find((w) => w.isVisible() && w.webContents.getURL().includes("/app/"));
  if (!win) throw new Error("no shown window");
  const seen: string[] = [];
  (globalThis as unknown as { gateSeen: string[] }).gateSeen = seen;
  if (!win.webContents.debugger.isAttached()) win.webContents.debugger.attach("1.3");
  win.webContents.debugger.on("message", (_e, method, params) => void (method === "Network.requestWillBeSent" && seen.push(params.request.url)));
  return win.webContents.debugger.sendCommand("Network.enable").then(() => true);
};
const requestsSeen = () => (globalThis as unknown as { gateSeen?: string[] }).gateSeen ?? [];

const RECT = (selector: string) =>
  `(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return null; const r = el.getBoundingClientRect(); return { x: r.x + el.clientLeft, y: r.y + el.clientTop, width: r.width, height: r.height }; })()`;
const TEXT = (selector: string) => `document.querySelector(${JSON.stringify(selector)})?.innerText ?? null`;
type Rect = { x: number; y: number; width: number; height: number };

/** The page's text at `selector`, else null. */
const pageText = (main: Main, selector: string) => main(inFrame, { part: IN_PAGE, js: TEXT(selector) }).catch(() => null) as Promise<string | null>;
/** The pane's text at `gateorder.<eid>`, else null. */
const paneText = (main: Main, eid: string) => main(inFrame, { part: IN_FRAME, js: TEXT(`[data-eid="${ID}.${eid}"]`) }).catch(() => null) as Promise<string | null>;
/** A real click on `selector` in the page. */
async function clickPage(main: Main, selector: string) {
  const r = (await main(inFrame, { part: IN_PAGE, js: RECT(selector) })) as Rect | null;
  if (!r) throw new Error(`no ${selector} in the page`);
  return main(clickAt, { x: r.x + r.width / 2, y: r.y + r.height / 2 });
}
/** A real click on `gateorder.<eid>` in the pane's frame, at its place in the page. */
async function clickPane(main: Main, eid: string) {
  const outer = (await main(inFrame, { part: IN_PAGE, js: RECT(FRAME) })) as Rect | null;
  const inner = (await main(inFrame, { part: IN_FRAME, js: RECT(`[data-eid="${ID}.${eid}"]`) })) as Rect | null;
  if (!outer || !inner) throw new Error(`no ${eid} in ${ID}'s pane: the frame at ${JSON.stringify(outer)}, the button at ${JSON.stringify(inner)}`);
  return main(clickAt, { x: outer.x + inner.x + inner.width / 2, y: outer.y + inner.y + inner.height / 2 });
}
/** The pane's `gateorder.<eid>` once it is no longer `before`, else what it reads at `WAIT`. */
async function changed(main: Main, eid: string, before: string) {
  let text: string | null = before;
  for (const end = Date.now() + WAIT; Date.now() < end && (text === before || text === null); await sleep(100)) text = await paneText(main, eid);
  return text ?? "no frame";
}

type Approval = { id: string; state: string; route: string; account: string | null; pane: { plugin: string; version: string; written: boolean } | null; agent: unknown; why: string; summary: string; result: { status: number; body: unknown } | null };
const approvals = async () => ((await call("/read/approvals")).body ?? []) as unknown as Approval[];

let pid: number | null = null;
let session: Awaited<ReturnType<typeof inspect>> | null = null;
try {
  const pages = async () => Number((await call("/read/ui/clients")).body?.clients ?? 0);
  const loaded = await pages();
  const started = await call("/verb/ui/window", { args: [] });
  for (const end = Date.now() + WAIT; Date.now() < end && pid === null; await sleep(200)) pid = windowPid();
  // `SIGUSR1` ends a process that has not started Node yet: a page of its own says it has.
  for (const end = Date.now() + WAIT; Date.now() < end && (await pages()) === loaded; ) await sleep(200);
  const port = pid === null ? null : await inspectorPort(pid);
  if (started.status !== 200 || started.body?.keyed !== true || pid === null || port === null)
    throw new Error(`no keyed window to drive: ui/window ${said(started)}, its process ${pid ?? "not found"}, its inspector ${port ?? "not listening"}`);
  session = await inspect(port);
  const { main } = session;
  let toolbar: string | null = null;
  for (const end = Date.now() + 60_000; Date.now() < end && toolbar === null; await sleep(250)) toolbar = (await main(inFrame, { part: IN_PAGE, js: `document.querySelector('[data-eid="toolbar.layouts"]') ? "up" : null` }).catch(() => null)) as string | null;
  if (toolbar === null) throw new Error(`the keyed window ${pid} never showed its toolbar`);
  await main(watchRequests, null);
  const sent = async () => ((await main(requestsSeen, null)) as string[]).filter((url) => url.includes("/verb/approvals/"));

  const written = await Promise.race([call(`/verb/plugins/${ID}/write`, { base: null, files: files(), note: "the gate's order pane" }), sleep(WRITE_MS).then(() => ({ status: 0, body: { error: "the write took too long" } as Record<string, unknown> }))]);
  const placed = await call(`/verb/desk/${desk}/layout/add_pane`, { kind: KIND });
  let account: string | null = null;
  for (const end = Date.now() + WAIT; Date.now() < end && (account === null || account === "none"); await sleep(200)) account = await paneText(main, "account");
  const rows = ((await call("/read/link")).body?.accounts ?? []) as { id: string; live: boolean; approvals: boolean }[];
  const row = rows.find((one) => one.id === account);
  line(
    written.status === 200 && written.body?.name === WHO && placed.status === 200 && row?.live === false && row.approvals === false,
    `${WHO} written, its pane added in the keyed window ${pid} and picking a paper account with approvals off: write ${said(written)}, add_pane ${placed.status}, account ${account} ${row ? `${row.live ? "live" : "paper"}, approvals ${row.approvals}` : "no row"}`,
  );

  await clickPane(main, "place");
  const answer = await changed(main, "placed", "not placed");
  const staged = await paneText(main, "staged");
  const id = (await paneText(main, "approval")) ?? "";
  const parked = (await approvals()).find((one) => one.id === id);
  line(
    answer.startsWith("202 ") &&
      parked?.state === "pending" &&
      parked.route === `trading/${account}/draft/place` &&
      JSON.stringify(parked.pane) === JSON.stringify({ plugin: ID, version: "1", written: true }) &&
      parked.agent === null &&
      parked.why === WHY,
    `a real click on Place parks an approval naming the pane on ${account}, approvals off: stage ${staged?.slice(0, 200)}; place ${answer.slice(0, 400)}; the approval ${parked ? JSON.stringify({ state: parked.state, route: parked.route, pane: parked.pane, agent: parked.agent, why: parked.why, summary: parked.summary }) : "none"}`,
  );

  await clickPane(main, "again");
  const again = await changed(main, "again.said", "not placed again");
  const pending = (await approvals()).filter((one) => one.pane?.plugin === ID && one.state === "pending");
  line(
    again.startsWith("202 ") && id !== "" && again.includes(`"approval":"${id}"`) && pending.length === 1,
    `the same place again is its one approval, still pending: ${again.slice(0, 400)}; ${pending.length} pending`,
  );

  // The approve asked from inside the pane's own frame, through the runtime's `@taji/plugin`, as its code would.
  const APPROVE = `import("@taji/plugin").then((plugin) => plugin.verb(${JSON.stringify(`approvals/${id || "none"}/approve`)}, {})).then(
    (answer) => JSON.stringify(answer),
    (e) => JSON.stringify({ status: e.status, body: e.body }),
  )`;
  const fromFrame = String(await main(inFrame, { part: IN_FRAME, js: APPROVE }).catch((e: unknown) => String(e)));
  await sleep(1000);
  const still = (await call(`/read/approvals/${id || "none"}`)).body as Approval | null;
  const before = await sent();
  line(
    /"status":403\b/.test(fromFrame) && still?.state === "pending" && before.length === 0,
    `approvals/<id>/approve from inside the frame is refused 403, no /verb/approvals/ request leaving the window, the approval still pending: ${fromFrame}; the approval ${still?.state ?? "none"}; ${before.length} /verb/approvals/ requests${before.length ? `: ${before.join(" ")}` : ""}`,
  );

  const CARD = `[data-eid="approvals.card"][data-id="${id}"]`;
  let card: string | null = null;
  for (const end = Date.now() + WAIT; id && Date.now() < end && card === null; await sleep(200)) card = await pageText(main, CARD);
  const column = card === null ? await main(inFrame, { part: IN_PAGE, js: `(() => { const a = document.querySelector('[data-eid="approvals"]'); return a ? a.outerHTML.slice(0, 600) : "no approvals column; " + document.querySelectorAll('[data-eid="approvals.card"]').length + " cards" })()` }).catch((e: unknown) => String(e)) : "";
  const tag = card === null ? null : await pageText(main, `${CARD} .apv-pane`);
  if (card !== null) await clickPage(main, `${CARD} [data-eid="approvals.approve"]`);
  let done: Approval | null = null;
  for (const end = Date.now() + WAIT; card !== null && Date.now() < end && done?.state !== "done"; await sleep(250)) done = (await call(`/read/approvals/${id}`)).body as Approval | null;
  const intent = (done?.result?.body as { intent_id?: string } | undefined)?.intent_id;
  const orders = ((await call(`/read/trading/${account}/orders`)).body?.rows ?? []) as { intent?: { intent_id?: string; source?: unknown } }[];
  const order = orders.find((one) => intent !== undefined && one.intent?.intent_id === intent);
  const after = await sent();
  line(
    card?.startsWith(WHO) === true && tag === "pane" && done?.state === "done" && (done.result?.status ?? 0) < 300 && order?.intent?.source === "Human" && after.some((url) => url.endsWith(`/verb/approvals/${id}/approve`)),
    `its card names ${WHO}'s pane, and a real click on the keyed window's Approve sends it on its by-hand token, the order's source Human: ${card !== null ? `its card shown, pane tag ${JSON.stringify(tag)} (${JSON.stringify(card.slice(0, 200))})` : `no card: ${column}`}, the approval ${done ? `${done.state}, ${JSON.stringify(done.result).slice(0, 300)}` : "unread"}, the order ${order ? JSON.stringify(order.intent).slice(0, 300) : `none of ${orders.length}`}, requests ${after.join(" ") || "none"}`,
  );

  // The same window's Eject: a view's parts as code, drafted by hand, then dismissed; the next one kept.
  const VIEW = {
    title: "Gate view",
    params: { days: { type: "number", default: 30, min: 0, max: 90 } },
    root: { type: "section", title: "Gate section", children: [{ type: "slider", param: "days", label: "Gate days" }] },
  };
  const EJECT = '[data-eid="stock.view.eject_answer"]';
  const panes = async (list: "answers" | "panes") => ((await call(`/read/desk/${desk}/layout`)).body?.[list] ?? []) as { kind: string }[];
  const eject = async () => {
    const viewed = await call(`/verb/desk/${desk}/layout/add_pane`, { kind: "taji.view", provisional: true, props: VIEW });
    for (const end = Date.now() + WAIT; Date.now() < end && (await pageText(main, EJECT)) === null; ) await sleep(100);
    await clickPage(main, EJECT);
    let code: string | undefined;
    let drew: string | null = null;
    for (const end = Date.now() + WAIT; Date.now() < end && !drew?.includes("Gate days"); await sleep(100)) {
      code = (await panes("answers")).find((one) => one.kind.endsWith(".pane"))?.kind.split(".")[0];
      if (code) drew = (await main(inFrame, { part: `/plugin/${code}/frame`, js: TEXT("body") }).catch(() => null)) as string | null;
    }
    // A card that has only just come up takes no press.
    await sleep(READ_MS + 100);
    return { viewed, code, drew };
  };
  const { viewed, code, drew } = await eject();
  line(viewed.status === 200 && ["Gate section", "Gate days"].every((words) => drew?.includes(words)), `a real click on a view's Eject drafts the same parts as code: ${code ?? "no draft"} drew ${JSON.stringify(drew)}`);
  await clickPage(main, `[data-eid="answer"][data-kind="${code}.pane"] [data-eid="answer.dismiss"]`);
  let stands = true;
  for (const end = Date.now() + WAIT; Date.now() < end && stands; await sleep(100)) stands = ((await call("/read/plugins")).body as unknown as { id: string }[]).some((one) => one.id === code);
  line(code !== undefined && !stands, `Dismiss ends the draft: ${code} ${stands ? "still stands" : "is no plugin now"}`);

  const next = await eject();
  await clickPage(main, `[data-eid="answer"][data-kind="${next.code}.pane"] [data-eid="answer.keep"]`);
  let docked = false;
  for (const end = Date.now() + WRITE_MS; Date.now() < end && !docked; await sleep(250)) docked = (await panes("panes")).some((one) => one.kind === `${next.code}.pane`);
  const head = ((await call("/read/plugins")).body as unknown as { id: string; written?: { head: number | null } }[]).find((one) => one.id === next.code)?.written?.head;
  line(docked && head === 1, `a real click on Keep stores the next one and docks it: ${next.code}@${head}, ${docked ? "docked" : "not docked"}`);
} catch (e) {
  line(false, `the order rows threw: ${String(e)}`);
} finally {
  session?.close();
  if (pid !== null) {
    try {
      process.kill(pid);
    } catch {}
  }
}
process.exit(failed);
