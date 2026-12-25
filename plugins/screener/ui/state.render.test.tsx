import { afterEach, expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { registerDom } from "@taji/kit/test/dom";
import { install } from "@taji/plugin/test";
import { screenWords } from "@taji/kit/screener/rows";
import { READ } from "./query";

registerDom();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { default: Screener } = await import("./Screener");

const mover = (symbol: string, last: string) => ({ rank: 1, symbol, item: `equity:${symbol}`, name: null, last, change: "1", change_pct: "1", volume: null });

const posts: { key: string; value: unknown }[] = [];
const realFetch = globalThis.fetch;
globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
  if (String(input).endsWith("/verb/ui/settings/set")) {
    posts.push(JSON.parse(String(init?.body)));
    return Response.json({ key: "x" });
  }
  return realFetch(input, init);
}) as typeof fetch;

afterEach(() => {
  posts.length = 0;
});

const mount = async (client: QueryClient, place: string) => {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <Screener chart={null} place={place} />
      </QueryClientProvider>,
    ),
  );
  const tabs = () => [...host.querySelectorAll<HTMLElement>('[role="group"][aria-label="Column sets"] .scr-tab')];
  const pressed = () => host.querySelector('[role="group"][aria-label="Column sets"] .scr-tab[aria-pressed="true"]')?.textContent;
  return {
    host,
    tabs,
    pressed,
    unmount: async () => {
      await act(async () => root.unmount());
      host.remove();
    },
  };
};

test("the head names the provider that ran the screen", async () => {
  install();
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", READ + screenWords([], { field: "chg", dir: "desc" })], { rows: [mover("AAA", "10")], provider: "ranker" });
  const one = await mount(client, "d1/40");
  expect(one.host.querySelector('[data-eid="screener.source"]')?.textContent).toBe("ranker");
  await one.unmount();
});

test("two places keep separate state across remounts, a new place opens on the last pick, and ill-shaped settings fall back", async () => {
  install();
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", READ], { rows: [mover("AAA", "10"), mover("BBB", "20")] });

  // First mount on d1/1 keeps its own key (not the kind's last pick).
  const one = await mount(client, "d1/1");
  expect(posts.map((p) => p.key)).toEqual(["taji.screener.d1.1"]);
  posts.length = 0;

  const pickedSet1 = one.tabs()[2]!.textContent!;
  await act(async () => one.tabs()[2]!.click());
  expect(posts.some((p) => p.key === "taji.screener.d1.1")).toBe(true);
  expect(posts.some((p) => p.key === "taji.screener")).toBe(true);
  await one.unmount();

  // New place opens on the last pick and keeps its own key.
  posts.length = 0;
  const two = await mount(client, "d1/2");
  expect(posts.map((p) => p.key)).toEqual(["taji.screener.d1.2"]);
  expect(two.tabs()[2]!.getAttribute("aria-pressed")).toBe("true");
  const pickedSet2 = two.tabs()[1]!.textContent!;
  await act(async () => two.tabs()[1]!.click());
  expect(pickedSet2).not.toBe(pickedSet1);
  await two.unmount();

  // Remount place 1: already has its own key, writes nothing on mount, still has pickedSet1.
  posts.length = 0;
  const oneAgain = await mount(client, "d1/1");
  expect(posts).toEqual([]);
  expect(oneAgain.pressed()).toBe(pickedSet1);
  await oneAgain.unmount();

  // Ill-shaped setting falls back to defaults.
  const { keepPane } = await import("@taji/plugin");
  keepPane("taji.screener", "d1/3", { set: "NO_SUCH_SET", sort: { field: "bad", dir: "desc" }, filters: [], settings: {} });
  posts.length = 0;
  const bad = await mount(client, "d1/3");
  expect(bad.pressed()).toBe("Custom");
  expect(posts).toEqual([]);
  await bad.unmount();
});

test("B4: picking another column set then returning to the original keeps the original", async () => {
  install();
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", READ], { rows: [mover("AAA", "10")] });

  const one = await mount(client, "d1/10");
  const original = one.tabs()[0]!.textContent!;
  const other = one.tabs()[2]!.textContent!;
  posts.length = 0;

  await act(async () => one.tabs()[2]!.click());
  expect((posts.at(-1)?.value as { set?: string })?.set).toBe(other);
  await act(async () => one.tabs()[0]!.click());
  expect((posts.at(-1)?.value as { set?: string })?.set).toBe(original);
  await one.unmount();

  const remounted = await mount(client, "d1/10");
  expect(remounted.pressed()).toBe(original);
  await remounted.unmount();
});

test("B5a: an unpicked screener pane keeps what it opened on across remounts even after another pane picks", async () => {
  install();
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", READ], { rows: [mover("AAA", "10")] });
  const { keep } = await import("@taji/plugin");
  keep("taji.screener", null);

  const a = await mount(client, "d1/20");
  const b = await mount(client, "d1/21");
  const defaultSet = b.pressed();
  expect(defaultSet).toBe("Custom");

  await act(async () => a.tabs()[2]!.click());
  await b.unmount();
  const bAgain = await mount(client, "d1/21");
  expect(bAgain.pressed()).toBe(defaultSet);
  await a.unmount();
  await bAgain.unmount();
});

test("/screen sets the column set for both a newly mounted and an already mounted screener pane", async () => {
  install();
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", READ], { rows: [mover("AAA", "10")] });
  const { writeScreenerSet } = await import("./Screener");

  // Written before mount: newly mounted pane opens on the chosen set.
  writeScreenerSet("d1/30", "Overview");
  const fresh = await mount(client, "d1/30");
  expect(fresh.pressed()).toBe("Overview");

  // Written while already mounted: updates live without remounting.
  await act(async () => writeScreenerSet("d1/30", "Technicals"));
  expect(fresh.pressed()).toBe("Technicals");
  await fresh.unmount();
});
