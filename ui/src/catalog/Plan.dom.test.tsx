// The requirements sheet's posts and reads: opening it plans the playbook's desk with `dry`, its rows and count are the
// kernel's plan as served, Build desk posts the same ask without `dry`, and a refusal is the kernel's sentence. Over a live
// desk it reads the desk's recipe and plans that, each row with its providers, and lists the desk's accounts.
import { afterAll, beforeAll, beforeEach, expect, test } from "bun:test";
import type { components } from "@taji/wire";
import { mockModule } from "@taji/kit/test/mockModule";
import { mountIn, press, registerDom, until } from "@taji/kit/test/dom";
import type { LinkNode } from "@taji/plugin";
import served from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";
import linkedNode from "../../../engine/crates/taji/tests/fixtures/wire/link-linked.json";

registerDom();
const opened: string[] = [];
await mockModule(Bun.resolveSync("../link/Sheet", import.meta.dir), () => ({ openLink: (form: string) => void opened.push(form) }));
const { createElement } = await import("react");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { default: Plan } = await import("./Plan");

type Item = components["schemas"]["RecipeItem"];
const item = (path: string, id: string, title: string, state: Item["state"], sentence: string): Item => ({ path, kind: "pane", id, title, state, needs: [], sentence });
/** Served out of any order a sort would give: not by state, title or path. */
const ITEMS: Item[] = [
  item("layouts[0].pane[0]", "chart", "Chart", "ready", "Ready: bars from Yahoo Finance"),
  item("layouts[0].pane[1]", "chain", "Option chain", "no_data", "Needs option chains on equities: link Alpaca or TradeStation"),
  item("layouts[0].pane[2]", "acme.flow", "acme.flow", "not_built", "Not built: no pane acme.flow"),
  item("layouts[0].pane[3]", "watchlist", "Watchlist", "ready", "Ready: quotes from Yahoo Finance"),
  item("layouts[0].pane[4]", "ladder", "Ladder", "no_data", "Needs order book on equities: link Schwab"),
  item("layouts[0].pane[5]", "calendar", "Calendar", "ready", "Ready: earnings from Yahoo Finance"),
];
const PLAN: components["schemas"]["DeskFounded"] = { desk: null, path: null, recipe: null, items: ITEMS, text: null };

const RECIPE = { recipe: { name: "My Desk", layouts: [] }, left_out: [] };
const need = (product: string, asks: string[], would: string[], fresh: "realtime" | "close" | null = null, back: string | null = null) => ({
  need: { product, span: "history", fresh, back },
  class: "equity",
  asks,
  would,
});
const DESK_ITEMS: Item[] = [
  { ...item("layouts[0].pane[0]", "chart", "Chart", "ready", "Ready: bars from Databento"), needs: [need("bars", ["databento"], [], "realtime", "10y")] },
  { ...item("layouts[0].pane[1]", "taji.table", "Flow", "no_data", "Needs option flow on equities: link Unusual Whales"), needs: [need("option_flow", [], ["unusual-whales"])] },
];

const posts: unknown[] = [];
const reads: string[] = [];
/** The build's answer; the dry run always plans. */
let built: { status: number; body: unknown } = { status: 200, body: { ...PLAN, desk: "d2" } };
const real = globalThis.fetch;
beforeAll(() => {
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    if (url === "/read/desk/d1/recipe") {
      reads.push(url);
      return Response.json(RECIPE);
    }
    if (url !== "/verb/desks/new") return Response.json({ error: "not_found" }, { status: 404 });
    const body = JSON.parse(String(init?.body));
    posts.push(body);
    if (body.recipe) return Response.json({ ...PLAN, items: DESK_ITEMS });
    return body.dry ? Response.json(PLAN) : Response.json(built.body, { status: built.status });
  }) as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = real;
});
beforeEach(() => {
  queryClient.clear();
  queryClient.setQueryData(["read", "link"], linkedNode);
  queryClient.setQueryData(["read", "link/forms"], served);
  posts.length = 0;
  reads.length = 0;
  opened.length = 0;
  built = { status: 200, body: { ...PLAN, desk: "d2" } };
});

const eid = (id: string) => document.querySelector<HTMLElement>(`[data-eid="${id}"]`);
const mount = (element: React.ReactElement) => mountIn(createElement(QueryClientProvider, { client: queryClient }, element));
async function open(onBuilt = () => {}) {
  await mount(<Plan of={{ playbook: { id: "earnings-season" } }} title="Earnings season" onClose={() => {}} onBuilt={onBuilt} />);
  await until(() => document.querySelector('[data-eid^="plan.row."]') !== null);
}
async function openDesk() {
  await mount(<Plan of={{ desk: "d1" }} title="My Desk" onClose={() => {}} />);
  await until(() => document.querySelector('[data-eid^="plan.row."]') !== null);
}

test("opening plans the playbook's desk with dry, under its title", async () => {
  await open();
  expect(posts).toEqual([{ name: "Earnings season", playbook: { id: "earnings-season" }, dry: true }]);
  expect((eid("plan.name") as HTMLInputElement).value).toBe("Earnings season");
});

test("the rows are the items in the order served, each with its state's word and the kernel's sentence", async () => {
  await open();
  const rows = [...document.querySelectorAll<HTMLTableRowElement>('[data-eid^="plan.row."]')];
  expect(rows.map((row) => row.dataset.eid!.slice("plan.row.".length))).toEqual(ITEMS.map((one) => one.path));
  expect([...rows[1]!.cells].map((cell) => cell.textContent)).toEqual(["Option chain", "Needs data", "Needs option chains on equities: link Alpaca or TradeStation"]);
  expect(rows[2]!.cells[1]!.textContent).toBe("Not built");
});

test("the count line counts each state, a state none is in left out", async () => {
  await open();
  expect(eid("plan.count")!.textContent).toBe("3 ready · 2 need data · 1 not built");
  const { countLine } = await import("./Plan");
  expect(countLine(ITEMS.filter((one) => one.state !== "not_built").slice(0, 2))).toBe("1 ready · 1 needs data");
});

test("Build desk posts the name and the playbook without dry, and a 200 hands the sheet back", async () => {
  let done = 0;
  await open(() => done++);
  await press(eid("plan.build")!);
  await until(() => done === 1);
  expect(posts[1]).toEqual({ name: "Earnings season", playbook: { id: "earnings-season" } });
});

test("a refused build shows the kernel's sentence in the sheet and keeps it open", async () => {
  let done = 0;
  built = { status: 400, body: { error: "bad_ask", reason: "type a name for the desk" } };
  await open(() => done++);
  await press(eid("plan.build")!);
  await until(() => eid("plan.said")!.textContent !== "");
  expect(eid("plan.said")!.textContent).toBe("Type a name for the desk");
  expect(done).toBe(0);
});

test("over a desk it reads the desk's recipe, then plans that recipe dry under its title, with no name and no build", async () => {
  await openDesk();
  expect(reads).toEqual(["/read/desk/d1/recipe"]);
  expect(posts).toEqual([{ name: "My Desk", recipe: RECIPE.recipe, dry: true }]);
  expect(eid("plan.dialog")!.textContent).toContain("What My Desk reads");
  expect(eid("plan.name")).toBeNull();
  expect(eid("plan.build")).toBeNull();
  expect(eid("plan.count")!.textContent).toBe("1 ready · 1 needs data");
});

test("a desk's ready row says only how its reads are kept, a gap the kernel's sentence; a gap some provider would fill offers the picker", async () => {
  await openDesk();
  const [chart, flow] = [...document.querySelectorAll<HTMLTableRowElement>('[data-eid^="plan.row."]')];
  expect([...chart!.cells].map((cell) => cell.textContent)).toEqual(["Chart", "Ready", "Databento", "as it happens, 10y back"]);
  expect(flow!.cells[3]!.textContent).toBe("Needs option flow on equities: link Unusual Whales");
  expect(flow!.cells[2]!.querySelector('[data-eid="pane.needs.link"]')).not.toBeNull();
});

test("a desk's accounts sit under the table, each its state; an unbound one's Connect opens its brokerage's link sheet", async () => {
  await openDesk();
  expect([...eid("plan.accounts")!.querySelectorAll<HTMLElement>("[data-state]")].map((row) => [row.dataset.eid, row.dataset.state])).toEqual([
    ["plan.account.taji_sim", "bound"],
    ["plan.account.alpaca_paper_0000", "unbound"],
  ]);
  expect(eid("plan.account.taji_sim.connect")).toBeNull();
  await press(eid("plan.account.alpaca_paper_0000.connect")!);
  expect(opened).toEqual(["alpaca-paper"]);
});

test("a desk's plan is asked again when the link node moves", async () => {
  await openDesk();
  const node = linkedNode as LinkNode;
  const { act } = await import("react");
  await act(async () => queryClient.setQueryData(["read", "link"], { ...node, accounts: node.accounts.map((row) => ({ ...row, state: "bound", bound: true })) }));
  await until(() => posts.length === 2);
  expect(reads).toEqual(["/read/desk/d1/recipe", "/read/desk/d1/recipe"]);
  expect(eid("plan.account.alpaca_paper_0000.connect")).toBeNull();
});
