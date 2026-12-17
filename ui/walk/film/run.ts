// The film's chapters on a real kernel: boots the `headless` example (the kernel plus the keyless `fake` source), opens
// the real page on it in headless Chrome, plays each chapter's agent calls through a scripted agent's turns (`agent.ts`) and its presses in the page, and
// writes every failure it sees to `<out>/findings.json`, a screenshot per chapter end (`chN.png`) and per failed assert, and
// the run's video (`<out>/video/film.webm`) with each chapter's span in it (`<out>/chapters.json`).
// Builds nothing. Exit code = findings, `expected` rows aside (capped at 255).
//
//   KERNEL=<headless example> [UI_DIR=<bundle>] [PLUGIN_BIN=<dir of taji-gex, taji-orderflow>] bun run ui/walk/film/run.ts <out> [chN…]
import { type ChildProcess, spawn } from "node:child_process";
import { chmodSync, copyFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, openSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { tableFromIPC } from "apache-arrow";
import { chromium, type Page, type Video } from "playwright-core";
import { bindAgent } from "./agent";
import { ch1 } from "./ch1";
import { ch2 } from "./ch2";
import { ch3 } from "./ch3";
import { ch4 } from "./ch4";
import { ch5 } from "./ch5";
import { ch6 } from "./ch6";

const ROOT = resolve(import.meta.dir, "../../..");
const KERNEL = process.env.KERNEL ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, "target"), "debug/examples/headless");
const UI_DIR = process.env.UI_DIR ?? join(ROOT, "ui/dist");
const PLUGIN_BIN = process.env.PLUGIN_BIN ?? dirname(dirname(KERNEL));
/** Chapters 1-5's clock: 15:00Z on the day, inside the regular session, flowing from the film's boot. */
const SESSION_CLOCK = () => `2026-11-13T15:00:00Z@${Math.floor(Date.now() / 1000)}`;
/** One second before FAKE's quote crosses its planted live call wall (`examples/headless/drift.rs` `LIVE_CROSS`), standing
 *  until ch6 starts it once its watch is judged, as `tests/headless/generative.rs` `product_alert` does. A `@ready` clock
 *  also starts when the kernel first spawns a process plugin, which `taji-orderflow` does at its first call, so ch6 calls
 *  it only once its watch is judged. */
const WATCH_CLOCK = "2026-11-13T19:20:59Z@ready";
/** The chapters that boot a kernel of their own, laying `taji-orderflow` alone, on the watch clock; the page opens on FAKEGAP. */
const WATCH_KERNEL = new Set(["ch6"]);
/** The process plugins each kernel lays. */
const SESSION_LAY = ["taji-gex", "taji-orderflow"];
const WATCH_LAY = ["taji-orderflow"];
/** How long a step's outcome may take to show. */
const SEE_MS = 10_000;
/** A Robinhood account as `taji_trading::accounts::mint` writes its row at link (`venue.rs`: live only, its record its
 *  venue word), with a synthetic tail and no hash or MAC, as a row minted with no open vault has. */
const ROBINHOOD = {
  id: "robinhood_live_0000",
  brokerage: "robinhood-agentic",
  live: true,
  alias: "Robinhood live ····0000",
  tail: "0000",
  hash: "",
  kind: "",
  record: "robinhood-agentic",
  linked_at: "2026-12-01T00:00:00Z",
  approved: true,
  approvals: null,
  mac: "",
};
/** Refusals the brief says the route gates: written as `expected`, not counted. */
const EXPECTED = [
  /^verb\/link\/data\/link$/,
  /^verb\/trading\/[^/]+\/draft\/place$/,
  // No logo service is set (`TAJI_LOGO_URL`), so a symbol's logo is 404 and `Logo` draws its letter.
  /^app\/logo\//,
];

export type Kind = "http" | "console" | "pageerror" | "requestfailed" | "assert" | "expected";
export type Finding = { chapter: string; step: string; kind: Kind; detail: string };

/** What a chapter plays on. `desk` is the kernel's id of the desk the chapters act on: the active one, then each built. */
export type Film = {
  page: Page;
  desk: string;
  /** Names the step the findings after it belong to. */
  step: (name: string) => void;
  /** Polls `probe` for `want` up to `ms` (10 s): `true` passes, a string says what is seen instead and is the assert's detail. */
  see: (want: string, probe: () => Promise<true | string>, ms?: number) => Promise<boolean>;
  /** The harness's own read (local token), for checking what the kernel holds. */
  read: <T>(path: string) => Promise<T>;
  /** Starts the kernel's clock, standing at `WATCH_CLOCK` until then (`POST /verb/clock/start`). */
  startClock: () => Promise<void>;
  /** The harness's own `GET /get/<path>` (local token), its Arrow rows as objects: a non-2xx throws its status and body. */
  get: (path: string) => Promise<Record<string, unknown>[]>;
  /** `get`'s answer's Arrow schema metadata instead of its rows. */
  getMeta: (path: string) => Promise<Map<string, string>>;
  /** While a turn runs (an `act`'s `during`): the working card and its row, then, where `rim` names a pane (null while none
   *  is known yet), the attention rim on it. `what` names the call. */
  working: (what: string, rim?: () => Promise<number | null>) => Promise<void>;
  /** The call-wall study's id once `study.ts` has run it on this kernel. */
  study?: string;
};

const CHAPTERS: Record<string, (film: Film) => Promise<void>> = { ch1, ch2, ch3, ch4, ch5, ch6 };

const [out, ...asked] = process.argv.slice(2);
if (!out) throw new Error("usage: bun run ui/walk/film/run.ts <out dir> [chN…]");
const chosen = asked.length ? asked : Object.keys(CHAPTERS);
for (const one of chosen) if (!CHAPTERS[one]) throw new Error(`no chapter ${one}: ${Object.keys(CHAPTERS).join(", ")}`);
if (!existsSync(KERNEL)) throw new Error(`no kernel at ${KERNEL}: cargo build -p taji-open --example headless`);
if (!existsSync(join(UI_DIR, "index.html"))) throw new Error(`no bundle at ${UI_DIR}: pnpm --filter @taji/ui build`);
mkdirSync(out, { recursive: true });

const findings: Finding[] = [];
let chapter = "boot";
let step = "boot";
const note = (kind: Kind, detail: string) => findings.push({ chapter, step, kind, detail });
const pending: Promise<unknown>[] = [];
const nap = (ms: number) => new Promise((wake) => setTimeout(wake, ms));

/** The kernel, as `market_kernel.sh` boots one: its own state, store, home and HOME under a new temp dir, keyless settings. */
/** The scripted agent (`acp.ts`) is the kernel's `agy`: its shim dir leads the kernel's PATH, so no real agent CLI runs.
 *  `ROBINHOOD` lies in its accounts as a link leaves a row, its credential never in the vault, so it boots unbound. */
async function boot(clock: string, lay: string[], symbol: string): Promise<{ kernel: ChildProcess; state: string; base: string; shim: string }> {
  const r = mkdtempSync(join(process.env.TMPDIR ?? tmpdir(), "film."));
  const [state, plugins, shim] = [join(r, "state"), join(r, "plugins"), join(r, "bin")];
  for (const dir of [state, plugins, shim, join(r, "store"), join(r, "home"), join(r, "user")]) mkdirSync(dir, { recursive: true });
  writeFileSync(join(shim, "agy"), `#!/bin/sh\nexec '${process.execPath}' '${join(import.meta.dir, "acp.ts")}' '${shim}' 2>>'${join(r, "acp.log")}'\n`);
  chmodSync(join(shim, "agy"), 0o755);
  copyFileSync(join(ROOT, "engine/crates/taji/src/plugin_dev/keyless.json"), join(state, "settings.json"));
  mkdirSync(join(state, "accounts"));
  writeFileSync(join(state, "accounts", `${ROBINHOOD.id}.json`), `${JSON.stringify(ROBINHOOD, null, 2)}\n`);
  for (const id of lay) {
    const bin = join(PLUGIN_BIN, id);
    if (!existsSync(bin)) {
      note("assert", `no ${bin}: ${id} not laid (cargo build in plugins/${id}, or PLUGIN_BIN)`);
      continue;
    }
    const src = join(ROOT, "plugins", id);
    cpSync(src, join(plugins, id), { recursive: true, filter: (path) => !/\/(src|tests|fixtures|target)$/.test(path) });
    copyFileSync(bin, join(plugins, id, id));
  }
  const log = openSync(join(r, "kernel.log"), "w");
  const kernel = spawn(KERNEL, [], {
    stdio: ["ignore", log, log],
    env: {
      ...process.env,
      PATH: `${shim}:${process.env.PATH}`,
      HOME: join(r, "user"),
      USERPROFILE: join(r, "user"),
      TAJI_HEADLESS: "1",
      TAJI_WIRE: "0",
      TAJI_STATE_DIR: state,
      TAJI_STORE_DIR: join(r, "store"),
      TAJI_HOME: join(r, "home"),
      TAJI_PLUGINS: plugins,
      TAJI_NO_UPDATE_CHECK: "1",
      TAJI_NO_REPORT: "1",
      TAJI_PYTHON: join(ROOT, ".python"),
      TAJI_CLOCK: clock,
      TAJI_SYMBOL: symbol,
      TAJI_TIMEFRAME: "1m",
      TAJI_UI_DIR: UI_DIR,
      // A test kernel asks no outside service for logos.
      TAJI_LOGO_URL: "",
    },
  });
  console.log(`kernel pid ${kernel.pid}, root ${r}`);
  const end = Date.now() + 300_000;
  while (Date.now() < end && kernel.exitCode === null) {
    if (existsSync(join(state, "agent-token"))) {
      const base = `http://127.0.0.1:${readFileSync(join(state, "wire-port"), "utf8").trim()}`;
      const link = await fetch(`${base}/read/link`, { headers: { "x-taji-token": readFileSync(join(state, "wire-token"), "utf8").trim() } }).catch(() => null);
      if (link?.ok && (await link.text()).includes('"bound":true')) return { kernel, state, base, shim };
    }
    await nap(200);
  }
  kernel.kill();
  throw new Error(`the kernel did not come up; its log: ${join(r, "kernel.log")}`);
}

/** The pane the attention rim's box sits on (within 2 px), `over no pane` with a box matching none, null with no rim. */
const rimmed = (page: Page) =>
  page.evaluate(() => {
    const rim = document.querySelector('[data-eid="agent.attention"]')?.getBoundingClientRect();
    if (!rim) return null;
    const near = (a: DOMRect, b: DOMRect) => Math.abs(a.left - b.left) <= 2 && Math.abs(a.top - b.top) <= 2 && Math.abs(a.width - b.width) <= 2 && Math.abs(a.height - b.height) <= 2;
    const pane = [...document.querySelectorAll('[data-eid="pane"][data-pane-id]')].find((one) => near(one.getBoundingClientRect(), rim));
    return pane?.getAttribute("data-pane-id") ?? `over no pane (${[rim.left, rim.top, rim.width, rim.height].map(Math.round).join(",")})`;
  });

let kernel: ChildProcess | null = null;
let base = "";
let local = "";
let headers: Record<string, string> = {};
const stop = () => kernel && kernel.exitCode === null && kernel.kill();
process.on("SIGINT", () => {
  stop();
  process.exit(130);
});
const read = async <T>(path: string): Promise<T> => (await fetch(`${base}/read/${path}`, { headers })).json() as Promise<T>;
const table = async (path: string) => {
  const answer = await fetch(`${base}/get/${path}`, { headers });
  if (!answer.ok) throw new Error(`get/${path} ${answer.status} ${await answer.text()}`);
  return tableFromIPC(new Uint8Array(await answer.arrayBuffer()));
};
const get = async (path: string) => (await table(path)).toArray().map((row: { toJSON: () => Record<string, unknown> }) => row.toJSON());
const getMeta = async (path: string) => (await table(path)).schema.metadata;

const browser = await chromium.launch({ channel: "chrome", headless: true });
/** One video of the whole run (`<out>/video/film.webm`) and each chapter's span in it, seconds, for a reviewer to seek. */
const size = { width: 1440, height: 900 };
const context = await browser.newContext({ viewport: size, recordVideo: { dir: join(out, "video"), size } });
let video: Video | null = null;
const filmed = Date.now();
const spans: { chapter: string; start_s: number; end_s: number }[] = [];
try {
  const page = await context.newPage();
  video = page.video();
  // A CSP violation's line, and Chromium's line for a refused response, repeat a row below that names its source or route.
  const repeated = (text: string) => text.includes("Content Security Policy directive") || text.startsWith("Failed to load resource: the server responded with a status of");
  page.on("console", (message) => message.type() === "error" && !repeated(message.text()) && note("console", message.text()));
  page.on("pageerror", (error) => note("pageerror", error.message));
  await page.exposeBinding("filmViolation", (_, seen: string) => void note("console", seen));
  await page.addInitScript(() =>
    document.addEventListener("securitypolicyviolation", (e) => {
      const said = `CSP ${e.effectiveDirective} blocked ${e.blockedURI || "inline"} at ${e.sourceFile}:${e.lineNumber}:${e.columnNumber}, sample ${JSON.stringify(e.sample)}`;
      void (window as unknown as { filmViolation: (seen: string) => Promise<void> }).filmViolation(said);
    }),
  );
  // A read whose last reader unmounts (a desk switch) is cancelled, and the next mount reads it again.
  const cancelled = (method: string, url: string, error: string) => method === "GET" && new URL(url).pathname.startsWith("/read/") && error === "net::ERR_ABORTED";
  page.on("requestfailed", (request) => {
    const error = request.failure()?.errorText ?? "";
    note(cancelled(request.method(), request.url(), error) ? "expected" : "requestfailed", `${request.method()} ${request.url()} ${error}`);
  });
  page.on("response", (response) => {
    if (response.status() < 400) return;
    const at = { chapter, step };
    const route = new URL(response.url()).pathname.slice(1);
    pending.push(
      response
        .json()
        .catch(() => null)
        .then((body: { error?: string } | null) => {
          const kind = EXPECTED.some((one) => one.test(route)) ? "expected" : "http";
          findings.push({ ...at, kind, detail: `page ${response.request().method()} ${route} ${response.status()} ${body?.error ?? ""}`.trim() });
        }),
    );
  });

  const film: Film = {
    page,
    desk: "",
    step: (name) => {
      step = name;
      console.log(`  ${chapter} ${name}`);
    },
    see: async (want, probe, ms = SEE_MS) => {
      const end = Date.now() + ms;
      let saw = "nothing";
      for (;;) {
        const seen = await probe().catch((e: Error) => `threw ${e.message}`);
        if (seen === true) return true;
        saw = seen;
        if (Date.now() >= end) break;
        await nap(250);
      }
      note("assert", `expected ${want}; saw ${saw}`);
      await page.screenshot({ path: join(out, `${chapter}-${step.replace(/[^a-z0-9]+/gi, "_")}.png`) });
      return false;
    },
    read,
    startClock: async () => {
      const started = await fetch(`${base}/verb/clock/start`, { method: "POST", headers, body: "" });
      if (!started.ok) note("http", `harness verb/clock/start ${started.status} ${await started.text()}`);
    },
    get,
    getMeta,
    working: async (what, rim) => {
      const carded = await film.see(`the working card and its row while ${what} runs`, async () => {
        const row = page.locator('[data-eid="agent.thread"] [data-eid="agent.thread.row"]');
        if ((await row.count()) === 0) return (await page.locator('[data-eid="agent.thread"]').count()) > 0 ? "a working card with no row" : "no working card";
        return ((await row.first().textContent()) ?? "").trim() !== "" ? true : "an empty row";
      });
      if (!carded || !rim) return;
      await film.see(`the attention rim on the pane ${what} names`, async () => {
        const pane = await rim();
        const on = await rimmed(page);
        return pane !== null && on === String(pane) ? true : `${pane === null ? "no pane named yet" : `pane ${pane}`}; ${on === null ? "no rim" : `rim on ${on}`}`;
      });
    },
  };
  /** Boots a kernel and opens the page on it, then stops the one it replaces. */
  const move = async (watch: boolean) => {
    const clock = watch ? WATCH_CLOCK : SESSION_CLOCK();
    const booted = await boot(clock, watch ? WATCH_LAY : SESSION_LAY, watch ? "equity:FAKEGAP" : "equity:FAKE");
    const old = kernel;
    ({ kernel, base } = booted);
    local = readFileSync(join(booted.state, "wire-token"), "utf8").trim();
    headers = { "x-taji-token": local, "content-type": "application/json" };
    const opened = (await (await fetch(`${base}/verb/ui/open`, { method: "POST", headers, body: "{}" })).json()) as { url: string };
    // The page's "today" is the kernel's. `Date` alone is shifted: Playwright's fake clock also takes `performance` and
    // frames, and a second kernel's page then never finishes an exit animation.
    const [at, anchor] = clock.split("@") as [string, string];
    await page.addInitScript((ahead) => {
      const held = window as unknown as { filmDate?: DateConstructor };
      const Real = (held.filmDate ??= Date);
      window.Date = class extends Real {
        constructor(...of: [number?]) {
          super(...((of.length ? of : [Real.now() + ahead]) as [number]));
        }
        static override now() {
          return Real.now() + ahead;
        }
      } as DateConstructor;
    }, Date.parse(at) - (anchor === "ready" ? Date.now() : Number(anchor) * 1000));
    await page.goto(`${opened.url}&view=desk`, { waitUntil: "domcontentloaded" });
    await page.waitForSelector("canvas[data-backend]", { timeout: 30_000 });
    if (old && old.exitCode === null) old.kill();
    film.desk = (await read<{ id: string; active: boolean }[]>("desks")).find((row) => row.active)!.id;
    film.study = undefined;
    bindAgent(base, local, booted.shim, () => film.desk, ({ route, status, body }) => {
      if (status < 400) return;
      const detail = `agent ${route} ${status} ${(body as { error?: string } | null)?.error ?? JSON.stringify(body)}`;
      note(EXPECTED.some((one) => one.test(route)) ? "expected" : "http", detail);
    });
  };
  let watching: boolean | null = null;
  for (const one of chosen) {
    chapter = one;
    step = "boot";
    console.log(one);
    if (watching !== WATCH_KERNEL.has(one)) {
      watching = WATCH_KERNEL.has(one);
      await move(watching);
    }
    step = "start";
    const start_s = (Date.now() - filmed) / 1000;
    try {
      await CHAPTERS[one]!(film);
    } catch (e) {
      note("assert", `the chapter stopped: ${(e as Error).message}`);
    }
    await page.screenshot({ path: join(out, `${one}.png`) });
    spans.push({ chapter: one, start_s, end_s: (Date.now() - filmed) / 1000 });
  }
  await Promise.all(pending);
} finally {
  await context.close();
  if (video) renameSync(await video.path(), join(out, "video/film.webm"));
  await browser.close();
  stop();
}
writeFileSync(join(out, "chapters.json"), `${JSON.stringify(spans, null, 2)}\n`);

writeFileSync(join(out, "findings.json"), `${JSON.stringify(findings, null, 2)}\n`);
const counted = findings.filter((one) => one.kind !== "expected").length;
console.log(`${counted} findings (${findings.length - counted} expected refusals): ${join(out, "findings.json")}`);
process.exit(Math.min(counted, 255));
