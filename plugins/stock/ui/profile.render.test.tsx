import { expect, test } from "bun:test";
import { mountIn, registerDom, until } from "@taji/kit/test/dom";
import type { ProfileProps } from "./Profile";

registerDom();
const { act } = await import("react");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { default: Profile } = await import("./Profile");

const PROPS: ProfileProps = {
  source: { product: "taji-gex.strikes", words: { symbols: "future:NQZ26" } },
  columns: ["puts", "calls"],
  marks: {
    product: "taji-gex.levels",
    words: { symbols: "future:NQZ26" },
    columns: [{ column: "call_wall" }, { column: "flip", label: "flip" }, { column: "put_wall" }],
    foot: { column: "net", label: "Net GEX", format: "dollars" },
  },
  title: "Strikes · gamma",
};
const body = (rows: unknown[]) => ({ rows, provider: null, lapsed: null, lost: 0, computed_by: null, model: null });
const STRIKES = body([{ ts_utc: 1, price: ["21400", "21450", "21500"], puts: ["-50", "-100", "-10"], calls: ["20", "40", "200"] }]);
const levels = (net: unknown) => body([{ ts_utc: 1, net, call_wall: "21500", flip: "21450", put_wall: "21400" }]);

function drawn(props: unknown, reads: Record<string, unknown>) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, retryOnMount: false, staleTime: Infinity } } });
  for (const [path, value] of Object.entries({ ui: { display_tz: null }, ...reads })) client.setQueryData(["read", path], value);
  return mountIn(
    <QueryClientProvider client={client}>
      <Profile deskId="d" chart={null} place="d/7" paneId={7} props={props} active maximized={false} onMaximize={null} linked={false} />
    </QueryClientProvider>,
  );
}
const reads = (net: unknown) => ({ "get/taji-gex.strikes?symbols=future%3ANQZ26": STRIKES, "get/taji-gex.levels?symbols=future%3ANQZ26": levels(net) });

test("marks sit at their prices inside the axis; bars scale to the larger side", async () => {
  const host = await drawn(PROPS, reads("1840000000"));
  const marks = [...host.querySelectorAll('[data-eid="pane.axis"] [data-eid="pane.anchor"]')].map((m) => [m.getAttribute("data-price"), m.textContent]);
  expect(marks).toEqual([["21500", "21,500"], ["21450", "flip"], ["21400", "21,400"]]);
  const widths = [...host.querySelectorAll(".pf-row")].map((r) => [...r.querySelectorAll("i")].map((i) => (i as HTMLElement).style.width));
  expect(widths[2]).toEqual(["2%", "45%"]);
  expect(widths[1]).toEqual(["20%", "9%"]);
});

test("a mark with no label and the words of every mark are prices at the instrument's own decimals", async () => {
  const words = { symbols: "future:6EZ26" };
  const props: ProfileProps = { source: { product: "taji-gex.strikes", words }, columns: ["puts"], marks: { product: "taji-gex.levels", words, columns: [{ column: "call_wall" }, { column: "flip", label: "flip" }], foot: { column: "flip", label: "Flip", format: "price" } }, title: "Strikes" };
  const host = await drawn(props, {
    "get/taji-gex.strikes?symbols=future%3A6EZ26": body([{ price: ["1.08", "1.085", "1.09"], puts: ["1", "2", "3"] }]),
    "get/taji-gex.levels?symbols=future%3A6EZ26": body([{ call_wall: "1.0875", flip: "1.08525" }]),
  });
  expect([...host.querySelectorAll('[data-eid="pane.anchor"]')].map((mark) => mark.textContent)).toEqual(["1.0875", "flip"]);
  expect(host.querySelector(".pf-body")!.getAttribute("aria-label")).toBe("Strikes: 1.0875 1.0875, flip 1.08525");
  expect(host.querySelector(".pf-foot b")!.textContent).toBe("1.08525");
});

test("a mark that leaves the price it shared with another is drawn at its new one alone", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, retryOnMount: false, staleTime: Infinity } } });
  const walls = (call_wall: string) => client.setQueryData(["read", "get/taji-gex.levels?symbols=future%3ANQZ26"], body([{ ts_utc: 1, call_wall, put_wall: "21450" }]));
  client.setQueryData(["read", "ui"], { display_tz: null });
  client.setQueryData(["read", "get/taji-gex.strikes?symbols=future%3ANQZ26"], STRIKES);
  walls("21450");
  const host = await mountIn(
    <QueryClientProvider client={client}>
      <Profile deskId="d" chart={null} place="d/7" paneId={7} props={{ ...PROPS, marks: { ...PROPS.marks!, columns: [{ column: "call_wall", label: "Call wall" }, { column: "put_wall", label: "Put wall" }] } }} active maximized={false} onMaximize={null} linked={false} />
    </QueryClientProvider>,
  );
  const marks = () => [...host.querySelectorAll<HTMLElement>('[data-eid="pane.anchor"]')].map((mark) => `${mark.textContent} ${mark.dataset.price}`);
  expect(marks()).toEqual(["Call wall 21450", "Put wall 21450"]);
  await act(async () => walls("21500"));
  await until(() => marks().some((mark) => mark.endsWith("21500")));
  expect(marks()).toEqual(["Call wall 21500", "Put wall 21450"]);
});

test("a profile served newest first draws its newest rows", async () => {
  const [strikes, walls, curve] = [STRIKES.rows[0] as object, { net: "1", call_wall: "21500" }, CURVE.rows[0] as object];
  const host = await drawn(LINED, {
    "get/taji-gex.strikes?symbols=future%3ANQZ26": body([{ ...strikes, ts_utc: 2 }, { ts_utc: 1, price: ["1", "2"], puts: ["1", "1"], calls: ["1", "1"] }]),
    "get/taji-gex.levels?symbols=future%3ANQZ26": body([{ ...walls, ts_utc: 2 }, { ts_utc: 1, call_wall: "1" }]),
    "get/taji-gex.curve?symbols=future%3ANQZ26": body([{ ...curve, ts_utc: 2 }, { ts_utc: 1, price: [], gex: [] }]),
  });
  expect([host.querySelectorAll(".pf-row").length, host.querySelector('[data-eid="pane.anchor"]')?.textContent, host.querySelector(".pf-stroke") !== null]).toEqual([3, "21,500", true]);
});

test("the foot prints its column by format, toned by sign", async () => {
  const up = await drawn(PROPS, reads("1840000000"));
  expect(up.querySelector(".pf-foot")?.textContent).toBe("Net GEX+$1.84B");
  expect(up.querySelector(".pf-foot b")?.className).toBe("pf-up");
  const down = await drawn(PROPS, reads(-2_500_000));
  expect(down.querySelector(".pf-foot")?.textContent).toBe("Net GEX−$2.50M");
  expect(down.querySelector(".pf-foot b")?.className).toBe("pf-down");
  expect((await drawn(PROPS, reads(0))).querySelector(".pf-foot")?.textContent).toBe("Net GEX+$0.00");
});

test("an empty 200 draws one line and no bars", async () => {
  const host = await drawn(PROPS, { "get/taji-gex.strikes?symbols=future%3ANQZ26": body([]), "get/taji-gex.levels?symbols=future%3ANQZ26": body([]) });
  expect(host.querySelector('[data-eid="stock.profile.empty"]')?.textContent).toBe("No rows for NQZ26");
  expect(host.querySelector(".pf-row")).toBeNull();
});

test("null props draw the ask line", async () => {
  const host = await drawn(null, {});
  expect(host.querySelector('[data-eid="stock.profile.empty"]')?.textContent).toBe("No profile yet: ask your agent for one");
});

const CURVE = body([{ ts_utc: 1, price: ["21400", "21450", "21500"], gex: ["-300", "0", "600"] }]);
const LINED: ProfileProps = { ...PROPS, line: { product: "taji-gex.curve", words: { symbols: "future:NQZ26" }, column: "gex" } };

test("the curve is a path on the price scale, split at the flip, with a dot at the flip", async () => {
  const host = await drawn(LINED, { ...reads("1"), "get/taji-gex.curve?symbols=future%3ANQZ26": CURVE });
  expect(host.querySelector(".pf-stroke")?.getAttribute("d")).toBe("M20.00 83.33L40.00 50.00L80.00 16.67");
  expect(host.querySelectorAll("linearGradient stop").length).toBe(2);
  expect(host.querySelector("linearGradient stop")?.getAttribute("offset")).toBe("50%");
  expect((host.querySelector(".pf-flip") as HTMLElement).style.top).toBe("50%");
  expect((await drawn(PROPS, reads("1"))).querySelector(".pf-line")).toBeNull();
});

test("the aside prints right of the foot, label then value", async () => {
  const withAside: ProfileProps = { ...PROPS, marks: { ...PROPS.marks!, aside: { column: "same_day", label: "0DTE", format: "dollars" } } };
  const lv = body([{ ts_utc: 1, net: "1840000000", same_day: "410000000", call_wall: "21500", flip: "21450", put_wall: "21400" }]);
  const host = await drawn(withAside, { "get/taji-gex.strikes?symbols=future%3ANQZ26": STRIKES, "get/taji-gex.levels?symbols=future%3ANQZ26": lv });
  expect(host.querySelector(".pf-aside")?.textContent).toBe("0DTE+$410.00M");
  expect(host.querySelector(".pf-foot")?.textContent).toBe("Net GEX+$1.84B0DTE+$410.00M");
});

test("a chart's published window places each price at the chart's y for it, relative to the body", async () => {
  const { publishPrices } = await import("@taji/kit/chart/prices");
  await act(async () => publishPrices("future:NQZ26", { p0: 21000, p1: 21500, top: 100, bottom: 500 }));
  const measured = HTMLElement.prototype.getBoundingClientRect;
  HTMLElement.prototype.getBoundingClientRect = function (this: HTMLElement) {
    return this.classList.contains("pf-bars") ? ({ top: 0, height: 400 } as DOMRect) : measured.call(this);
  };
  try {
    const host = await drawn(PROPS, reads("1"));
    const at = (price: string) => (host.querySelector(`[data-price="${price}"]`) as HTMLElement).style.top;
    expect([at("21500"), at("21450"), at("21400")]).toEqual(["100px", "140px", "180px"]);
    const row = host.querySelector(".pf-row") as HTMLElement;
    expect([row.style.top, row.style.height]).toEqual(["160px", "40px"]);
    expect((host.querySelector(".pf-flip") as HTMLElement).style.top).toBe("140px");
  } finally {
    HTMLElement.prototype.getBoundingClientRect = measured;
    await act(async () => publishPrices("future:NQZ26", null));
  }
});

test("bars not yet measured draw on their own range under a published window", async () => {
  const { publishPrices } = await import("@taji/kit/chart/prices");
  await act(async () => publishPrices("future:NQZ26", { p0: 21000, p1: 21500, top: 100, bottom: 500 }));
  try {
    const host = await drawn(PROPS, reads("1"));
    expect((host.querySelector(".pf-row") as HTMLElement).style.top).toEndWith("%");
  } finally {
    await act(async () => publishPrices("future:NQZ26", null));
  }
});
