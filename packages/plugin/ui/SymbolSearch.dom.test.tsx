// The search between two answers: the last rows stay, dimmed, and Enter waits for the text as typed.
import { holdWire, mountIn, press, registerDom } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, jest, test } from "bun:test";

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
beforeEach(() => void jest.useFakeTimers());
// The window's next frame (`state/frame.ts`) is one timer: left on the fake clock, no frame runs in the next test.
afterEach(async () => {
  await act(async () => void jest.runOnlyPendingTimers());
  jest.useRealTimers();
});
/** `ms` of the search's own timers. */
const pass = (ms: number) => act(async () => void jest.advanceTimersByTime(ms));
/** The wait after a keystroke before its text is asked. */
const PAUSE = 150;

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
      // React Query tells its observers on a timer.
      jest.advanceTimersByTime(0);
    });
  const type = (text: string) =>
    act(async () => {
      const input = $<HTMLInputElement>("search.input");
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, text);
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
  return { client, picks, answer, type };
}

test("typing on keeps the last rows, dimmed, until the new text's answer: the list is never empty between them", async () => {
  const { answer, type } = await searching();
  await answer("NV", ["NVDA", "NVO"]);
  await type("NV");
  await pass(PAUSE);
  expect([rows().length, dim()]).toEqual([2, false]);
  await type("NVD");
  await pass(PAUSE - 1);
  expect([rows().length, dim()]).toEqual([2, true]);
  await pass(1);
  expect([rows().length, dim()]).toEqual([2, true]);
  await answer("NVD", ["NVD", "NVDX", "NVDA"]);
  expect([rows().length, dim()]).toEqual([3, false]);
});

test("Enter over the last rows, one of them lit or its text typed whole, takes none: it waits for the typed text's answer", async () => {
  const { picks, answer, type } = await searching();
  await answer("NV", ["NVD", "NVO"]);
  await type("NV");
  await pass(PAUSE);
  expect([rows().length, dim()]).toEqual([2, false]);
  await type("NVD");
  await pass(PAUSE);
  await press($("search.input"), "ArrowDown");
  await press($("search.input"), "ArrowDown");
  await act(async () => {
    // Enter's implicit submit, which happy-dom does not synthesize, unless the combobox took the key.
    const enter = new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true });
    if ($("search.input").dispatchEvent(enter)) $("search.input").closest("form")!.requestSubmit();
  });
  await pass(PAUSE);
  expect(picks).toEqual([]);
  await answer("NVD", ["NVDA", "NVDX"]);
  expect(picks).toEqual(["equity:NVDA"]);
});

test("a text nothing matches drops the last rows once answered, and an emptied field holds none of them", async () => {
  const { answer, type } = await searching();
  await answer("NV", ["NVDA"]);
  await type("NV");
  await pass(PAUSE);
  expect([rows().length, dim()]).toEqual([1, false]);
  await answer("NVQQ", []);
  await type("NVQQ");
  await pass(PAUSE);
  expect(rows()).toEqual([]);
  expect(document.querySelector(".search .empty")?.textContent).toBe("No symbols match your criteria");
  await answer("T", ["T"]);
  await type("T");
  await pass(PAUSE);
  expect([rows().length, dim()]).toEqual([1, false]);
  await type("");
  await pass(PAUSE);
  await type("Z");
  await pass(PAUSE);
  expect(rows()).toEqual([]);
});
