import { expect, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";

registerDom();
globalThis.fetch = (() => new Promise<Response>(() => {})) as unknown as typeof fetch;

const { act, createElement } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { Toolbar } = await import("@base-ui/react/toolbar");
const { Toast } = await import("@base-ui/react/toast");
const { Left } = await import("./Bar");
const { askSearch, closeSearch } = await import("./toolbar");

test("the top bar's symbol and a head's interval name their act and what they show (WCAG 2.5.3)", async () => {
  const { default: Head } = await import("./Head");
  const client = new QueryClient();
  client.setQueryData(["read", "desk/d/chart/1/view"], { symbol: "equity:AAPL", timeframe: "5m" });
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  const pane = { deskId: "d", chart: "desk/d/chart/1", place: "d/1", paneId: 1, active: true, maximized: false, onMaximize: null, linked: false };
  await act(async () =>
    root.render(
      createElement(
        QueryClientProvider,
        { client },
        createElement(Toast.Provider, null, createElement(Toolbar.Root, null, createElement(Left, { deskId: "d", chart: "desk/d/chart/1", enabled: true, link: undefined, linkRefused: null, onView: () => {} })), createElement(Head, pane)),
      ),
    ),
  );
  const button = document.querySelector('[data-eid="toolbar.symbol"]')!;
  expect([button.getAttribute("aria-label"), button.textContent]).toEqual(["Change symbol, AAPL", "AAPL"]);
  const interval = document.querySelector('[data-eid="w.1.interval"]')!;
  expect([interval.getAttribute("aria-label"), interval.textContent]).toEqual(["Change interval, 5m", "5m"]);
  await act(async () => root.unmount());
});

test("ADJ and the clock name their act and hold the words they show (WCAG 2.5.3)", async () => {
  const { default: BottomBar } = await import("./BottomBar");
  const client = new QueryClient();
  client.setQueryData(["read", "desk/d/chart/view"], { symbol: "equity:AAPL", timeframe: "5m", instrument: { class: "equity", facts: {} } });
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(createElement(QueryClientProvider, { client }, createElement(BottomBar, { chart: "desk/d/chart", pane: () => null, active: true, maximized: false, onMaximize: null }))));
  const adj = document.querySelector('[data-eid="bottom.adj"]')!;
  expect([adj.getAttribute("aria-label"), adj.textContent]).toEqual(["Adjust data for dividends, ADJ", "ADJ"]);
  const clock = document.querySelector('[data-eid="bottom.zone"]')!;
  expect(clock.getAttribute("aria-label")).toBe(`Timezone, ${clock.textContent}`);
  const session = document.querySelector('[data-eid="bottom.session"]');
  expect(session && [session.getAttribute("aria-label"), session.textContent]).toEqual(["Regular trading hours, RTH", "RTH"]);
  await act(async () => root.unmount());
});

test("typed on the chart, AAPL opens the search holding AAPL: the key that opens it is its first character, not selected for the next to replace", async () => {
  const client = new QueryClient();
  client.setQueryData(["read", "desk/d/chart/1/view"], { symbol: "equity:SPY", timeframe: "5m" });
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root.render(
      createElement(
        QueryClientProvider,
        { client },
        createElement(Toast.Provider, null, createElement(Toolbar.Root, null, createElement(Left, { deskId: "d", chart: "desk/d/chart/1", enabled: true, link: undefined, linkRefused: null, onView: () => {} }))),
      ),
    ),
  );
  // The chart's keydown asks with the first letter; each next one lands in the field, replacing its selection as a browser's typing does.
  // Through the prototype's setter: `setRangeText` sets `value` through React's tracker, so React would see no change and the next render would undo it.
  await act(async () => askSearch("A"));
  const field = document.querySelector<HTMLInputElement>('[data-eid="search.input"]')!;
  const setValue = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
  for (const key of "APL")
    await act(async () => {
      setValue.call(field, field.value.slice(0, field.selectionStart ?? 0) + key + field.value.slice(field.selectionEnd ?? 0));
      field.dispatchEvent(new InputEvent("input", { data: key, inputType: "insertText", bubbles: true }));
    });
  expect(field.value).toBe("AAPL");
  await act(async () => closeSearch());
  await act(async () => root.unmount());
});

test("the bottom bar measures its width when its content or width changes, not on every render", async () => {
  const { default: BottomBar } = await import("./BottomBar");
  const client = new QueryClient();
  client.setQueryData(["read", "desk/d/chart/view"], { symbol: "equity:AAPL", timeframe: "5m", instrument: { class: "equity", facts: {} } });
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  const draw = () => act(async () => root.render(createElement(QueryClientProvider, { client }, createElement(BottomBar, { chart: "desk/d/chart", pane: () => null, active: true, maximized: false, onMaximize: null }))));
  await draw();
  const bar = document.querySelector('[data-eid="bottom"]')!;
  const reads = { n: 0 };
  for (const prop of ["clientWidth", "scrollWidth"]) {
    let owner: object = bar;
    while (!Object.getOwnPropertyDescriptor(owner, prop)) owner = Object.getPrototypeOf(owner);
    const at = Object.getOwnPropertyDescriptor(owner, prop)!;
    Object.defineProperty(bar, prop, { configurable: true, get: () => (reads.n++, at.get!.call(bar)) });
  }
  for (let n = 0; n < 5; n++) await draw();
  expect(reads.n).toBe(0);
  await act(async () => root.unmount());
});
