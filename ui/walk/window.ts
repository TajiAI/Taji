// The real window: Taji's Electron main (`window/`) attached to the walk's
// kernel, proven after Chrome has driven the page. WebGPU is measured here,
// on this Mac's own adapter, never assumed from Chrome's.
//
//   bun ui/walk/window.ts <base url> <token> <out dir>   (env TAJI_WIRE, TAJI_STATE_DIR, TAJI_BIN)
import { spawn } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { _electron, type ElectronApplication, type Response } from "playwright-core";
import { fetched, within } from "./within";

const [base, token, out] = process.argv.slice(2) as [string, string, string];
const ROOT = join(import.meta.dir, "../..");
// The backend the page walk found this machine's Chrome offering (`walk.ts` writes it): where Chrome
// has WebGPU the window must too; where it has none (a Linux box), the window's chart is on WebGL2.
const GPU = existsSync(join(out, "backend")) ? readFileSync(join(out, "backend"), "utf8").trim() : "webgpu";

let failed = 0;
const pass = (step: string, saw: string) => console.log(`PASS ${step} (${saw})`);
const fail = (step: string, want: string, saw: string) => {
  console.log(`FAIL ${step}: expected ${want}, got ${saw}`);
  failed = 1;
};
const is = (step: string, want: unknown, saw: unknown) =>
  String(want) === String(saw) ? pass(step, String(saw)) : fail(step, String(want), String(saw));

/** The walk's own window, closed on the way out whatever happened. */
let running: ElectronApplication | undefined;
/** The section running: a wait that gives out names it. */
let where = "launching Electron";
const STEP_MS = 15_000;

const main = async () => {
  const electron = createRequire(join(ROOT, "window/package.json"))("electron") as string;
  // `chromiumSandbox`: else Playwright puts `--no-sandbox` before the app's path on Linux, where the
  // window's argument parse reads it as the app and the path as a flag (`taji ui: usage`); `taji ui`
  // starts Electron sandboxed, so the walk does too.
  const app = await within(_electron.launch({ executablePath: electron, args: [join(ROOT, "window")], chromiumSandbox: true, env: { ...process.env } as Record<string, string> }), 60_000, where);
  running = app;
  // Electron's own words, said when Quit leaves it open (w10).
  let electronSaid = "";
  app.process().stderr?.on("data", (chunk) => void (electronSaid = (electronSaid + chunk).slice(-4000)));
  const evaluate = app.evaluate.bind(app) as (...args: unknown[]) => Promise<unknown>;
  app.evaluate = ((fn: unknown, arg: unknown) => within(evaluate(fn, arg), STEP_MS, `${where}: Electron's main`)) as typeof app.evaluate;
  const page = await within(app.firstWindow(), 60_000, "the first window");
  const csp: string[] = [];
  page.on("console", (m) => {
    if (/Content Security Policy/.test(m.text())) csp.push(m.text());
  });
  // A dead renderer never answers `executeJavaScript`: bounded at `ms`, not by `app.evaluate`'s own STEP_MS.
  const inPage = (code: string, ms = 15_000) =>
    within(evaluate(({ BrowserWindow }: typeof import("electron"), js: string) => BrowserWindow.getAllWindows()[0]!.webContents.executeJavaScript(js), code) as Promise<unknown>, ms, `the page (${code})`);
  // In the page: the element at a selector once it is in the DOM, awaited off its mutations.
  const shows = `((at) => new Promise((done) => {
    const one = () => document.querySelector(at);
    if (one()) return done(one());
    new MutationObserver((_, seen) => one() && (seen.disconnect(), done(one()))).observe(document, { subtree: true, childList: true });
  }))`;
  // A try that throws is seen (its words are what a failing step shows) but never `done`: a timeout's string is not an answer.
  const until = async (code: string, done: (v: unknown) => boolean, ms: number) => {
    let seen: unknown;
    for (const deadline = Date.now() + ms; Date.now() < deadline; await new Promise((wake) => setTimeout(wake, 250))) {
      const asked = await inPage(code, Math.max(1000, deadline - Date.now())).then((v) => ({ v }), (e: unknown) => ({ e: String(e) }));
      seen = "v" in asked ? asked.v : asked.e;
      if ("v" in asked && done(asked.v)) break;
    }
    return seen;
  };
  where = "the first /app/ load";
  // The window shows "starting Taji…" first; the page is the first `/app/` load.
  await page.waitForURL((u) => u.toString().startsWith(`${base}/app/`), { timeout: 60_000 });
  await page.waitForLoadState("domcontentloaded");

  // ── w1. the page loaded ────────────────────────────────────────────────────
  where = "w1 the page loaded";
  const loaded = page.url();
  loaded.startsWith(`${base}/app/`) ? pass("w1 the window shows /app/", loaded) : fail("w1 the window shows /app/", `${base}/app/…`, loaded);
  is("w1 the title", "Taji", await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]?.getTitle()));

  // ── w2. WebGPU on this Mac, measured ───────────────────────────────────────
  where = "w2 WebGPU";
  const adapter = await within(page.evaluate(async () => {
    // The DOM lib carries no WebGPU types; the four fields are all this reads.
    type Adapter = { info: { vendor: string; architecture: string; device: string; description: string } };
    const gpu = (navigator as unknown as { gpu?: { requestAdapter(o: object): Promise<Adapter | null> } }).gpu;
    const a = await gpu?.requestAdapter({ powerPreference: "high-performance" });
    return a && { vendor: a.info.vendor, architecture: a.info.architecture, device: a.info.device, description: a.info.description };
  }), 15_000, "w2 the adapter probe");
  if (GPU === "webgpu") adapter ? pass("w2 a WebGPU adapter", JSON.stringify(adapter)) : fail("w2 a WebGPU adapter", "an adapter", "null");
  else console.log(`NOTE w2 this machine's Chrome offers no WebGPU, so the window's chart is held to ${GPU} (its adapter: ${JSON.stringify(adapter)})`);
  // The pane says "…" until its renderer has picked a backend.
  const backend = await page
    .waitForFunction(() => {
      const named = document.querySelector("canvas[data-bars][data-backend]")?.getAttribute("data-backend");
      return named && named !== "…" ? named : null;
    }, undefined, { timeout: 30_000 })
    .then((named) => named.jsonValue())
    .catch(() => "no canvas[data-backend] past …");
  is("w2 data-backend", adapter ? "webgpu" : GPU, backend);
  await new Promise((wake) => setTimeout(wake, 1500)); // a frame with the marks, for the shot
  await page.screenshot({ path: join(out, "window.png") });
  if (GPU === "webgpu" && (!adapter || backend !== "webgpu")) {
    console.log("  gpu feature status:", JSON.stringify(await app.evaluate(({ app }) => app.getGPUFeatureStatus())));
    console.log("  gpu info:", JSON.stringify(await app.evaluate(({ app }) => app.getGPUInfo("complete"))));
  }

  // ── w3. the allow-list: one source a served link form cites to the browser, nothing else anywhere
  where = "w3 the allow-list";
  await app.evaluate(({ shell }) => {
    const left: string[] = [];
    (globalThis as { left?: string[] }).left = left;
    shell.openExternal = async (url: string) => {
      left.push(url);
    };
  });
  const before = page.url();
  await within(page.evaluate(() => {
    window.open("https://docs.alpaca.markets/docs/trading-api");
    window.open("https://example.com/");
    location.href = "https://example.com/";
  }), 15_000, "w3 the page's opens");
  await new Promise((wake) => setTimeout(wake, 1000));
  is("w3 one window", 1, app.windows().length);
  is("w3 the page stayed", before, page.url());
  is(
    "w3 only the vendor page left",
    JSON.stringify(["https://docs.alpaca.markets/docs/trading-api"]),
    JSON.stringify(await app.evaluate(() => (globalThis as { left?: string[] }).left)),
  );

  // ── w4. the reload dead end ────────────────────────────────────────────────
  where = "w4 the reload dead end";
  await page.reload({ waitUntil: "domcontentloaded" });
  const dead = (await page.locator(".empty").textContent()) ?? "";
  dead.includes("taji ui") ? pass("w4 a reload says how to open Taji again", dead) : fail("w4 a reload says how to open Taji again", "text naming taji ui", dead || "no .empty text");

  // ── w5. the CSP ────────────────────────────────────────────────────────────
  where = "w5 the CSP";
  const policy = await within(page.evaluate(() => fetch("/app/").then((r) => r.headers.get("content-security-policy"))), 15_000, "w5 the CSP read");
  policy ? pass("w5 /app/ carries a CSP", policy) : fail("w5 /app/ carries a CSP", "a policy", String(policy));
  is("w5 no CSP violation", "[]", JSON.stringify(csp));

  // ── w6. the clipboard ──────────────────────────────────────────────────────
  where = "w6 the clipboard";
  await page.bringToFront();
  is(
    "w6 the page writes the clipboard",
    "ok",
    await within(page.evaluate(() => navigator.clipboard.writeText("taji").then(() => "ok", (e: unknown) => String(e))), 15_000, "w6 the clipboard write"),
  );

  // ── w7. the renderer dies and the page returns ─────────────────────────────
  where = "w7 the renderer dies";
  // Playwright's page dies with its renderer and is not revived, so from here
  // the kernel's nonce count and the window's own webContents are the probes.
  const auth = { headers: { "x-taji-token": token } };
  // `{"clients": <n>}`; anything else is no count, and a step comparing it fails rather than passing NaN against NaN.
  const clients = async () => {
    const read = (await (await fetched(`${where}: read/ui/clients`, `${base}/read/ui/clients`, auth)).json()) as { clients?: unknown };
    if (typeof read.clients !== "number") throw new Error(`ui/clients answered ${JSON.stringify(read)}, not {"clients": <n>}`);
    return read.clients;
  };
  const exchanged = await clients();
  await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.webContents.forcefullyCrashRenderer());
  let now = exchanged;
  for (const deadline = Date.now() + 15_000; now === exchanged && Date.now() < deadline; ) {
    await new Promise((wake) => setTimeout(wake, 250));
    now = await clients();
  }
  is("w7 the window re-mints (a nonce exchanged)", exchanged + 1, now);
  is("w7 the page is /app/ again", `${base}/app/`, await inPage("location.href"));
  const again = await until("document.querySelector('canvas[data-bars][data-backend]')?.getAttribute('data-backend')", (v) => !!v && v !== "…", 30_000);
  is("w7 the chart is back", adapter ? "webgpu" : GPU, again);
  if (GPU === "webgpu" && again !== "webgpu") console.log("  gpu feature status:", JSON.stringify(await app.evaluate(({ app }) => app.getGPUFeatureStatus())));

  // ── w8. a second `taji ui --form vault` opens the sheet in place ───────────
  where = "w8 a second `--form`";
  // A page global survives nothing but a same-document navigation.
  await inPage("window.__walk = 'alive'");
  const at = await inPage("location.href");
  const second = spawn(electron, [join(ROOT, "window"), "--form", "vault"], { env: process.env, stdio: ["ignore", "ignore", "pipe"] });
  let said = "";
  second.stderr.on("data", (chunk) => (said += chunk));
  const exited = await Promise.race([
    new Promise<string>((done) => second.on("exit", (code) => done(String(code)))),
    new Promise<string>((done) => setTimeout(() => done("still running after 10 s"), 10_000)),
  ]);
  is("w8 the second instance exits 0", "0", exited);
  if (exited !== "0") {
    console.log(`  its stderr: ${said}`);
    second.kill();
  }
  is(
    "w8 the vault sheet opens",
    "vault",
    await until(`document.querySelector('[data-eid="link.sheet"][data-form="vault"]') ? "vault" : null`, (v) => v === "vault", 10_000),
  );
  is("w8 the address is unchanged", at, await inPage("location.href"));
  is("w8 the page survived (no reload)", "alive", await inPage("window.__walk"));
  is("w8 one window", 1, await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows().length));
  await app.evaluate(({ BrowserWindow }) => {
    const wc = BrowserWindow.getAllWindows()[0]!.webContents;
    wc.sendInputEvent({ type: "keyDown", keyCode: "Escape" });
    wc.sendInputEvent({ type: "keyUp", keyCode: "Escape" });
  });

  // ── w11. Connect on Connections shows the sheet's view over the pane; Esc in it removes both ──
  where = "w11 the sheet's view";
  // The view's own contents in the main: its id, URL, whether it shows, and its bounds.
  const view = () =>
    app.evaluate(({ BrowserWindow }) => {
      const child = BrowserWindow.getAllWindows()[0]!.contentView.children.find((one) => "webContents" in one) as Electron.WebContentsView | undefined;
      return child ? { id: child.webContents.id, url: child.webContents.getURL(), shown: child.getVisible(), bounds: child.getBounds() } : null;
    });
  await inPage(`document.querySelector('[data-eid="side.account"]').click(); "clicked"`);
  await inPage(`${shows}('[data-eid="side.account.connections"]').then((one) => (one.click(), "clicked"))`, 15_000);
  is(
    "w11 Connections shows Alpaca's Link",
    "shown",
    await until(`document.querySelector('[data-eid="prov.alpaca.link"][data-form="alpaca-paper"]') ? "shown" : null`, (v) => v === "shown", 15_000),
  );
  await inPage(`document.querySelector('[data-eid="prov.alpaca.link"][data-form="alpaca-paper"]').click(); "clicked"`);
  let shownView = await view();
  for (const deadline = Date.now() + 15_000; !shownView?.shown && Date.now() < deadline; shownView = await view()) await new Promise((wake) => setTimeout(wake, 250));
  is("w11 the view loads the sheet's page", true, shownView?.url.startsWith(`${base}/app/sheet/`) ?? false);
  is("w11 the view shows", true, shownView?.shown ?? false);
  // The walk's page is at zoom 1: the view's bounds are the pane's CSS px.
  const slot = (await inPage(`(() => { const r = document.querySelector('[data-eid="link.sheet"][data-slot]').getBoundingClientRect(); return [r.x, r.y, r.width, r.height].map(Math.round); })()`)) as number[];
  const bounds = shownView ? [shownView.bounds.x, shownView.bounds.y, shownView.bounds.width, shownView.bounds.height] : [];
  is("w11 the view sits on the pane", true, bounds.length === 4 && bounds.every((n, i) => Math.abs(n - slot[i]!) <= 1));
  // The view shows once its page has drawn the form (`taji.ready`); Esc in it closes it.
  const drawn = () =>
    app.evaluate(({ BrowserWindow }) => {
      const child = BrowserWindow.getAllWindows()[0]!.contentView.children.find((one) => "webContents" in one) as Electron.WebContentsView | undefined;
      return child ? (child.webContents.executeJavaScript(`document.querySelector('[data-eid="link.sheet"]')?.dataset.form ?? null`) as Promise<string | null>) : null;
    });
  let drawnForm = await drawn();
  for (const deadline = Date.now() + 15_000; drawnForm !== "alpaca-paper" && Date.now() < deadline; drawnForm = await drawn()) await new Promise((wake) => setTimeout(wake, 250));
  is("w11 the view draws Alpaca's Link", "alpaca-paper", drawnForm);
  const beforeEscId = await app.evaluate(({ BrowserWindow }) => {
    const child = BrowserWindow.getAllWindows()[0]!.contentView.children.find((one) => "webContents" in one) as Electron.WebContentsView | undefined;
    if (!child) return null;
    child.webContents.sendInputEvent({ type: "keyDown", keyCode: "Escape" });
    child.webContents.sendInputEvent({ type: "keyUp", keyCode: "Escape" });
    return child.webContents.id;
  });
  let gone = await view();
  for (const deadline = Date.now() + 10_000; gone !== null && Date.now() < deadline; gone = await view()) await new Promise((wake) => setTimeout(wake, 250));
  gone === null
    ? pass("w11 Esc removes the view", "null")
    : fail("w11 Esc removes the view", "null", `${JSON.stringify(gone)} (before Escape id=${beforeEscId}, after Escape id=${gone.id})`);
  is("w11 and the pane", "gone", await until(`document.querySelector('[data-eid="link.sheet"]') ? null : "gone"`, (v) => v === "gone", 10_000));

  // ── w12. a hidden view gives the page the keys: what is typed then reaches no sheet field ──
  where = "w12 the hidden view's keys";
  await inPage(`document.querySelector('[data-eid="prov.alpaca.link"][data-form="alpaca-paper"]').click(); "clicked"`);
  for (const deadline = Date.now() + 15_000; (await view())?.shown !== true && Date.now() < deadline; ) await new Promise((wake) => setTimeout(wake, 250));
  for (const deadline = Date.now() + 15_000; (await drawn()) !== "alpaca-paper" && Date.now() < deadline; ) await new Promise((wake) => setTimeout(wake, 250));
  /** Runs `js` in the view's page. */
  const inSheet = (js: string) =>
    app.evaluate(({ BrowserWindow }, js) => {
      const child = BrowserWindow.getAllWindows()[0]!.contentView.children.find((one) => "webContents" in one) as Electron.WebContentsView;
      return child.webContents.executeJavaScript(js) as Promise<unknown>;
    }, js);
  // Each key the view's page hears, and its fields' values: a walk's kernel may show a step with no key field.
  const sheetHeard = () => inSheet(`JSON.stringify({ keys: window.__keys ?? 0, fields: [...document.querySelectorAll('input:not([type="radio"]):not([aria-hidden="true"])')].map((one) => one.value) })`);
  await inSheet(`window.__keys = 0; addEventListener("keydown", () => window.__keys++, true); document.querySelector('input:not([type="radio"])')?.focus(); "listening"`);
  // Which contents holds the window's focus, off their `focus` events: the walk's window need not be the OS's key window,
  // where `isFocused()` reads false for both. The view is focused as a click into it would.
  await app.evaluate(({ BrowserWindow }) => {
    const win = BrowserWindow.getAllWindows()[0]!;
    const child = win.contentView.children.find((one) => "webContents" in one) as Electron.WebContentsView;
    const held = globalThis as { holder?: string };
    held.holder = "the sheet";
    win.webContents.on("focus", () => void (held.holder = "the page"));
    child.webContents.on("focus", () => void (held.holder = "the sheet"));
    child.webContents.focus();
  });
  /** Types `keys` into the contents holding the focus, as the user's own typing lands, and says whose it is. */
  const typed = (keys: string[]) =>
    app.evaluate(({ BrowserWindow }, keys) => {
      const win = BrowserWindow.getAllWindows()[0]!;
      const child = win.contentView.children.find((one) => "webContents" in one) as Electron.WebContentsView;
      const { holder } = globalThis as { holder?: string };
      const to = holder === "the page" ? win.webContents : child.webContents;
      for (const key of keys) for (const type of ["keyDown", "char", "keyUp"] as const) to.sendInputEvent({ type, keyCode: key });
      return holder;
    }, keys);
  const unheard = await sheetHeard();
  await inPage(`window.taji.sheet.place(null).then(() => "hidden")`);
  is("w12 the view hides", false, (await view())?.shown);
  is("w12 the page holds the keys", "the page", await typed(["x", "y", "z"]));
  await new Promise((wake) => setTimeout(wake, 500));
  is("w12 no key reached the sheet and no sheet field changed", unheard, await sheetHeard());
  await app.evaluate(({ BrowserWindow }) => {
    const wc = BrowserWindow.getAllWindows()[0]!.webContents;
    wc.sendInputEvent({ type: "keyDown", keyCode: "Escape" });
    wc.sendInputEvent({ type: "keyUp", keyCode: "Escape" });
  });
  let hiddenGone = await view();
  for (const deadline = Date.now() + 10_000; hiddenGone !== null && Date.now() < deadline; hiddenGone = await view()) await new Promise((wake) => setTimeout(wake, 250));
  is("w12 Esc on the page closes the hidden view", "null", JSON.stringify(hiddenGone));

  // ── w9. the first close says once that Taji keeps running; closing leaves Taji in the tray ──
  where = "w9 the first close";
  // The tray's cues play in a page that is never shown (`sounding`, `?gate=sound`), so a window is one that shows.
  const windows = () => app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows().filter((w) => w.isVisible()).length);
  await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.close());
  const once = "Taji keeps running so what runs in it does. Quit Taji stops it.";
  is("w9 the first close says it once", once, await until(`document.querySelector('[data-eid="close.once.said"]')?.textContent ?? null`, (v) => v === once, 10_000));
  is("w9 and holds the window", 1, await windows());
  is("w9 the once is remembered", true, existsSync(join(process.env.TAJI_STATE_DIR ?? "", "electron", "closed-once")));
  // Clicked off a timer: the window goes before a synchronous click could answer.
  await inPage(`setTimeout(() => document.querySelector('[data-eid="close.once.close"]').click(), 0); "clicked"`);
  // Playwright's pages outlive a renderer that died (w7), so the windows are counted in the Electron main.
  let open = 1;
  for (const deadline = Date.now() + 10_000; open !== 0 && Date.now() < deadline; ) {
    await new Promise((wake) => setTimeout(wake, 250));
    open = await windows();
  }
  is("w9 no window", 0, open);
  is("w9 Electron lives", true, await app.evaluate(({ app }) => app.isReady()));
  is("w9 the kernel lives", 200, (await fetched(`${where}: read/ui/clients`, `${base}/read/ui/clients`, auth)).status);
  // A card answer in no layout is drawn by the capture page that is never shown, and its picture comes back: the PNG's signature.
  where = "w9 a card answer captured with no window";
  const asked = { headers: { ...auth.headers, "content-type": "application/json" } };
  const desks = (await (await fetched(`${where}: desks`, `${base}/read/desks`, auth)).json()) as { id: string; active: boolean }[];
  const added = await fetched(`${where}: add_pane`, `${base}/verb/desk/${desks.find((one) => one.active)!.id}/layout/add_pane`, { ...asked, method: "POST", body: JSON.stringify({ kind: "taji.card", props: { study: "none" }, provisional: true }) });
  const answer = ((await added.json()) as { pane_ids: number[] }).pane_ids[0];
  // The capture page opens as the window closes: an ask before it connects is 409 `no_window`.
  let picture = await fetched(`${where}: capture`, `${base}/read/ui/capture?pane=${answer}`, auth, 30_000);
  for (const deadline = Date.now() + 30_000; picture.status === 409 && Date.now() < deadline; ) {
    await new Promise((wake) => setTimeout(wake, 500));
    picture = await fetched(`${where}: capture`, `${base}/read/ui/capture?pane=${answer}`, auth, 30_000);
  }
  const png = Buffer.from(await picture.arrayBuffer());
  is("w9 the answer's picture", "200 89504e47", `${picture.status} ${png.subarray(0, 4).toString("hex")}`);
  writeFileSync(join(out, "card-closed.png"), png);
  // The kernel's client count is global: the hidden pages the close spawned (`sounding`, `capturing`) mint too, and the
  // capturer's may open after `activate` is asked. The proof of the reopened window's own exchange is its own page's
  // read under its token, heard off every page from before it opens.
  const heard: Response[] = [];
  let hear = () => {};
  app.context().on("response", (r) => {
    heard.push(r);
    hear();
  });
  const nth = (i: number) => (i < heard.length ? Promise.resolve(heard[i]!) : new Promise<Response>((done) => (hear = () => done(heard[i]!))));
  // `open()` destroys the hidden pages before it makes the window, so the window then alive is the reopened one.
  const made = await app.evaluate(({ app, BrowserWindow }) => {
    app.emit("activate");
    return BrowserWindow.getAllWindows().map((one) => one.webContents.id);
  });
  is("w9 activate opens a window", 1, made.length);
  const ownRead = async () => {
    for (let i = 0; ; i++) {
      const r = await nth(i);
      // A `/read/` URL is a fetch, never a navigation, so its frame is known; a page whose window is gone is not it.
      if (!r.url().startsWith(`${base}/read/`) || !r.request().headers()["x-taji-token"]) continue;
      const holder = await app.browserWindow(r.frame().page()).catch(() => null);
      if (holder && (await holder.evaluate((one) => one.webContents.id).catch(() => null)) === made[0]) return r;
    }
  };
  const authed = await within(ownRead(), 60_000, `${where}: the reopened page's first read`).then(
    (r) => `${r.status()} ${r.url().slice(base.length)}`,
    (e: unknown) => String(e),
  );
  authed.startsWith("200 ")
    ? pass("w9 its page reads on a fresh token (a nonce exchanged)", authed)
    : fail("w9 its page reads on a fresh token (a nonce exchanged)", "200 on its first /read/", authed);
  is("w9 the page is /app/", `${base}/app/`, await until("location.href", (v) => v === `${base}/app/`, 10_000));

  // ── w10. Quit Taji, with nothing running, quits at once and the window goes ──
  where = "w10 Quit Taji";
  // The reopened page is /app/ before its shell has drawn: the account menu is awaited, as its Quit Taji is.
  await inPage(`${shows}('[data-eid="side.account"]').then((one) => (one.click(), "opened"))`, 60_000);
  is("w10 the account menu's Quit Taji", "Quit Taji", await inPage(`${shows}('[data-eid="side.account.quit"]').then((one) => one.textContent)`, 60_000));
  // Electron's exit (a 60 s hang guard): Playwright detaches its own inspector on "Waiting for the debugger to disconnect".
  const closed = app.waitForEvent("close", { timeout: 60_000 }).then(
    () => "closed",
    () => "still open after 60 s",
  );
  await inPage(`setTimeout(() => document.querySelector('[data-eid="side.account.quit"]').click(), 0); "clicked"`);
  is("w10 Quit closes the window and its process", "closed", await closed);
  // Quit asks first while something runs or Taji holds an exit (`ui/src/shell/Quit.tsx`): a window left open names it.
  if ((await closed) !== "closed") {
    console.log(`  the page shows: ${String(await inPage(`document.querySelector('[data-eid="quit.confirm"]')?.textContent ?? "no quit confirm"`).catch(String))}`);
    console.log(`  Electron said: ${electronSaid}`);
    await within(app.close(), STEP_MS, `${where}: Electron's close`);
  }
};

// Whatever hangs past this, a step named by `where` fails the walk and Electron is killed, never waited on.
const WALK_MS = Number(process.env.WALK_WINDOW_MS ?? 300_000);
const watchdog = setTimeout(() => {
  console.log(`FAIL the window walk did not finish in ${WALK_MS / 1000} s, at ${where}`);
  running?.process().kill("SIGKILL");
  process.exit(1);
}, WALK_MS);
await main().catch((e: unknown) => {
  console.log(`FAIL the window walk threw at ${where}: ${String(e)}`);
  failed = 1;
});
clearTimeout(watchdog);
// A close that never answers leaves Electron behind: killed, so the walk still exits.
if (running) await within(running.close(), 15_000, "Electron's close").catch(() => running?.process().kill("SIGKILL"));
process.exit(failed);
