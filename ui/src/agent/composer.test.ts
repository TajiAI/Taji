import { expect, test } from "bun:test";
import { commandOf, fromDataUrl, ownSets, paneRows, quoted, refusal, slashItems, toFile, unquoted } from "./composer";
import type { Config } from "./Options";

const claude: Config = [
  { id: "mode", name: "Mode", type: "select", currentValue: "default", options: [{ value: "default", name: "Default" }, { value: "plan", name: "Plan" }] },
  { id: "model", name: "Model", category: "model", type: "select", currentValue: "opus", options: [{ value: "opus", name: "Opus" }] },
  { id: "fast", name: "Fast mode", category: "model_config", type: "boolean", currentValue: false },
];

test("`/` lists three groups in order, Window, Plugins, then the agent's commands and Taji's own where the agent lacks the name and the chat offers it, by name", () => {
  const items = slashItems([{ name: "plan", description: "The agent's plan" }, { name: "review", description: "Review", input: { hint: "focus" } }], claude);
  expect(items.map((item) => item.id)).toEqual(["window:open", "window:split", "window:layout", "window:symbol", "window:alert", "taji:clear", "taji:fast", "taji:model", "agent:plan", "agent:review"]);
  expect(items.map((item) => (item.metadata as { group: string }).group)).toEqual([...Array(5).fill("Window"), ...Array(5).fill("Agent")]);
  expect(items[9]!.metadata).toEqual({ group: "Agent", hint: "focus" });
  expect(slashItems([], []).map((item) => item.id)).toEqual(["window:open", "window:split", "window:layout", "window:symbol", "window:alert", "taji:clear"]);
});

test("two plugins' one word both list, each with its plugin's name, between the Window and Agent groups; the hint is the row's words", () => {
  const items = slashItems([{ name: "review", description: "Review" }], [], [
    { id: "screener.screen", word: "screen", plugin: "Screener", label: "Screen", hint: "a column set" },
    { id: "acme.screen", word: "screen", plugin: "Acme", label: "Screen" },
  ]);
  const plugins = items.filter((item) => item.type === "plugin");
  expect(plugins.map((item) => [item.id, item.label, item.description])).toEqual([
    ["plugin:screener.screen", "screen", "a column set · Screener"],
    ["plugin:acme.screen", "screen", "Screen · Acme"],
  ]);
  expect(items.map((item) => (item.metadata as { group: string }).group)).toEqual([...Array(5).fill("Window"), "Plugins", "Plugins", "Agent", "Agent"]);
});

test("a sent `/word arg` is a Window or Plugins command by its word; any other word, or a quote, goes to the agent", () => {
  const items = slashItems([{ name: "review", description: "Review" }], [], [
    { id: "screener.screen", word: "screen", plugin: "Screener", label: "Screen" },
    { id: "acme.screen", word: "screen", plugin: "Acme", label: "Screen" },
  ]);
  expect(commandOf("/open  chart ", items)).toEqual({ word: "open", arg: "chart" });
  expect(commandOf("/Layout My layout", items)).toEqual({ word: "layout", arg: "My layout" });
  expect(commandOf("/alert", items)).toEqual({ word: "alert", arg: "" });
  expect(commandOf("/screen perf", items)).toEqual({ plugin: "screener.screen", arg: "perf" });
  expect(commandOf("/screen perf", items, "plugin:acme.screen")).toEqual({ plugin: "acme.screen", arg: "perf" });
  expect(commandOf("/review the diff", items)).toBeNull();
  expect(commandOf("/nope", items)).toBeNull();
  expect(commandOf("open chart", items)).toBeNull();
  expect(commandOf("> /open chart\n\nwhy", items)).toBeNull();
});

test("`/open` and `/split` complete over the gallery's panes by label or kind, an installed plugin's with its name", () => {
  const icon = () => null as never;
  const all = [
    { kind: "chart", label: "Chart", Icon: icon, Body: () => null },
    { kind: "levels.map", label: "Level map", Icon: icon, Body: () => null },
  ];
  const rows = [{ id: "levels", source: "installed", enabled: true, claims: [], verbs: [], ui: { frame: "", name: "Levels", panes: [{ kind: "levels.map", label: "Level map", icon: null }], items: [], reads: [] } }] as never;
  expect(paneRows("open", "", all, rows).map((item) => [item.id, item.label, item.description])).toEqual([
    ["pane:open:chart", "Chart", ""],
    ["pane:open:levels.map", "Level map", "Levels"],
  ]);
  expect(paneRows("split", "MAP", all, rows).map((item) => [item.id, item.metadata])).toEqual([["pane:split:levels.map", { group: "Window", hint: null, command: "split", kind: "levels.map" }]]);
});

test("`/fast` flips the fast switch and `/plan` takes Plan mode's sets", () => {
  expect(ownSets("fast", claude)).toEqual([["fast", true]]);
  expect(ownSets("plan", claude)).toEqual([["mode", "plan"]]);
  expect(ownSets("fast", [])).toBeNull();
});

test("the composer says why it cannot send images over the kernel's caps; an image goes alone", () => {
  const file = (size: number) => ({ file: new File([new Uint8Array(size)], "a.png", { type: "image/png" }) });
  expect(refusal([file(10)])).toBeNull();
  expect(refusal([file(5 * 1024 * 1024 + 1)])).toBe("An image is over 5 MB, the agent's limit");
  expect(refusal([file(4e6), file(4e6), file(4e6)])).toBe("The images are over 10 MB together");
  expect(refusal([1, 2, 3, 4, 5].map(() => file(1)))).toBe("A question carries at most 4 images");
  expect(refusal([file(10)], "Antigravity takes no images")).toBe("Antigravity takes no images");
  expect(refusal([], "Antigravity takes no images")).toBeNull();
  expect(fromDataUrl("data:image/png;base64,AAAA")).toEqual([{ mimeType: "image/png", data: "AAAA" }]);
  expect(fromDataUrl("https://example.com/a.png")).toEqual([]);
});

test("quoted leaves text unchanged with no quote, and prefixes each line of a two-line quote as a markdown blockquote", () => {
  expect(quoted("What does this mean?")).toBe("What does this mean?");
  expect(quoted("What does this mean?", undefined)).toBe("What does this mean?");
  expect(quoted("What does this mean?", { text: "" })).toBe("What does this mean?");
  expect(quoted("Explain this", { text: "First line\nSecond line" })).toBe("> First line\n> Second line\n\nExplain this");
});

test("unquoted splits a sent reply back into its quote and body, and leaves other text whole", () => {
  expect(unquoted(quoted("Explain this", { text: "First line\nSecond line" }))).toEqual({ quote: "First line\nSecond line", body: "Explain this" });
  expect(unquoted("What does this mean?")).toEqual({ quote: null, body: "What does this mean?" });
  expect(unquoted("> a quote with no body")).toEqual({ quote: null, body: "> a quote with no body" });
});

test("an image off the wire is the file the composer attaches", () => {
  const file = toFile({ mimeType: "image/png", data: "AAAA" }, 0);
  expect([file.name, file.type, file.size]).toEqual(["Image 1", "image/png", 3]);
});
