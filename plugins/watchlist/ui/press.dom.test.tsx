// The watchlist answers the press, its post still held: an added symbol, a picked list, a column. A hotlist's failed
// poll keeps its rows and says so.
import { afterEach, expect, test } from "bun:test";
import { fixture as kernel, install } from "@taji/plugin/test";
import { press, registerDom, until } from "@taji/kit/test/dom";

registerDom();
window.matchMedia = ((media: string) => ({ media, matches: false, addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;
/** Every post held until the test ends: the next act on its key waits for its answer. */
let letGo: ((response: Response) => void)[] = [];
const hold = () => new Promise<Response>((resolve) => void letGo.push(resolve));
let answer = hold;
const posted: { path: string; body: unknown }[] = [];
globalThis.fetch = (async (url: string, init?: RequestInit) => {
  // A refused act has its list read again: the kernel's holds no change.
  if (String(url).endsWith("/watchlist")) return Response.json(TWO);
  if (!String(url).includes("/watchlist/")) return new Response("{}");
  posted.push({ path: String(url).slice("/verb/".length), body: JSON.parse(String(init?.body ?? "null")) });
  return answer();
}) as unknown as typeof fetch;
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { default: Watchlist, addRow, pickList, setColumns } = await import("./Watchlist");
const { queryOf } = await import("./hotlists");

const PATH = "desk/d/watchlist";
const KEY = ["read", PATH];
type Node = { name: string; loading?: true; lists: { name: string; symbols: number }[]; columns: unknown[]; rows: { symbol: string; section?: string; last?: string | null; added?: unknown[] }[] };
const FIXTURE = kernel("wire/desk-watchlist.json") as Node;
const TWO: Node = { ...FIXTURE, lists: [{ name: "Watchlist", symbols: 4 }, { name: "Tech", symbols: 1 }, { name: "Metals", symbols: 0 }] };
const node = () => queryClient.getQueryData<Node>(KEY)!;
const refused = () => Promise.resolve(Response.json({ error: "list_full", reason: "A list holds 200 rows" }, { status: 409 }));

let root: ReturnType<typeof createRoot> | null = null;
async function mount(held: Node = TWO) {
  install();
  queryClient.setQueryData(KEY, held);
  queryClient.setQueryData(["read", "link"], {});
  root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root!.render(
      <QueryClientProvider client={queryClient}>
        <Watchlist deskId="d" chart={null} />
      </QueryClientProvider>,
    ),
  );
}
afterEach(async () => {
  await act(async () => root?.unmount());
  answer = async () => Response.json({});
  for (const go of letGo.splice(0)) go(Response.json({}));
  await until(() => true);
  await until(() => true);
  root = null;
  document.body.innerHTML = "";
  queryClient.clear();
  posted.length = 0;
  answer = hold;
});

/** `run`, then the one turn React Query hands a write to its readers on: the post is still held. */
const now = async (run: () => void) => {
  await act(async () => run());
  await until(() => true);
};
const symbols = () => [...document.querySelectorAll('[data-eid="watchlist.row"]')].map((one) => one.getAttribute("data-symbol"));
const title = () => document.querySelector('[data-eid="watchlist.lists"] .wl-title')!.textContent;
const said = () => document.querySelector(".refusal.wl-said")!.textContent;

test("an added symbol is listed at the press, no figure on it, while the post is held; a refusal takes it back", async () => {
  await mount();
  const before = symbols();
  let done: Promise<{ status: number }>;
  await now(() => void (done = addRow(PATH, "equity:NVDA")));
  expect(symbols()).toEqual([...before, "equity:NVDA"]);
  const cells = [...document.querySelectorAll('[data-symbol="equity:NVDA"] [data-col]:not([data-col="symbol"])')].map((one) => one.textContent);
  expect(cells.every((text) => text === "—" || text === "")).toBe(true);
  await until(() => posted.length === 1);
  expect(posted).toEqual([{ path: `${PATH}/add`, body: { symbol: "equity:NVDA" } }]);
  await act(async () => {
    letGo.splice(0)[0]!(await refused());
    expect((await done).status).toBe(409);
  });
  await until(() => symbols().length === before.length);
  expect(symbols()).toEqual(before);
});

test("a symbol added to another list leaves the shown one alone, one already listed is not listed twice, a section goes where asked", async () => {
  await mount();
  await now(() => void addRow(PATH, "equity:NVDA", { list: "Tech" }));
  await now(() => void addRow(PATH, "equity:AAPL"));
  expect(node().rows).toEqual(TWO.rows);
  await now(() => void addRow(PATH, "###Core", { at: 0 }));
  expect(node().rows.map((row) => row.symbol)).toEqual(["###Core", ...TWO.rows.map((row) => row.symbol)]);
  expect(document.querySelector('[data-eid="watchlist.section"]')!.textContent).toBe("Core");
});

test("a picked list shows its own name at the press and never the old list's rows; the one left comes back with its own at once", async () => {
  await mount();
  const before = symbols();
  await now(() => void pickList(PATH, "Tech"));
  expect(title()).toBe("Tech");
  expect(symbols()).toEqual([]);
  expect(document.querySelector('[data-eid="watchlist.empty"]')).toBeNull();
  expect(document.querySelector('[data-eid="watchlist.loading"]')!.textContent).toBe("Loading Tech");
  expect(node().lists.map((one) => one.name)).toEqual(["Tech", "Metals", "Watchlist"]);
  await now(() => void pickList(PATH, "Watchlist"));
  expect([title(), symbols()]).toEqual(["Watchlist", before]);
  expect(document.querySelector('[data-eid="watchlist.loading"]')).toBeNull();
});

test("a list left under other columns is not drawn from memory: its cells would stand under the wrong heads", async () => {
  await mount();
  await now(() => void pickList(PATH, "Metals"));
  await act(async () => queryClient.setQueryData(KEY, { ...node(), columns: FIXTURE.columns.slice(0, 4) }));
  await now(() => void pickList(PATH, "Watchlist"));
  expect(symbols()).toEqual([]);
});

test("a refused pick puts the list back and says why", async () => {
  await mount();
  const before = symbols();
  answer = () => Promise.resolve(Response.json({ error: "list", reason: "no list Tech" }, { status: 404 }));
  await press(document.querySelector('[data-eid="watchlist.lists"]')!);
  await until(() => document.querySelector(".wl-recent") !== null);
  await press([...document.querySelectorAll(".wl-recent")].find((one) => one.textContent === "Tech")!);
  await until(() => said() !== "");
  expect([title(), symbols()]).toEqual(["Watchlist", before]);
  expect(said()).toContain("No list Tech");
});

test("a column leaves at the press, each row's other cells staying under their own heads", async () => {
  await mount();
  const [, gap] = FIXTURE.rows[0]!.added!;
  await now(() => void setColumns(PATH, FIXTURE.columns.filter((_, i) => i !== 4) as never));
  expect(node().columns).toHaveLength(FIXTURE.columns.length - 1);
  expect(node().rows[0]!.added).toEqual([gap]);
  expect(node().rows[1]).toEqual(FIXTURE.rows[1]!);
});

test("the column menu's tick and the logo switch move with their posts still held", async () => {
  await mount();
  await press(document.querySelector('[data-eid="watchlist.more"]')!);
  await until(() => document.querySelector('[role="menuitemcheckbox"]') !== null);
  const box = (word: string) => [...document.querySelectorAll('[role="menuitemcheckbox"]')].find((one) => one.textContent === word)!;
  expect(box("Volume").getAttribute("aria-checked")).toBe("false");
  await press(box("Volume"));
  await until(() => box("Volume").getAttribute("aria-checked") === "true");
  await press(box("Logo"));
  await until(() => box("Logo").getAttribute("aria-checked") === "false");
  // The second waits its turn on the list: one post out, unanswered, and both shown.
  expect(posted).toEqual([{ path: `${PATH}/set`, body: { columns: [...FIXTURE.columns, "volume"] } }]);
});

test("a display change the kernel refuses goes back, in words", async () => {
  await mount();
  answer = refused;
  await press(document.querySelector('[data-eid="watchlist.more"]')!);
  await until(() => document.querySelector('[role="menuitemcheckbox"]') !== null);
  await press([...document.querySelectorAll('[role="menuitemcheckbox"]')].find((one) => one.textContent === "Logo")!);
  await until(() => said() !== "");
  expect(said()).toContain("A list holds 200 rows");
  expect(node()).toMatchObject({ logo: true });
});

test("a hotlist names its provider; its failed poll keeps its rows and says since when; the next good one clears it", async () => {
  await mount();
  const key = ["screener", queryOf("Percent Change Gainers", "US Exchanges")];
  queryClient.setQueryData(key, { rows: [{ symbol: "ABCD", item: "equity:ABCD", price: 4.12 }], provider: "ranker" });
  await press(document.querySelector('[data-eid="watchlist.lists"]')!);
  await until(() => document.querySelector(".wl-menu") !== null);
  await press([...document.querySelectorAll(".wl-menu [role=menuitem]")].find((one) => one.textContent!.startsWith("Open list"))!);
  await until(() => document.querySelector('[data-eid="watchlists.hotlists"]') !== null);
  await press(document.querySelector('[data-eid="watchlists.hotlists"]')!);
  await press(document.querySelector('[data-name="Percent Change Gainers"]')!);
  await until(() => symbols().length > 0);
  const rows = symbols();
  expect(document.querySelector('[data-eid="watchlist.source"]')?.textContent).toBe("ranker");
  const query = queryClient.getQueryCache().find({ queryKey: key })!;
  const stale = () => document.querySelector('[data-eid="watchlist.hot.stale"]')?.textContent ?? "";
  expect(stale()).toBe("");
  await act(async () => query.setState({ status: "error", error: new Error("The scan timed out"), fetchStatus: "idle" }));
  await until(() => true);
  expect(symbols()).toEqual(rows);
  expect(stale()).toMatch(/^Not refreshed since .+\. The scan timed out$/);
  await act(async () => queryClient.setQueryData(key, { rows: [{ symbol: "ABCD", item: "equity:ABCD", price: 4.2 }] }));
  await until(() => stale() === "");
});
