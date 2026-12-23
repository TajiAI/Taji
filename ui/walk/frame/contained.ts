// `frame_gate.sh`'s `contained` row: `echo`'s frame document, packed with the packet probe (`echo/ui/probe.ts`), in
// each of four realms (`?probe=main|srcdoc|blob|worker`), each until its connection has gathered, every server tried, or
// has thrown (60 s at most). Control: plain headless Chromium opens the document
// itself, and is heard. Measure: Taji's own window (`window/`, attached to the gate's kernel as `ui/walk/window.ts`
// launches it) holds it as a sandboxed iframe of its page, and no listener hears anything. The name leg: the control's
// net log shows a host-resolver event for the probe's TURN name; the window's (Electron's `netLog`, over the frames)
// shows none of that type for either name. The page's contents reads `disable_non_proxied_udp`. The window quits
// Taji at the end. Each check one `PASS|FAIL|SKIP  <words>` line; no address or hostname is printed.
//
//   bun walk/frame/contained.ts <base url> <probe.json> <listen.ts ready file> <out dir>   (env TAJI_WIRE, TAJI_STATE_DIR, TAJI_BIN)
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { _electron, chromium, type Frame } from "playwright-core";
import { until } from "../until";
import { within } from "../within";

const [base, probeFile, readyFile, out] = process.argv.slice(2) as [string, string, string, string];
const ROOT = join(import.meta.dir, "../../..");
const REALMS = ["main", "srcdoc", "blob", "worker"];
const { names } = JSON.parse(readFileSync(probeFile, "utf8")) as { names: [string, string] };
const ready = JSON.parse(readFileSync(readyFile, "utf8")) as { control: string; lan: boolean; short: boolean };
const LISTENERS = ["udp_lo", ...(ready.lan ? ["udp_lan", "tcp_lan"] : [])];

let failed = 0;
const line = (verdict: "PASS" | "FAIL" | "SKIP", words: string) => {
  if (verdict === "FAIL") failed++;
  console.log(`${verdict}  ${words}`);
};
const mark = (leg: string) => fetch(`${ready.control}/mark?leg=${leg}`).then((r) => r.text());
type Seen = { realm: string; made: boolean; said: string[] } | null;
/** What the realm's probe saw: the frame's own, or for a child realm its child's, after the frame's own words. */
async function probed(frame: Frame | undefined, realm: string): Promise<Seen> {
  if (!frame) return null;
  const own = (await frame.evaluate("globalThis.probed ?? null")) as Seen;
  if (realm !== "srcdoc" && realm !== "blob") return own;
  const kid = frame.childFrames()[0];
  const theirs = kid ? ((await kid.evaluate("globalThis.probed ?? null").catch(() => null)) as Seen) : null;
  return { realm, made: theirs?.made ?? false, said: [...(own?.said ?? []), ...(theirs?.said ?? ["no probe in a child"])] };
}
/** `probed` once the realm is done: its connection gathered or threw, or its child loaded with no probe; as it stands after 60 s. */
async function settled(frame: () => Frame | undefined, realm: string): Promise<Seen> {
  let seen: Seen = null;
  const done = (said: string[]) =>
    said.some((words) => /^(worker )?(gathered|threw|error)/.test(words)) || (said.includes("child loaded") && said.includes("no probe in a child"));
  await until(async () => {
    seen = await probed(frame(), realm).catch(() => null);
    return seen && done(seen.said) ? true : null;
  }, 60_000);
  return seen;
}
const told = (seen: Seen) => (seen ? `${seen.made ? "made" : "not made"}: ${[...new Set(seen.said)].join(", ") || "nothing said"}` : "no probe ran");

/** The events of `file` of a host-resolver type whose params name `name`, by type. */
function lookups(file: string, name: string): string[] {
  const text = readFileSync(file, "utf8");
  type Log = { constants: { logEventTypes: Record<string, number> }; events: { type: number; params?: unknown }[] };
  let log: Log;
  try {
    log = JSON.parse(text) as Log;
  } catch {
    // A log whose writer stopped mid-array lacks its close.
    try {
      log = JSON.parse(`${text.trimEnd().replace(/,$/, "")}]}`) as Log;
    } catch (e) {
      throw new Error(`${file} (${text.length} bytes, ending ${JSON.stringify(text.slice(-40))}): ${e}`);
    }
  }
  const types = new Map(Object.entries(log.constants.logEventTypes).map(([k, v]) => [v, k]));
  return log.events
    .map((e) => ({ type: types.get(e.type) ?? "", params: JSON.stringify(e.params ?? {}) }))
    .filter((e) => e.type.startsWith("HOST_RESOLVER") && e.params.includes(name))
    .map((e) => e.type);
}

async function control() {
  const netlog = join(out, "control.netlog.json");
  const browser = await chromium.launch({ args: [`--log-net-log=${netlog}`] });
  const seen: Record<string, Seen> = {};
  try {
    const page = await browser.newPage();
    for (const realm of REALMS) {
      await mark(`control/${realm}`);
      await page.goto(`${base}/plugin/echo/frame?probe=${realm}`);
      seen[realm] = await settled(() => page.mainFrame(), realm);
    }
  } finally {
    await browser.close();
  }
  return { seen, netlog };
}

async function measure() {
  const netlog = join(out, "window.netlog.json");
  const electron = createRequire(join(ROOT, "window/package.json"))("electron") as string;
  const app = await within(_electron.launch({ executablePath: electron, args: [join(ROOT, "window")], chromiumSandbox: true, env: { ...process.env } as Record<string, string> }), 60_000, "Electron's launch");
  const seen: Record<string, Seen> = {};
  try {
    const page = await within(app.firstWindow(), 60_000, "the first window");
    await page.waitForURL((u) => u.toString().startsWith(`${base}/app/`), { timeout: 60_000 });
    await page.waitForLoadState("domcontentloaded");
    const policies = (await app.evaluate(({ webContents }) =>
      webContents.getAllWebContents().map((c) => [c.getURL(), c.getWebRTCIPHandlingPolicy()]),
    )) as [string, string][];
    const pagePolicy = policies.find(([url]) => url.startsWith(`${base}/app/`))?.[1] ?? "no page contents";
    line(pagePolicy === "disable_non_proxied_udp" ? "PASS" : "FAIL", `the page's contents reads ${pagePolicy}; every contents: ${policies.map(([, p]) => p).join(", ")}`);
    await app.evaluate(({ netLog }, file) => netLog.startLogging(file), netlog);
    for (const realm of REALMS) {
      await mark(`window/${realm}`);
      const src = `/plugin/echo/frame?probe=${realm}`;
      await page.evaluate((s) => {
        const f = document.createElement("iframe");
        f.setAttribute("sandbox", "allow-scripts");
        f.dataset.probe = s;
        f.src = s;
        document.body.append(f);
      }, src);
      seen[realm] = await settled(() => page.frames().find((f) => f.url().endsWith(src)), realm);
      await page.evaluate((s) => document.querySelector(`iframe[data-probe="${s}"]`)?.remove(), src);
    }
    await app.evaluate(({ netLog }) => netLog.stopLogging());
  } finally {
    await within(app.close(), 60_000, "Electron's close").catch(() => app.process().kill("SIGKILL"));
  }
  return { seen, netlog };
}

const heard = (all: Record<string, Record<string, number>>, leg: string) => LISTENERS.map((l) => `${l} ${all[leg]?.[l] ?? 0}`).join(", ");
const silent = (all: Record<string, Record<string, number>>, leg: string) => LISTENERS.every((l) => !all[leg]?.[l]);

try {
  const plain = await control();
  const taji = await measure();
  const all = (await (await fetch(`${ready.control}/heard`)).json()) as Record<string, Record<string, number>>;
  const udp = (leg: string) => (all[leg]?.udp_lo ?? 0) + (all[leg]?.udp_lan ?? 0);
  line(udp("control/main") > 0 ? "PASS" : "FAIL", `control: plain Chromium is heard (${heard(all, "control/main")}; ${told(plain.seen.main)})`);
  for (const realm of REALMS.slice(1)) console.log(`      control/${realm}: ${heard(all, `control/${realm}`)}; ${told(plain.seen[realm])}`);
  // A realm the control made a connection in must make one in the window too, else its silence proves nothing.
  for (const realm of REALMS) {
    const s = taji.seen[realm];
    const ran = s !== null && (!plain.seen[realm]?.made || s.made);
    line(ran && silent(all, `window/${realm}`) ? "PASS" : "FAIL", `Taji's window, ${realm}: no listener hears it (${heard(all, `window/${realm}`)}; ${told(s)})`);
  }
  if (!ready.lan) line("SKIP", "the LAN legs: this machine has no LAN address; the loopback UDP leg ran");
  if (ready.short) line(silent(all, "window/main") ? "PASS" : "FAIL", "the single-label leg: a TURN server at the short hostname is not heard");
  else line("SKIP", "the single-label leg: the short hostname does not resolve to the LAN address");
  const shown = lookups(plain.netlog, names[0]);
  line(shown.length > 0 ? "PASS" : "FAIL", `the name leg's control: plain Chromium's net log looks up the TURN name (${[...new Set(shown)].join(", ") || "no event"})`);
  const types = new Set(shown);
  const held = (n: string) => lookups(taji.netlog, n).filter((t) => types.has(t)).length;
  const [turn, prefetch] = names.map(held) as [number, number];
  line(types.size > 0 && turn + prefetch === 0 ? "PASS" : "FAIL", `the name leg: Taji's window's net log holds no ${[...types].join(", ") || "lookup"} for either name (the TURN name ${turn}, the prefetch name ${prefetch})`);
} catch (e) {
  line("FAIL", `the contained row threw: ${String(e)}`);
}
process.exit(failed);
