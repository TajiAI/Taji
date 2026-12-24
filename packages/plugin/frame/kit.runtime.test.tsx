// The kit's trading parts as a written pane gets them: the runtime a frame is served (`ui/vite.config.ts` `runtimeBuild`) boots a
// view ejected to TSX and bundled as the kernel does it. Every read, draft and question the parts make reaches the host over the
// frame's port, so their hooks are the frame's: the page's own `fetch` and `WebSocket` are never touched.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { press, registerDom, until } from "@taji/kit/test/dom";
import type { ViewProps } from "../../../plugins/stock/ui/spec";

registerDom();
const { ejectViewToTsx } = await import("../../../plugins/stock/ui/eject");
const { fixture } = await import("../test/fixture");
const { API, connect } = await import("./channel");

const REPO = join(import.meta.dir, "../../..");
const out = mkdtempSync(join(tmpdir(), "kit-runtime-"));
const dir = join(out, "frame", "runtime", String(API));
const SERVED: Record<string, string> = { react: "react", "react/jsx-runtime": "jsx-runtime", "react-dom": "react-dom", "@taji/plugin": "plugin", "@taji/plugin/chart": "chart", "@taji/plugin/kit": "kit" };

beforeAll(async () => {
  const run = Bun.spawn([process.execPath, "-e", `const { runtimeBuild } = await import(${JSON.stringify(join(REPO, "ui/vite.config.ts"))}); await runtimeBuild(${JSON.stringify(out)});`], { cwd: join(REPO, "ui"), stdout: "ignore", stderr: "pipe" });
  const [said, code] = await Promise.all([new Response(run.stderr).text(), run.exited]);
  if (code !== 0) throw new Error(said);
}, 120_000);
afterAll(() => rmSync(out, { recursive: true, force: true }));

/** `code`, a bundle, its served names as the kernel's import map points them. */
const mapped = (code: string) => code.replace(/(from\s*)"([^"]+)"/g, (_, from: string, name: string) => `${from}"./${SERVED[name]}.js"`);

/** `files`, each by its path in a version, through the kernel's bundler. */
async function bundled(files: Record<string, string>): Promise<string> {
  const helper = readFileSync(join(REPO, "engine/crates/taji-host/src/pane.js"), "utf8");
  const stdin = JSON.stringify({ files, env: null, runtime: Object.keys(SERVED) });
  const run = Bun.spawn([process.execPath, "-e", helper], { stdin: Buffer.from(stdin), stdout: "pipe" });
  const { bundle, errors } = (await new Response(run.stdout).json()) as { bundle: { code: string }; errors: unknown[] };
  expect(errors).toEqual([]);
  return mapped(bundle.code);
}

const MADE = join(REPO, "engine/crates/taji/tests/fixtures/made");
const RELEASES = readdirSync(MADE);
/** A release's pane: as that release bundled it, `next`'s bundled now. */
async function left(release: string): Promise<string> {
  const pane = join(MADE, release, "pane");
  if (release !== "next") return mapped(readFileSync(join(pane, ".pane/plugin.js"), "utf8"));
  return bundled(Object.fromEntries(readdirSync(join(pane, "ui")).map((file) => [`ui/${file}`, readFileSync(join(pane, "ui", file), "utf8")])));
}

const QRV = { symbols: "equity:QRV" };
const VIEW: ViewProps = {
  root: {
    type: "stack",
    children: [
      { type: "table", source: { product: "movers" }, columns: [{ column: "last", format: "price" }] },
      { type: "table", source: { product: "acme.prints", words: QRV } },
      { type: "payoff", source: { product: "options/payoff", words: QRV } },
      { type: "levels", price: { product: "acme.levels", words: QRV, column: "spot" }, levels: [{ label: "Wall", tone: "up", value: { product: "acme.levels", words: QRV, column: "wall" } }] },
      { type: "profile", source: { product: "acme.bars", words: QRV }, columns: ["puts", "calls"] },
      { type: "card", children: [], action: { type: "set_symbol", symbol: "equity:QRV" } },
      { type: "card", children: [], action: { type: "ask_draft", text: "Why?" } },
      { type: "card", children: [], action: { type: "stage_draft", symbol: "equity:QRV", side: "buy", qty: "5", price: "12.5" } },
    ],
  },
};
const ROWS: Record<string, Record<string, unknown>[]> = {
  movers: [{ symbol: "equity:QRV", last: "412.3" }],
  "acme.levels": [{ spot: "100", wall: "110" }],
  "acme.bars": [{ price: [99, 100, 101], puts: [3, 2, 1], calls: [1, 2, 3] }],
};

const READS: Record<string, unknown> = {
  ui: { stage: "paper", display_tz: "America/New_York" },
  "options/payoff": fixture("wire/options-payoff.json"),
  "options/surface": fixture("wire/options-surface.json"),
  "data/coverage/equity": { rows: [] },
};

test("an ejected view's parts read, draft and ask through the frame's port in the runtime a frame is served, and every release's pane mounts there", async () => {
  const strays: string[] = [];
  Object.assign(globalThis, {
    fetch: async (input: unknown) => (strays.push(String(input)), Response.json({})),
    WebSocket: class {
      constructor(url: string) {
        strays.push(url);
      }
    },
  });
  const module = join(dir, "pane.js");
  writeFileSync(join(dir, "view.js"), await bundled({ "ui/plugin.tsx": ejectViewToTsx(VIEW, "view-test") }));
  for (const release of RELEASES) writeFileSync(join(dir, `made-${release}.js`), await left(release));
  writeFileSync(module, `import view from "./view.js";
${RELEASES.map((release, i) => `import made${i} from "./made-${release}.js";`).join("\n")}
export default { ...view, panes: [...view.panes, ${RELEASES.map((release, i) => `{ ...made${i}.panes[0], kind: "made.${release}" }`).join(", ")}] };
`);

  const calls: unknown[][] = [];
  const heard = (name: string) => calls.filter(([one]) => one === name).map(([, ...args]) => args);
  const faults: unknown[] = [];
  const { port1, port2 } = new MessageChannel();
  const host = connect(port2, {
    hello: (offer) => void calls.push(["hello", offer]),
    fault: (fault) => void faults.push(fault),
    state: () => null,
    overlay: () => {},
    pointer: () => {},
    read: (path: string) => (calls.push(["read", path]), READS[path.split("?")[0]!] ?? {}),
    verb: (path: string, body: unknown) => (calls.push(["verb", path, body]), { status: 200, body: {} }),
    openSocket(path: string, on: { opened(): void; frame(header: unknown, arrow: null): void }) {
      if (path === "/ws/market") on.opened();
      return {
        send(ask: { type: string; id: string; product: string }) {
          if (ask.type === "stream") calls.push(["stream", ask.product]);
          if (ask.type !== "get") return;
          calls.push(["get", ask.product]);
          on.frame({ type: "json", id: ask.id, body: { rows: ROWS[ask.product] ?? [], ...(ask.product === "chains" && { expiries: [] }), provider: "acme", lapsed: null, lost: 0 } }, null);
        },
        close() {},
      };
    },
    picked: (on: (account: unknown) => void) => (on({ id: "sim_1", alias: "Sim", live: false }), () => {}),
    ask: (question) => (calls.push(["ask", question]), "drafted"),
    say: (note) => void calls.push(["say", note]),
    setChartSymbol: (symbol) => void calls.push(["setChartSymbol", symbol]),
  });
  const root = document.body.appendChild(Object.assign(document.createElement("div"), { id: "root" }));
  root.dataset.module = module;
  await import(join(dir, "boot.js"));
  dispatchEvent(new MessageEvent("message", { source: window, ports: [port1] }));
  await until(() => calls.length > 0 || faults.length > 0);
  const mount = async (kind: string) => {
    let mounted = false;
    const mounting = host.call("mount", "panes", kind, { providers: [{ id: "acme", name: "Acme Data" }], tapes: ["acme.prints"] }).then(() => void (mounted = true));
    await until(() => mounted || faults.length > 0);
    expect([kind, faults]).toEqual([kind, []]);
    await mounting;
  };
  await mount("view-test.pane");

  expect([...new Set(heard("get").flat())].sort()).toEqual(["acme.bars", "acme.levels", "acme.prints", "movers", "quotes"]);
  expect(heard("stream").flat()).toContain("acme.prints");
  expect(heard("read").flat()).toContain("options/payoff?symbols=equity%3AQRV");
  expect([...root.querySelectorAll(".listing tbody td")].map((td) => td.textContent)).toEqual(["QRV", "412.30"]);
  expect(root.querySelector(".lvl-table tbody")!.textContent).toBe("Wall+10.00110.00");
  expect(root.querySelectorAll(".pf-row")).toHaveLength(3);
  expect(root.textContent).toContain("Max gain+$50.00");
  const named = () => root.querySelector('.vw-drawn [data-eid="view.by"]')!.textContent;
  expect(named()).toBe("Acme Data");
  await host.call("props", { providers: [{ id: "acme", name: "Acme" }], tapes: ["acme.prints"] });
  await until(() => named() !== "Acme Data");
  expect([named(), heard("read").flat().filter((path) => path === "plugins")]).toEqual(["Acme", []]);

  for (const eid of ["view.set_symbol", "view.ask_draft", "view.stage_draft"]) await press(root.querySelector(`[data-eid="${eid}"]`)!);
  await press(root.querySelector(".listing tbody tr")!);
  await until(() => heard("say").length > 0 && heard("setChartSymbol").length > 1);
  expect(heard("setChartSymbol")).toEqual([["equity:QRV"], ["equity:QRV"]]);
  expect(heard("ask")).toEqual([[{ text: "Why?" }]]);
  expect(heard("verb")).toMatchObject([["trading/sim_1/draft/stage", { symbol: "equity:QRV", side: "buy", qty: "5", price: "12.5", live: false }]]);
  expect(heard("say")).toEqual([["QRV is in your ticket, not sent"]]);
  for (const release of RELEASES) {
    await mount(`made.${release}`);
    expect(root.textContent).toContain("Made");
  }
  expect([faults, strays]).toEqual([[], []]);

  const sheet = readFileSync(join(dir, "runtime.css"), "utf8");
  expect([".listing", ".lvl-table", ".pf-row"].filter((rule) => !sheet.includes(rule))).toEqual([]);
  host.close();
}, 30_000);
