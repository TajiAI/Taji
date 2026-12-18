// The sheet's plugins in a DOM: a plugin shipped with Taji that runs from boot, turned on through the consent its 409
// answers and turned off by its switch, a compiled-in one's and a bundled one's switch, and a plugin's own data budget
// set, each post as the kernel takes it.
import { answered, press, registerDom, until } from "@taji/kit/test/dom";
import { beforeEach, expect, test } from "bun:test";

registerDom("http://localhost/sheet/");
/** The reads a test serves, by path; any other is a 404. */
let reads: Record<string, unknown> = {};
/** Each verb's answers by path, in order; a verb with none left answers 200 `{}`. */
let answers: Record<string, { status: number; body: unknown }[]> = {};
const posts: { url: string; body: unknown }[] = [];
globalThis.fetch = (async (url: string, init?: RequestInit) => {
  if (init?.method === "POST") {
    posts.push({ url, body: JSON.parse(String(init.body)) });
    const answer = answers[url]?.shift() ?? { status: 200, body: {} };
    return new Response(JSON.stringify(answer.body), { status: answer.status });
  }
  const body = reads[String(url).replace("/read/", "")];
  return new Response(JSON.stringify(body ?? { error: "not_found" }), { status: body === undefined ? 404 : 200 });
}) as unknown as typeof fetch;

const { act, createElement } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { default: Plugins } = await import("./Install");

const LINES = [
  "Overnight scan (scan) 0.1.0, published by Taji.",
  "Runs its own program, scan, confined to its own folder.",
  'Runs fetch in the sandbox as its helper "fetch", reaching only its own hosts.',
  "Runs from the moment Taji starts, whether or not anything reads it.",
];
/** Overnight scan's row: waiting for your consent, or seated on it. */
const scan = (on: boolean) => ({
  id: "scan",
  name: "Overnight scan",
  version: "0.1.0",
  source: "build",
  enabled: on,
  reason: on ? null : "consent",
  consent: { lines: LINES, digest: "d-row" },
  sidecars: [{ name: "fetch", confined: true }],
});

beforeEach(() => {
  queryClient.clear();
  document.body.innerHTML = "";
  posts.length = 0;
  answers = {};
});

async function shown(rows: unknown[]) {
  reads = { plugins: rows, "plugins/index": [] };
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(createElement(QueryClientProvider, { client: queryClient }, createElement(Plugins, { asked: { form: "plugins", target: null } }))));
  await answered(queryClient);
  return root;
}
const find = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);

test("a bundled consent posts enable with the digest", async () => {
  const root = await shown([scan(false)]);
  expect(find("plugins.row.scan")!.textContent).toContain("0.1.0 · Waits for your consent");
  expect(find("plugins.row.scan.uninstall")).toBeNull();
  expect(find("plugins.row.scan.turn")!.textContent).toBe("Turn on");
  // The kernel's lines may have moved since the row was read: the page draws those its 409 answers, and posts their digest.
  const now = [...LINES.slice(0, 3), "Connects to api.scan.example.", LINES[3]!];
  answers["/verb/plugins/enable"] = [
    { status: 409, body: { error: "consent", reason: "Read what this plugin may do, then consent to it.", lines: now, digest: "d-now" } },
    { status: 200, body: { ...scan(true), consent: { lines: now, digest: "d-now" } } },
  ];
  await press(find("plugins.row.scan.turn")!);
  await until(() => find("plugins.install") !== null);
  const page = document.querySelector('[data-form="enable"]')!;
  expect(page.textContent).toContain("Turn on a plugin shipped with Taji");
  expect(page.textContent).toContain("0.1.0 · shipped with Taji");
  expect([...page.querySelectorAll('[data-eid="plugins.line"]')].map((line) => line.textContent)).toEqual(now);
  expect(find("plugins.install")!.textContent).toBe("Turn on");
  await press(find("plugins.install")!);
  await until(() => find("plugins.installed") !== null);
  expect(find("plugins.installed")!.textContent).toBe("Overnight scan 0.1.0 is on.");
  expect(posts).toEqual([
    { url: "/verb/plugins/enable", body: { id: "scan" } },
    { url: "/verb/plugins/enable", body: { id: "scan", digest: "d-now" } },
  ]);
  await act(async () => root.unmount());
});

test("a consented bundled plugin has a switch that disables it", async () => {
  const root = await shown([scan(true), { id: "alpaca", version: "1.0.0", source: "build", enabled: true, reason: null, consent: null, sidecars: [] }]);
  // A compiled-in provider the Plugins dialog draws no card for is not listed.
  expect(find("plugins.row.alpaca")).toBeNull();
  const row = find("plugins.row.scan")!;
  expect(row.textContent).toContain("0.1.0 · On");
  expect(find("plugins.row.scan.helpers")!.textContent).toBe("Sandboxed helper: fetch");
  expect(find("plugins.row.scan.uninstall")).toBeNull();
  expect(find("plugins.row.scan.turn")!.textContent).toBe("Turn off");
  answers["/verb/plugins/disable"] = [{ status: 200, body: scan(false) }];
  await press(find("plugins.row.scan.turn")!);
  await answered(queryClient);
  expect(posts).toEqual([{ url: "/verb/plugins/disable", body: { id: "scan" } }]);
  await act(async () => root.unmount());
});

test("a consented bundled plugin that is off still has the switch that disables it", async () => {
  // Seated on your consent but off: `plugins/enable` would answer its row unchanged, so only Turn off withdraws the consent.
  const off = { ...scan(false), reason: "its process exited 5 times in 10 minutes: off until Taji restarts" };
  const root = await shown([off]);
  expect(find("plugins.row.scan")!.textContent).toContain(`0.1.0 · Off: ${off.reason}`);
  expect(find("plugins.row.scan.turn")!.textContent).toBe("Turn off");
  answers["/verb/plugins/disable"] = [{ status: 200, body: scan(false) }];
  await press(find("plugins.row.scan.turn")!);
  await answered(queryClient);
  expect(posts).toEqual([{ url: "/verb/plugins/disable", body: { id: "scan" } }]);
  await act(async () => root.unmount());
});

/** Tailscale's row: compiled in, with a helper; `relaunch` what the next launch makes of its switch. */
const tailscale = (enabled: boolean, relaunch: boolean | null) => ({
  id: "tailscale",
  name: "Tailscale",
  version: "0.1.0",
  source: "build",
  enabled,
  reason: enabled ? null : "disabled",
  consent: null,
  relaunch,
  sidecars: [{ name: "tailscale", confined: false }],
});

test("a compiled-in plugin's switch posts plugins/disable, and its row says the next launch reads it", async () => {
  const root = await shown([tailscale(true, null)]);
  expect(find("plugins.row.tailscale")!.textContent).toContain("0.1.0 · On");
  expect(find("plugins.row.tailscale.relaunch")).toBeNull();
  expect(find("plugins.row.tailscale.uninstall")).toBeNull();
  expect(find("plugins.row.tailscale.turn")!.textContent).toBe("Turn off");
  answers["/verb/plugins/disable"] = [{ status: 200, body: tailscale(true, false) }];
  reads.plugins = [tailscale(true, false)];
  await press(find("plugins.row.tailscale.turn")!);
  await answered(queryClient);
  expect(posts).toEqual([{ url: "/verb/plugins/disable", body: { id: "tailscale" } }]);
  await until(() => find("plugins.row.tailscale.relaunch") !== null);
  expect(find("plugins.row.tailscale.relaunch")!.textContent).toBe("Off after relaunch");
  expect(find("plugins.row.tailscale")!.textContent).toContain("0.1.0 · On");
  expect(find("plugins.row.tailscale.turn")!.textContent).toBe("Turn on");
  await act(async () => root.unmount());
});

test("a plugin shipped with Taji you turned off is listed Off, and Turn on posts plugins/enable", async () => {
  const off = { id: "taji-gex", name: "GEX", version: "0.1.0", source: "build", enabled: false, reason: "disabled", consent: null, relaunch: null, sidecars: [] };
  const root = await shown([off, tailscale(false, true)]);
  expect(find("plugins.row.taji-gex")!.textContent).toContain("0.1.0 · Off");
  expect(find("plugins.row.taji-gex.turn")!.textContent).toBe("Turn on");
  expect(find("plugins.row.tailscale.relaunch")!.textContent).toBe("On after relaunch");
  expect(find("plugins.row.tailscale.turn")!.textContent).toBe("Turn off");
  answers["/verb/plugins/enable"] = [{ status: 200, body: { ...off, enabled: true, reason: null } }];
  await press(find("plugins.row.taji-gex.turn")!);
  await answered(queryClient);
  expect(posts).toEqual([{ url: "/verb/plugins/enable", body: { id: "taji-gex" } }]);
  await act(async () => root.unmount());
});

/** A field typed into as a person does: React hears the input event. */
const typeInto = (input: HTMLElement, value: string) =>
  act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });

/** GEX's row: a process plugin with a verb, its budget and spend, named like Taji. */
const gex = (budget: string) => ({ id: "taji-gex", name: "Taji", version: "0.1.0", source: "build", enabled: true, reason: null, consent: null, sidecars: [], data_budget: budget, spent_usd: "3.2" });

test("the budget field posts plugins/budget, its sheet naming the plugin by its id", async () => {
  reads = { plugins: [gex("0")], "plugins/index": [] };
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(createElement(QueryClientProvider, { client: queryClient }, createElement(Plugins, { asked: { form: "plugins", target: "taji-gex" } }))));
  await answered(queryClient);
  const page = document.querySelector('[data-form="plugin-budget"]')!;
  expect(page.textContent).toContain("Data budget of Taji (taji-gex)");
  expect(page.textContent).toContain("Neither taji-gex nor your agent can raise it.");
  expect(find("plugins.budget.now")!.textContent).toBe("What taji-gex may spend on data while its commands run: now $0.00, $3.20 spent.");
  const field = find("plugins.budget") as HTMLInputElement;
  // Not dollars: said in words, nothing posted.
  await typeInto(field, "ten");
  await press(find("plugins.budget.set")!);
  expect(find("link.sheet.error")!.textContent).toBe("Type the data budget in dollars");
  expect(posts).toEqual([]);
  // The kernel's refusal is drawn; then a budget it takes.
  answers["/verb/plugins/budget"] = [
    { status: 403, body: { error: "hand", reason: "this is done by hand in Taji's own window: quit Taji and open it again" } },
    { status: 200, body: { id: "taji-gex", data_budget: "25", spent_usd: "3.2" } },
  ];
  await typeInto(field, "25");
  await press(find("plugins.budget.set")!);
  await until(() => find("link.sheet.error")!.textContent!.includes("by hand"));
  reads = { plugins: [gex("25")], "plugins/index": [] };
  await press(find("plugins.budget.set")!);
  await until(() => find("plugins.budget.done") !== null);
  await answered(queryClient);
  expect(find("plugins.budget.now")!.textContent).toBe("What taji-gex may spend on data while its commands run: now $25.00, $3.20 spent.");
  expect(posts).toEqual([
    { url: "/verb/plugins/budget", body: { id: "taji-gex", data_budget: "25" } },
    { url: "/verb/plugins/budget", body: { id: "taji-gex", data_budget: "25" } },
  ]);
  await act(async () => root.unmount());
});

test("a live-opted plugin row draws the LIVE mark, a not-opted one none, and Live trading, on a plugin declaring [orders], draws the live form", async () => {
  const trend = (live: boolean | null) => ({ id: "trend", name: "Trend", version: "1.0.0", publisher: "Taji", source: "installed", enabled: true, reason: null, orders: true, live });
  const form = { plugin: "trend", publisher: "Taji", version: "1.0.0", sha256: "sha256:p", live: true, lines: ["trend may place orders"], digest: "sha256:d", refusals: [] };
  const root = await shown([trend(true), { ...trend(false), id: "calm", name: "Calm" }, { ...trend(false), id: "bars", name: "Bars", orders: false }]);
  reads["plugins/trend/live"] = form;
  expect(find("plugins.row.trend.live")!.textContent).toBe("LIVE");
  expect(find("plugins.row.calm.live")).toBeNull();
  expect(find("plugins.row.bars.live-form")).toBeNull();
  await press(find("plugins.row.trend.live-form")!);
  await until(() => document.querySelector('[data-form="live"]') !== null);
  expect(posts).toEqual([]);
  await act(async () => root.unmount());
});
