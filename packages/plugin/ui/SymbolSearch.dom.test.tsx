// The search between two answers: the last rows stay, dimmed, and Enter waits for the text as typed.
import { holdWire, mountIn, press, registerDom, until } from "@taji/kit/test/dom";
import { afterEach, expect, test } from "bun:test";

registerDom("http://localhost/app/");
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;
holdWire();
const { act } = await import("react");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { default: SymbolSearch } = await import("./SymbolSearch");

const $ = <T extends Element = HTMLElement>(eid: string) => document.querySelector<T>(`[data-eid="${eid}"]`)!;
const rows = () => [...document.querySelectorAll('.search .list [role="row"] .sy')].map((one) => one.textContent);
const dim = () => document.querySelector(".search .list")?.getAttribute("aria-busy") === "true";
/** `ms` of the search's own timers, in turns, `each` run after every one. */
const pass = async (ms: number, each: () => void = () => {}) => {
  const end = performance.now() + ms;
  await until(() => (each(), performance.now() >= end));
};

async function searching() {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  const picks: string[] = [];
  await mountIn(
    <QueryClientProvider client={client}>
      <SymbolSearch chart="c1" item={null} open={{ key: "", n: 1 }} onClose={() => {}} add={[]} onPick={async (item) => (picks.push(item), { status: 200, body: {} })} />
    </QueryClientProvider>,
  );
  const answer = (text: string, symbols: string[]) =>
    act(async () => {
      const body = { provider: "p", rows: symbols.map((symbol) => ({ symbol, item: `equity:${symbol}`, name: symbol, class: "equity", provider: "p" })) };
      client.setQueryData(["read", `get/search?search=${text}&first=1`], body);
      client.setQueryData(["read", `get/search?search=${text}`], body);
      await new Promise((turn) => setTimeout(turn, 0));
    });
  const type = (text: string) =>
    act(async () => {
      const input = $<HTMLInputElement>("search.input");
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, text);
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
  return { client, picks, answer, type };
}

afterEach(() => localStorage.clear());

test("typing on keeps the last rows, dimmed, until the new text's answer: the list is never empty between them", async () => {
  const { answer, type } = await searching();
  await answer("NV", ["NVDA", "NVO"]);
  await type("NV");
  await until(() => rows().length === 2 && !dim());
  await type("NVD");
  const counts = new Set<number>();
  await pass(300, () => counts.add(rows().length));
  expect([...counts]).toEqual([2]);
  expect(dim()).toBe(true);
  await answer("NVD", ["NVD", "NVDX", "NVDA"]);
  await until(() => rows().length === 3);
  expect(dim()).toBe(false);
});

test("Enter over the last rows, one of them lit or its text typed whole, takes none: it waits for the typed text's answer", async () => {
  const { picks, answer, type } = await searching();
  await answer("NV", ["NVD", "NVO"]);
  await type("NV");
  await until(() => rows().length === 2 && !dim());
  await type("NVD");
  await pass(200);
  await press($("search.input"), "ArrowDown");
  await press($("search.input"), "ArrowDown");
  await act(async () => {
    // Enter's implicit submit, which happy-dom does not synthesize, unless the combobox took the key.
    const enter = new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true });
    if ($("search.input").dispatchEvent(enter)) $("search.input").closest("form")!.requestSubmit();
  });
  await pass(50);
  expect(picks).toEqual([]);
  await answer("NVD", ["NVDA", "NVDX"]);
  await until(() => picks.length > 0);
  expect(picks).toEqual(["equity:NVDA"]);
});

test("a text nothing matches drops the last rows once answered, and an emptied field holds none of them", async () => {
  const { answer, type } = await searching();
  await answer("NV", ["NVDA"]);
  await type("NV");
  await until(() => rows().length === 1 && !dim());
  await answer("NVQQ", []);
  await type("NVQQ");
  await until(() => rows().length === 0);
  expect(document.querySelector(".search .empty")?.textContent).toBe("No symbols match your criteria");
  await answer("T", ["T"]);
  await type("T");
  await until(() => rows().length === 1 && !dim());
  await type("");
  await pass(200);
  await type("Z");
  await pass(200);
  expect(rows()).toEqual([]);
});
