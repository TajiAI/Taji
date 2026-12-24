// What a press does on the Financials' tabs: a call opens its transcript, a holding shows on the chart.
import { afterEach, expect, jest, spyOn, test } from "bun:test";
import { dayQuotesArrow, earningsAnswer, install, live, sent } from "@taji/plugin/test";
import { fakeTimers } from "@taji/kit/test/clock";
import { press, registerDom, mountIn } from "@taji/kit/test/dom";

registerDom();
const posted: { path: string; body: unknown }[] = [];
globalThis.fetch = (async (url: string, init?: RequestInit) => {
  if (String(url).startsWith("/verb/desk/")) posted.push({ path: String(url).slice("/verb/".length), body: JSON.parse(String(init?.body ?? "null")) });
  return Response.json({});
}) as unknown as typeof fetch;
const { QueryClientProvider } = await import("@tanstack/react-query");
const { act, useState } = await import("react");
const { queryClient } = await import("@taji/plugin/window");
const { Chart } = await import("@taji/kit/financials/Chart");
const { default: Financials } = await import("./Financials");

const CHART = "desk/1/chart/1";
const read = (path: string, answer: unknown) => queryClient.setQueryData(["read", path], answer);
const asked = (item: string) => `symbols=${encodeURIComponent(item)}`;
const pane = (item: string, tab: "Earnings" | "Forecast" | "Holdings", chart: string | null = CHART) =>
  mountIn(
    <QueryClientProvider client={queryClient}>
      <Financials item={item} chart={chart} tab={tab} onTab={() => {}} />
    </QueryClientProvider>,
  );

afterEach(() => {
  queryClient.clear();
  posted.length = 0;
});

const turn = (n: number, speaker: string | null, text: string) => ({ symbol: "QLPT", fiscal_year: 2025, fiscal_quarter: 3, date: "2025-10-28", turn: n, speaker, text, provider: "one" });

test("a call opens its transcript in the drawer: the company, the call and its day, then each speaker over their paragraphs, those past the first screen deferred", async () => {
  install();
  const item = "equity:QLPT";
  read(`get/details?${asked(item)}`, { rows: [{ name: "Quill Point", kind: "stock" }] });
  read(`get/transcripts?${asked(item)}`, { rows: [{ ...turn(1, null, ""), turn: null, text: null }] });
  const turns = [turn(1, null, "Welcome."), turn(2, "Mara Ellison", "First point.\nSecond point."), ...Array.from({ length: 18 }, (_, i) => turn(i + 3, i % 2 ? "Mara Ellison" : "Theo Brandt", `Answer ${i}.`))];
  read(`get/transcripts?${asked(item)}&call=2025Q3`, { rows: turns });
  const host = await pane(item, "Earnings");
  expect(document.querySelector('[data-eid="financials.transcript"]')).toBeNull();
  await press([...host.querySelectorAll(".row-go")].find((one) => one.textContent === "Q3 2025 earnings call")!);
  const drawer = document.querySelector('[data-eid="financials.transcript"]')!;
  expect(drawer.getAttribute("role")).toBe("dialog");
  expect(drawer.querySelector(".fl-drawer-word")!.textContent).toBe("Earnings call");
  expect(drawer.querySelector("h1")!.textContent).toBe("Quill Point, Q3 2025 earnings call");
  expect(drawer.querySelector(".fl-meta")!.textContent).toContain("Oct 28, 2025");
  const said = [...drawer.querySelectorAll(".fn-turn")];
  expect(said).toHaveLength(20);
  expect([...drawer.querySelectorAll("h2")].slice(0, 3).map((one) => one.textContent)).toEqual(["Speaker not stated", "Mara Ellison", "Theo Brandt"]);
  expect([...said[1]!.querySelectorAll("p")].map((one) => one.textContent)).toEqual(["First point.", "Second point."]);
  // Every turn is in the page, in order and unhidden: only its layout waits.
  expect(said.map((one) => one.hasAttribute("data-later"))).toEqual(Array.from({ length: 20 }, (_, i) => i >= 12));
  expect(drawer.querySelectorAll('.fn-turn:is([hidden],[aria-hidden],[inert])')).toHaveLength(0);
  expect((drawer.querySelector("article") as HTMLElement).tabIndex).toBe(0);
  await press(drawer.querySelector('[data-eid="financials.transcript.close"]')!);
  expect(document.querySelector('[data-eid="financials.transcript"]')).toBeNull();
});

test("a holding pressed shows on the pane's chart; with no chart it is no button", async () => {
  install();
  const item = "equity:QFND";
  const held = () => {
    read(`get/details?${asked(item)}`, { rows: [{ name: "Quill Technology Fund", kind: "etf" }] });
    read(`get/constituents?${asked(item)}&limit=100`, { rows: [{ symbol: "ZQA", name: "Zeta Quill", weight: "8" }, { symbol: "ZQB", name: null, weight: "4" }], provider: "one" });
    read(`${CHART}/view`, { symbol: item });
  };
  held();
  const host = await pane(item, "Holdings");
  await press([...host.querySelectorAll(".row-go")].find((one) => one.textContent === "ZQB")!);
  expect(posted).toEqual([{ path: `${CHART}/set_symbol`, body: { symbol: "equity:ZQB" } }]);
  held();
  expect((await pane(item, "Holdings", null)).querySelector(".row-go")).toBeNull();
});

test("two periods that read alike are two places on the chart", async () => {
  const said = spyOn(console, "error").mockImplementation(() => {});
  const host = await mountIn(<Chart periods={["Aug '26", "Aug '26"]} series={[{ name: "Amount", color: 0, unit: "share", values: [0.26, 1.5] }]} />);
  expect([...host.querySelectorAll(".fc-bar")].map((one) => one.getAttribute("data-tip"))).toEqual(["Amount 0.26", "Amount 1.50"]);
  expect(said.mock.calls.filter(([words]) => String(words).includes("same key"))).toEqual([]);
  said.mockRestore();
});

test("the pane moved to another symbol closes the last one's call and draws its reports from the newest", async () => {
  install();
  const other = "equity:QMRW";
  const Shown = ({ item }: { item: string }) => <Financials item={item} chart={CHART} tab="Earnings" onTab={() => {}} />;
  for (const [item, symbol] of [["equity:QLPT", "QLPT"], [other, "QMRW"]] as const) {
    read(`get/details?${asked(item)}`, { rows: [{ name: symbol, kind: "stock" }] });
    read(`get/earnings?${asked(item)}&from=2021-12-16&to=2027-04-15`, { rows: earningsAnswer(Array.from({ length: 9 }, (_, i) => ({ symbol, date: `2026-0${i + 1}-10`, estimate: 1, actual: i + 1 }))).rows.map((row) => ({ ...row, item })) });
    read(`get/transcripts?${asked(item)}`, { rows: [{ ...turn(1, null, ""), symbol, turn: null, text: null }] });
  }
  let go = (_: string) => {};
  function Moves() {
    const [item, setItem] = useState("equity:QLPT");
    go = setItem;
    return <Shown item={item} />;
  }
  const host = await mountIn(<QueryClientProvider client={queryClient}><Moves /></QueryClientProvider>);
  const bars = () => [...host.querySelectorAll('.fc-bar[data-tip^="Reported"]')].map((one) => one.getAttribute("data-tip"));
  const newest = bars();
  await press(host.querySelector('[data-eid="financials.chart.earlier"]')!);
  expect(bars()).not.toEqual(newest);
  await press(host.querySelector('[data-eid="financials.earnings.calls"] .row-go')!);
  expect(document.querySelector('[data-eid="financials.transcript"]')).not.toBeNull();
  await act(async () => go(other));
  expect(document.querySelector('[data-eid="financials.transcript"]')).toBeNull();
  expect(bars()).toEqual(newest);
});

test("the last price beside the target is marked late where it is, and while one streams the kernel's upside is asked again each minute", async () => {
  install();
  sent.length = 0;
  const item = "equity:QLPT";
  const target = { rows: [["target_price", "120"], ["target_upside", "20"]].map(([line, value]) => ({ symbol: "QLPT", knowable_utc: 1, kind: "analyst", period: "snapshot", line, value, unit: "usd", provider: "one" })) };
  read(`get/details?${asked(item)}`, { rows: [{ name: "Quill Point", kind: "stock" }] });
  read("data/coverage/equity", { rows: [] });
  read(`get/fundamentals?${asked(item)}&kind=analyst`, target);
  for (const product of ["estimates", "ratings"]) read(`get/${product}?${asked(item)}${product === "ratings" ? "&limit=50" : ""}`, { rows: [] });
  const asks = () => sent.filter((one) => one.type === "get" && one.product === "fundamentals").length;
  fakeTimers();
  try {
    const host = await pane(item, "Forecast");
    const minute = () => act(async () => void jest.advanceTimersByTime(60_000));
    await minute();
    expect(asks()).toBe(0);
    const id = sent.findLast((one) => one.type === "stream" && one.product === "quotes")!.id;
    await act(async () => {
      live().frame({ type: "rows", id, history: false }, dayQuotesArrow([{ symbol: "QLPT", last: "109", last_ts: 1_790_000_000, prev_close: null, change: null, change_pct: null, session: "regular", session_change: null, session_change_pct: null, next: null, bid: null, ask: null }]));
      live().frame({ type: "status", id, symbol: "QLPT", provider: "massive", liveness: "delayed", delay_s: 900 });
    });
    const last = [...host.querySelectorAll(".fo-figures > div")].find((one) => one.querySelector("dt")!.textContent === "Last price")!;
    expect(last.querySelector("dd")!.textContent).toContain("109.00");
    expect(last.querySelector(".chip.delayed")!.getAttribute("data-tip")).toBe("Delayed data: massive is 15 min delayed");
    expect(host.querySelector(".fo-figures")!.textContent).toContain("(+20.00%)");
    await minute();
    expect(asks()).toBe(1);
  } finally {
    jest.useRealTimers();
  }
});
