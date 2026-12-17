import { expect, test } from "bun:test";
import { createElement } from "react";
import { pages, panes, register, run, setInstalled, type Commands, type Plugin } from "./plugin";
import { Refused } from "./state/wire";

test("run finds only a plugin's own commands, never a name every object inherits", async () => {
  register([{ id: "plugin-test", commands: { "watchlist.openNotes@1": (symbol: string | null) => void symbol } }]);
  await run("watchlist.openNotes@1", "AAPL");
  for (const id of ["constructor", "toString", "__proto__"]) {
    const error = await run(id as keyof Commands, ...([7] as never)).then(
      () => null,
      (e: unknown) => e,
    );
    expect(error).toBeInstanceOf(Refused);
    expect(((error as Refused).body as { error: string }).error).toBe("no_command");
  }
});

test("a taken item id in the same slot is refused", () => {
  const item = { slot: "chart.menu@1" as const, id: "it-a.row", order: 1, label: "Row", run: () => {} };
  const cmd = { slot: "composer.command@1" as const, id: "it-a.go", order: 1, label: "Go", hint: "arg", run: () => {} };
  register([{ id: "it-a", items: [item, cmd] }]);
  expect(() => register([{ id: "it-b", items: [item] }])).toThrow("plugin item `chart.menu@1/it-a.row`: taken");
  expect(() => register([{ id: "it-b", items: [cmd] }])).toThrow("plugin item `composer.command@1/it-a.go`: taken");
});

test("setInstalled leaves out a plugin whose id or word a compiled-in or an earlier installed one holds, never throws, and lists the rest after every compiled-in one", () => {
  const Body = () => null;
  const Icon = () => createElement("i");
  register([{ id: "in-built", panes: [{ kind: "in-built.grid", label: "Grid", Icon, Body }], commands: { "chart.downloadData@1": () => {} } }]);
  const installed: Plugin[] = [
    { id: "in-b", panes: [{ kind: "in-b.two", label: "Two", Icon, Body }] },
    { id: "in-built", panes: [{ kind: "in-x.grid", label: "Grid", Icon, Body }] },
    { id: "in-c", panes: [{ kind: "in-built.grid", label: "Grid", Icon, Body }] },
    { id: "in-d", panes: [{ kind: "in-b.two", label: "Two", Icon, Body }] },
    { id: "in-f", commands: { "chart.downloadData@1": () => {} } },
    { id: "in-b", panes: [{ kind: "in-b.pane", label: "Pane", Icon, Body }] },
    { id: "in-a", panes: [{ kind: "in-a.pane", label: "Pane", Icon, Body }] },
  ];
  let left: Record<string, string> = {};
  expect(() => (left = setInstalled(installed))).not.toThrow();
  expect(left).toEqual({
    "in-b": "plugin `in-b` is taken",
    "in-built": "plugin `in-built` is taken",
    "in-c": "in-c's pane `in-built.grid` is taken",
    "in-d": "in-d's pane `in-b.two` is taken",
    "in-f": "in-f's command `chart.downloadData@1` is taken",
  });
  expect(panes().map((one) => one.kind).filter((kind) => kind.startsWith("in-"))).toEqual(["in-built.grid", "in-b.two", "in-a.pane"]);
  setInstalled([]);
  expect(panes().map((one) => one.kind).filter((kind) => kind.startsWith("in-"))).toEqual(["in-built.grid"]);
});

test("setInstalled leaves out a plugin whose page a shell view or an earlier page holds", () => {
  const page = (plugin: string, id: string): Plugin => ({ id: plugin, pages: [{ id, label: id, order: 1000, pane: `${plugin}.pane` }] });
  const left = setInstalled([page("ip-a", "ip_a"), page("ip-b", "desk"), page("ip-d", "ip_a")]);
  expect(left).toEqual({ "ip-b": "ip-b's page `desk` is taken", "ip-d": "ip-d's page `ip_a` is taken" });
  expect(pages().map((one) => one.id)).toEqual(["ip_a"]);
  setInstalled([]);
});
