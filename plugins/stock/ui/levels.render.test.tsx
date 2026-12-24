import { expect, test } from "bun:test";
import { answered, mountIn, registerDom } from "@taji/kit/test/dom";
import { mockModule } from "@taji/kit/test/mockModule";
import type { BarsNode } from "@taji/plugin";
import type { LevelsProps } from "./Levels";

registerDom();
// The chart's bars stream off `/ws/market`: these are what a pane on chart 1 holds, `kept` a left series'.
let close: number | null = 26_222.25;
let kept = false;
await mockModule<typeof import("@taji/plugin")>(Bun.resolveSync("@taji/plugin", import.meta.dir), () => ({
  useBarsPick: (chart: string | null, select: (node: BarsNode | undefined) => unknown) =>
    select(chart === "desk/d/chart/1" && close !== null ? ({ rows: [{ c: close }], ...(kept && { kept }) } as BarsNode) : undefined),
}));
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { default: Levels } = await import("./Levels");

const SYMBOL = "symbols=future%3ANQZ26";
const PROPS: LevelsProps = {
  chart: 1,
  levels: [
    { label: "Put wall", tone: "down", product: "taji-gex.levels", column: "put_wall" },
    { label: "Call wall", tone: "up", product: "taji-gex.levels", column: "call_wall" },
    { label: "VWAP", tone: "blue", indicator: "vwap", output: "vwap" },
    { label: "Prior day high", tone: "muted", product: "taji.sessions", words: { bar: "5m" }, column: "prior_high" },
    { label: "Gamma flip", tone: "accent", product: "taji-gex.levels", column: "flip" },
  ],
};
const rows = (row: Record<string, unknown>) => ({ rows: [row], provider: null, lapsed: null, lost: 0 });
const badge = (text: string, tested = true) => ({ tested, text });
const READS: Record<string, unknown> = {
  "desk/d/chart/1/view": { symbol: "future:NQZ26" },
  // Decimals arrive as strings.
  [`get/taji-gex.levels?${SYMBOL}`]: rows({ call_wall: "26300", flip: "26100.5", put_wall: "26183.75" }),
  [`get/taji.sessions?bar=5m&${SYMBOL}`]: rows({ prior_high: "26222.25" }),
  "desk/d/badge?product=taji-gex.levels&column=call_wall": badge("24 of 34"),
  "desk/d/badge?product=taji-gex.levels&column=put_wall": badge("untested", false),
  "desk/d/badge?product=taji-gex.levels&column=flip": badge("untested", false),
  "desk/d/badge?indicator=vwap": badge("untested", false),
  "desk/d/badge?product=taji.sessions&column=prior_high&bar=5m": badge("untested", false),
};

async function drawn(props: unknown, reads: Record<string, unknown> = READS) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, retryOnMount: false, staleTime: Infinity } } });
  for (const [path, body] of Object.entries(reads)) client.setQueryData(["read", path], body);
  const host = await mountIn(
    <QueryClientProvider client={client}>
      <Levels deskId="d" chart={null} place="d/9" paneId={9} props={props} active maximized={false} onMaximize={null} linked={false} />
    </QueryClientProvider>,
  );
  await answered(client);
  return host;
}
const table = (host: HTMLElement) =>
  [...host.querySelectorAll('[data-eid="stock.levels.row"]')].map((tr) => [tr.querySelector("th")!.textContent, ...[...tr.querySelectorAll("td")].map((td) => td.textContent)]);

test("levels sort high to low, each with its signed distance from the last close and its own badge; an indicator level draws its dash and keeps its badge", async () => {
  close = 26_222.25;
  expect(table(await drawn(PROPS))).toEqual([
    ["Call wall", "+77.75", "24 of 34"],
    ["Prior day high", "0.00", "untested"],
    ["Put wall", "−38.50", "untested"],
    ["Gamma flip", "−121.75", "untested"],
    ["VWAP", "—", "untested"],
  ]);
});

test("a distance prints at the chart's instrument's own decimals", async () => {
  close = 1.08525;
  const props: LevelsProps = { chart: 1, levels: [{ label: "Call wall", tone: "up", product: "taji-gex.levels", column: "call_wall" }] };
  const reads = { "desk/d/chart/1/view": { symbol: "future:6EZ26" }, "get/taji-gex.levels?symbols=future%3A6EZ26": rows({ call_wall: "1.0881" }), "desk/d/badge?product=taji-gex.levels&column=call_wall": badge("untested", false) };
  expect(table(await drawn(props, reads))).toEqual([["Call wall", "+0.00285", "untested"]]);
});

test("a level is its product's latest row's, whichever end it is served at", async () => {
  close = 26_222.25;
  const props: LevelsProps = { chart: 1, levels: [{ label: "Call wall", tone: "up", product: "taji-gex.levels", column: "call_wall" }] };
  const [early, late] = [{ ts_utc: 1_790_000_000, call_wall: "26250" }, { ts_utc: 1_790_086_400, call_wall: "26300" }];
  for (const served of [[early, late], [late, early]]) {
    const host = await drawn(props, { ...READS, [`get/taji-gex.levels?${SYMBOL}`]: { ...rows({}), rows: served } });
    expect(table(host)).toEqual([["Call wall", "+77.75", "24 of 34"]]);
  }
});

test("an unserved level keeps its row: no row served, or no last close, draws a dash", async () => {
  close = 26_222.25;
  const host = await drawn(PROPS, { ...READS, [`get/taji.sessions?bar=5m&${SYMBOL}`]: rows({}) });
  expect(table(host).find(([label]) => label === "Prior day high")).toEqual(["Prior day high", "—", "untested"]);
  close = null;
  expect(table(await drawn(PROPS)).map(([, d]) => d)).toEqual(["—", "—", "—", "—", "—"]);
});

test("a left series' close, drawn until its own load lands, is no close to measure from: each distance is a dash until then", async () => {
  close = 26_222.25;
  kept = true;
  expect(table(await drawn(PROPS)).map(([, d]) => d)).toEqual(["—", "—", "—", "—", "—"]);
  kept = false;
  expect(table(await drawn(PROPS)).map(([, d]) => d)).toEqual(["+77.75", "0.00", "−38.50", "−121.75", "—"]);
});

test("props of null draw one line and no table", async () => {
  const host = await drawn(null);
  expect(host.querySelector('[data-eid="stock.levels.empty"]')?.textContent).toBe("No levels yet: ask your agent for some");
  expect(host.querySelector("table")).toBeNull();
});
