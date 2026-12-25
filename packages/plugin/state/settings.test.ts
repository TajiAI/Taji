import { afterAll, beforeAll, expect, spyOn, test } from "bun:test";
import { hold, keep, keepPane, keepPaneOwn, loadSettings, paneKey, paneSetting, setting } from "./settings";
import { keysOf } from "@taji/kit/shell/keymap";
import { turn, until } from "@taji/kit/test/until";
import { heard } from "./store";

// A kernel behind `fetch`: `served` is what `ui/settings` reads, `held` may hold a read, a post may never answer or be
// refused.
let served: Record<string, unknown> = { "taji.trading": { one_click: false, sound: true } };
let held: Promise<void> | null = null;
let stuck = false;
let refused = false;
const posts: unknown[] = [];
// `ui/settings` reads begun, and answered with their body taken: a read has landed once its body is parsed and the turn after it has run.
let begun = 0;
let parsed = 0;
const real = globalThis.fetch;
const fake = (async (input: RequestInfo | URL, init?: RequestInit) => {
  const path = String(input);
  if (path === "/read/ui/settings") {
    const answer = { ...served };
    begun += 1;
    if (held) await held;
    const body = Response.json(answer);
    const parse = body.json.bind(body);
    body.json = async () => {
      const value = await parse();
      parsed += 1;
      return value;
    };
    return body;
  }
  if (path === "/verb/ui/settings/set") {
    posts.push(JSON.parse(String(init?.body)));
    if (refused) return Response.json({ error: "too_large", reason: "the settings are 4 MiB at most" }, { status: 413 });
    return stuck ? new Promise<Response>(() => {}) : Response.json({ key: "x" });
  }
  return new Response("{}", { status: 404 });
}) as typeof fetch;
beforeAll(() => void (globalThis.fetch = fake));
// The settings' frame listener is the module's, so it would outlive this file and reread under the next one's fetch.
let unload = () => {};
afterAll(() => {
  globalThis.fetch = real;
  unload();
});
/** A read of `ui/settings` landed: its body parsed, then a turn for the continuation that applies it. */
const landed = async (count: number) => {
  await until(() => parsed >= count);
  await turn();
};
const frame = async (event = "changed") => {
  const next = begun + 1;
  heard(event, { path: "ui/settings" });
  await until(() => begun >= next);
  await landed(next);
};

test("settings load from the kernel, read synchronously, and keep posts ui/settings/set", async () => {
  unload = await loadSettings();
  expect(setting("taji.trading", {})).toEqual({ one_click: false, sound: true });
  expect(setting("taji.strip", true)).toBe(true);
  keep("taji.strip", false);
  expect(setting("taji.strip", true)).toBe(false);
  keep("taji.trading", null);
  expect(setting("taji.trading", "none")).toBe("none");
  expect(posts).toEqual([
    { key: "taji.strip", value: false },
    { key: "taji.trading", value: null },
  ]);
});

test("a framed change is read again, and a stuck post never silences it", async () => {
  stuck = true;
  keep("taji.strip", false);
  served = { "taji.strip": false, "taji.dom": { zero: false } };
  await frame();
  expect(setting<unknown>("taji.dom", null)).toEqual({ zero: false });
  served = { "taji.strip": false };
  await frame("lagged");
  expect(setting<unknown>("taji.dom", null)).toBe(null);
  stuck = false;
});

test("a read begun before a keep is dropped, so it cannot undo the keep", async () => {
  let release = () => {};
  held = new Promise((done) => (release = done));
  served = {};
  const next = begun + 1;
  heard("changed", { path: "ui/settings" });
  await until(() => begun >= next);
  keep("taji.strip", true);
  held = null;
  release();
  await landed(next);
  expect(setting<unknown>("taji.strip", null)).toBe(true);
});

test("hold keeps the map at once and posts nothing; keep posts once", async () => {
  const before = posts.length;
  hold("taji.held", 1);
  expect(setting("taji.held", 0)).toBe(1);
  keep("taji.kept", 2);
  await until(() => posts.length > before);
  expect(setting("taji.kept", 0)).toBe(2);
  expect(posts.slice(before)).toEqual([{ key: "taji.kept", value: 2 }]);
});

test("a refused keep puts back what the window held before, and says so", async () => {
  const said = spyOn(console, "error").mockImplementation(() => {});
  hold("taji.trading", { one_click: true });
  hold("taji.gone", 1);
  refused = true;
  keep("taji.trading", { one_click: false });
  keep("taji.gone", null);
  expect(setting("taji.trading", {})).toEqual({ one_click: false });
  await until(() => said.mock.calls.length === 2);
  refused = false;
  expect(setting("taji.trading", {})).toEqual({ one_click: true });
  expect(setting("taji.gone", 0)).toBe(1);
  expect(said.mock.calls.map((call) => call[0])).toEqual([
    "settings: taji.trading was not kept (413): the settings are 4 MiB at most",
    "settings: taji.gone was not kept (413): the settings are 4 MiB at most",
  ]);
  said.mockRestore();
});

test("paneSetting reads <key>.<desk>.<pane>, else <key>, else fallback; keepPane writes both", async () => {
  const before = posts.length;
  hold("taji.book.tab", "orders");
  hold("taji.book.tab.d1.2", "history");
  expect(paneSetting("taji.book.tab", "d1/2", "positions")).toBe("history");
  expect(paneSetting("taji.book.tab", "d1/9", "positions")).toBe("orders");
  expect(paneSetting("taji.other", "d1/9", "fallback")).toBe("fallback");

  keepPane("taji.book.tab", "d1/3", "trades");
  await until(() => posts.length === before + 2);
  expect(paneSetting("taji.book.tab", "d1/3", "positions")).toBe("trades");
  expect(paneSetting("taji.book.tab", "d1/9", "positions")).toBe("trades");
  expect(paneSetting("taji.book.tab", "d1/2", "positions")).toBe("history");
  expect(posts.slice(before)).toEqual([
    { key: "taji.book.tab.d1.3", value: "trades" },
    { key: "taji.book.tab", value: "trades" },
  ]);

  const ownBefore = posts.length;
  expect(paneKey("taji.book.tab", "d1/4")).toBe("taji.book.tab.d1.4");
  keepPaneOwn("taji.book.tab", "d1/4", "positions");
  keepPaneOwn("taji.book.tab", "d1/4", "orders");
  keepPaneOwn("taji.book.tab", "", "orders");
  // The marker's post comes after any the three calls above would add.
  keep("taji.marker", 1);
  await until(() => posts.length > ownBefore + 1);
  expect(posts.slice(ownBefore)).toEqual([
    { key: "taji.book.tab.d1.4", value: "positions" },
    { key: "taji.marker", value: 1 },
  ]);
});

test("hold of taji.keys moves the live keymap, and null restores the default", () => {
  hold("taji.keys", { prompt: "⌘ ⇧ J" });
  expect(keysOf("prompt")).toBe("⌘ ⇧ J");
  hold("taji.keys", null);
  expect(keysOf("prompt")).toBe("⌘ K");
});
