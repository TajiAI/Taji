// The phone's ⋯ sheet holds the row's own menu: the window's right-click items for the same row, and picking one posts
// what the window's does.
import { afterEach, expect, test } from "bun:test";
import { fixture as kernel, install } from "@taji/plugin/test";
import { registerDom, until } from "@taji/kit/test/dom";

registerDom();
let compact = false;
window.matchMedia = ((media: string) => ({ media, matches: compact && media.includes("max-width"), addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;
// happy-dom has no visual viewport, which the open sheet follows.
Object.defineProperty(globalThis, "visualViewport", { value: Object.assign(new EventTarget(), { height: 844, offsetTop: 0 }), configurable: true });
const posted: { path: string; body: unknown }[] = [];
globalThis.fetch = (async (url: string, init?: RequestInit) => {
  if (String(url).startsWith("/verb/")) posted.push({ path: String(url), body: JSON.parse(String(init?.body ?? "null")) });
  return new Response("{}");
}) as unknown as typeof fetch;
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { default: Watchlist } = await import("./Watchlist");

const PATH = "desk/d/watchlist";
const tick = () => new Promise((wake) => setTimeout(wake, 5));

let root: ReturnType<typeof createRoot> | null = null;
/** The kernel's watchlist as the window (`onPhone` false) or the phone draws it. */
async function mount(onPhone: boolean) {
  compact = onPhone;
  install();
  queryClient.setQueryData(["read", PATH], kernel("wire/desk-watchlist.json"));
  queryClient.setDefaultOptions({ queries: { staleTime: Infinity } });
  const host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  await act(async () =>
    root!.render(
      <QueryClientProvider client={queryClient}>
        <Watchlist deskId="d" chart={null} />
      </QueryClientProvider>,
    ),
  );
  // Past SymbolSearch's 150 ms pause, whose timer sets state: it starts at the commit above (an async act renders once
  // its callback returns), so it fires inside this act however slow the machine.
  await act(async () => void (await new Promise((wake) => setTimeout(wake, 200))));
}
async function unmount() {
  await act(async () => root?.unmount());
  root = null;
  document.body.innerHTML = "";
  queryClient.clear();
  posted.length = 0;
}
afterEach(unmount);

const AAPL = '[data-eid="watchlist.row"][data-symbol="equity:AAPL"]';
/** Each item's words (a menu row's label, without its key) and whether it is held. */
const items = (all: Iterable<Element>) =>
  [...all].map((item) => ({
    word: item.getAttribute("aria-label") ?? (item.querySelector(".lb") ?? item).textContent!.trim(),
    off: item.matches(":disabled, [data-disabled]"),
  }));
const flagPost = () => posted.filter((one) => one.path.endsWith("/flag"));
const removePost = () => posted.filter((one) => one.path.endsWith("/remove"));
const sheetItem = (word: string) =>
  [...document.querySelectorAll<HTMLButtonElement>('[data-eid="watchlist.rowsheet"] button')].find((one) => one.textContent === word)!;
const SECTION_X = '[data-eid="watchlist.section"] button[aria-label="Remove section Futures"]';

test("the ⋯ sheet holds the window's right-click items for the same row, and Set blue flag posts what the window's does", async () => {
  await mount(false);
  await act(async () => void document.querySelector(AAPL)!.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 10, clientY: 10 })));
  const menu = document.querySelectorAll('[data-eid="watchlist.row.menu"] [role^="menuitem"]');
  const words = items(menu);
  expect(words.map((one) => one.word)).toEqual([
    "Flag/Unflag AAPL",
    "Set red flag",
    "Set blue flag",
    "Set green flag",
    "Set orange flag",
    "Set purple flag",
    "Set cyan flag",
    "Set pink flag",
    "Unflag all symbols",
    "Add AAPL to watchlist",
    "Add AAPL to compare",
    "Add note for AAPL",
    "Financials…",
    "Add section",
    "Add symbol",
  ]);
  await act(async () => [...menu].find((one) => one.getAttribute("aria-label") === "Set blue flag")!.dispatchEvent(new MouseEvent("click", { bubbles: true })));
  const windowPost = flagPost();
  expect(windowPost).toEqual([{ path: `/verb/${PATH}/flag`, body: { symbol: "equity:AAPL", flag: "blue" } }]);
  await unmount();

  await mount(true);
  expect(document.querySelector(".wl-cols")).toBeNull();
  const row = document.querySelector(AAPL)!;
  expect(row.querySelector(".wl-l1")!.textContent).toContain("231.50");
  expect(row.querySelector(".wl-l2 .wl-v.up")!.textContent).toBe("1.10%");
  const more = row.querySelector<HTMLButtonElement>('[data-eid="watchlist.row.more"]')!;
  expect(more.getAttribute("aria-label")).toBe("More for AAPL");
  await act(async () => more.click());
  const sheet = document.querySelectorAll<HTMLButtonElement>('[data-eid="watchlist.rowsheet"] button');
  // The phone has no ×: the row's Remove ends its sheet.
  expect(items(sheet)).toEqual([...words, { word: "Remove AAPL", off: false }]);
  await act(async () => [...sheet].find((one) => one.getAttribute("aria-label") === "Set blue flag")!.click());
  // The flag is drawn before the kernel answers, on React Query's timer: wait for it, so the draw lands inside an act.
  await until(() => document.querySelector(`${AAPL} .wl-flag`) !== null);
  expect(flagPost()).toEqual(windowPost);
});

test("Remove on the sheet and a section's × on the phone post what the window's × do", async () => {
  await mount(false);
  await act(async () => document.querySelector<HTMLButtonElement>(`${AAPL} button[aria-label="Remove AAPL"]`)!.click());
  await act(async () => document.querySelector<HTMLButtonElement>(SECTION_X)!.click());
  const windowPosts = removePost();
  expect(windowPosts).toEqual([
    { path: `/verb/${PATH}/remove`, body: { symbol: "equity:AAPL" } },
    { path: `/verb/${PATH}/remove`, body: { symbol: "###Futures" } },
  ]);
  await unmount();

  await mount(true);
  await act(async () => document.querySelector<HTMLButtonElement>(`${AAPL} [data-eid="watchlist.row.more"]`)!.click());
  await act(async () => sheetItem("Remove AAPL").click());
  await act(async () => document.querySelector<HTMLButtonElement>(SECTION_X)!.click());
  expect(removePost()).toEqual(windowPosts);
});

test("Add section on the sheet opens the name field focused, and its name and Enter add the section above the row", async () => {
  await mount(true);
  await act(async () => document.querySelector<HTMLButtonElement>(`${AAPL} [data-eid="watchlist.row.more"]`)!.click());
  // A modal sheet leaves the page inert: a browser focuses the field only once the sheet has closed (happy-dom never
  // makes the page inert, so the order is what is checked).
  const order: string[] = [];
  const note = (event: Event) => order.push(`${event.type} ${(event.target as HTMLElement).dataset.eid ?? (event.target as HTMLElement).tagName}`);
  document.addEventListener("close", note, true);
  document.addEventListener("focusin", note, true);
  await act(async () => sheetItem("Add section").click());
  await act(tick);
  const field = document.querySelector<HTMLInputElement>('[data-eid="watchlist.name"]')!;
  expect(document.activeElement).toBe(field);
  expect(order.findIndex((one) => one.startsWith("close "))).toBeLessThan(order.indexOf("focusin watchlist.name"));
  field.value = "Tech";
  await act(async () => void field.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
  expect(posted.filter((one) => one.path.endsWith("/add"))).toEqual([{ path: `/verb/${PATH}/add`, body: { symbol: "###Tech", at: 0 } }]);
});
