import { expect, test } from "bun:test";
import { createElement } from "react";
import { formOf, pageOf, pages, panes, register, run, setInstalled, type Commands, type Plugin } from "./plugin";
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

test("a form is found by its word and a taken word is refused", () => {
  const Body = () => null;
  register([{ id: "fm-a", forms: [{ word: "fm-chart", Body }] }]);
  expect(formOf("fm-chart")?.Body).toBe(Body);
  expect(formOf("fm-none")).toBeUndefined();
  expect(() => register([{ id: "fm-b", forms: [{ word: "fm-chart", Body }] }])).toThrow("plugin form `fm-chart`: taken");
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

test("pageOf answers a view page, never a pane's opener, and a taken page id is refused in either form", () => {
  const Body = () => null;
  const Icon = () => createElement("i");
  register([{ id: "pg-a", pages: [{ id: "pg_view", label: "View", order: 1, Body }, { id: "pg_open", label: "Open", order: 2, pane: "pg-a.page" }], panes: [{ kind: "pg-a.page", label: "Page", Icon, Body }] }]);
  expect(pageOf("pg_view")?.id).toBe("pg_view");
  expect(pageOf("pg_open")).toBeUndefined();
  expect(pages().map((one) => one.id)).toEqual(expect.arrayContaining(["pg_view", "pg_open"]));
  expect(() => register([{ id: "pg-b", pages: [{ id: "pg_open", label: "Again", order: 3, Body }] }])).toThrow("plugin page `pg_open`: the view is taken");
  expect(() => register([{ id: "pg-c", pages: [{ id: "pg_view", label: "Again", order: 3, pane: "pg-c.page" }] }])).toThrow("plugin page `pg_view`: the view is taken");
});
