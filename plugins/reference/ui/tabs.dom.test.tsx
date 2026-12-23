// What a press does on the Financials' tabs: a call opens its transcript, a holding shows on the chart.
import { afterEach, expect, spyOn, test } from "bun:test";
import { install } from "@taji/plugin/test";
import { press, registerDom, mountIn } from "@taji/kit/test/dom";

registerDom();
const posted: { path: string; body: unknown }[] = [];
globalThis.fetch = (async (url: string, init?: RequestInit) => {
  if (String(url).startsWith("/verb/desk/")) posted.push({ path: String(url).slice("/verb/".length), body: JSON.parse(String(init?.body ?? "null")) });
  return Response.json({});
}) as unknown as typeof fetch;
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { Chart } = await import("@taji/kit/financials/Chart");
const { default: Financials } = await import("./Financials");

const CHART = "desk/1/chart/1";
const read = (path: string, answer: unknown) => queryClient.setQueryData(["read", path], answer);
const asked = (item: string) => `symbols=${encodeURIComponent(item)}`;
const pane = (item: string, tab: "Earnings" | "Holdings", chart: string | null = CHART) =>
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
  read(`get/details?${asked(item)}`, { name: "Quill Point", kind: "stock" });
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
    read(`get/details?${asked(item)}`, { name: "Quill Technology Fund", kind: "etf" });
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
