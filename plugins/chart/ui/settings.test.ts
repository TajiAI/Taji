import { readFileSync } from "node:fs";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { expect, test } from "bun:test";
import type { ChartSettings as Settings } from "@taji/kit/chart/view";
import { applyAll, applyAllPosts, keptBox, ladderWords, layoutCharts, patchOf, undoAll, zoneName } from "./ChartSettings";
import { DEFAULTS, groundAt, lookStyle, preview, stroke, useChartSettings } from "./settings";

// The kernel's table (`taji-pane-layout` `ChartSettings::default`) and this one name the same colours.
test("every colour in DEFAULTS is the kernel's default", () => {
  const rust = readFileSync(new URL("../../../engine/crates/taji-pane-layout/src/settings.rs", import.meta.url), "utf8");
  const kernel = Object.fromEntries([...rust.matchAll(/(\w+): hex\("(#[0-9a-f]+)"\)/gi)].map(([, key, hex]) => [key, hex]));
  const ours = Object.fromEntries(Object.entries(DEFAULTS).filter(([, value]) => typeof value === "string" && value.startsWith("#")));
  expect(Object.keys(ours).length).toBeGreaterThan(10);
  expect(ours).toEqual(Object.fromEntries(Object.keys(ours).map((key) => [key, kernel[key]])));
});

test("the defaults draw by the stylesheet's tokens: no style", () => {
  expect(lookStyle(DEFAULTS)).toEqual({});
});

test("each changed colour or line reaches the pane's CSS", () => {
  expect(lookStyle({ ...DEFAULTS, grid_h_color: "#ff0000", grid_h_style: "solid" })).toEqual({ "--grid-h": "#ff0000" });
  expect(lookStyle({ ...DEFAULTS, background_type: "gradient", background_top: "#000000" }).background).toBe("linear-gradient(#000000,#0f0f0f)");
  expect(lookStyle({ ...DEFAULTS, crosshair_style: "dotted" })).toEqual({
    "--crosshair": "#8c8c8c",
    "--xh-h": "repeating-linear-gradient(to right,#8c8c8c 0 1px,transparent 1px 4px)",
    "--xh-v": "repeating-linear-gradient(to bottom,#8c8c8c 0 1px,transparent 1px 4px)",
  });
  expect(Object.keys(lookStyle({ ...DEFAULTS, separator_color: "#111111", scale_text: "#222222", alert_color: "#333333" }))).toEqual(["--separator", "--axis-ink", "--alert"]);
});

test("the ground under a fold or a foot: a gradient's colour there, a solid's own, none on the default", () => {
  const gradient = { ...DEFAULTS, background_type: "gradient" as const, background_top: "#000000", background: "#ffffff" };
  expect(groundAt(gradient, 0.25)).toBe("color-mix(in srgb, #000000 75%, #ffffff)");
  expect(groundAt(gradient, 1.2)).toBe("color-mix(in srgb, #000000 0%, #ffffff)");
  expect(groundAt({ ...DEFAULTS, background: "#123456" }, 0.5)).toBe("#123456");
  expect(groundAt(DEFAULTS, 0.5)).toBeNull();
  expect(lookStyle(gradient)).toEqual({ background: "linear-gradient(#000000,#ffffff)" });
});

test("a dashed line is the crosshair's, 4.5 on in every 11", () => {
  expect(stroke("#fff", "dashed", "bottom")).toBe("repeating-linear-gradient(to bottom,#fff 0 4.5px,transparent 4.5px 11px)");
});

test("Ok patches only what the draft changed", () => {
  expect(patchOf(DEFAULTS, { ...DEFAULTS, countdown: false, grid_v_color: "#123456" })).toEqual({ countdown: false, grid_v_color: "#123456" });
  expect(patchOf(DEFAULTS, DEFAULTS)).toEqual({});
});

test("a time zone reads its offset then its name", () => {
  expect(zoneName("America/New_York", "New York", new Date("2026-07-01T12:00:00Z"))).toBe("(UTC-4) New York");
  expect(zoneName("Etc/UTC", "UTC", new Date("2026-07-01T12:00:00Z"))).toBe("(UTC) UTC");
});

test("Apply to all reaches the layout's chart panes alone, with no order, execution or alert row", () => {
  const stack = (paneId: number) => ({ stack: { panes: [paneId], active: paneId } });
  const layout = {
    layout: {
      kind: "tree" as const,
      value: {
        root: { split: { id: 10, dir: "row" as const, at: 12, a: { split: { id: 11, dir: "col" as const, at: 12, a: stack(1), b: stack(2) } }, b: stack(4) } },
        focused: 1,
      },
    },
    popup: null,
    chart_pane_id: 1,
    sync: { symbol: false, interval: false, crosshair: false },
    panes: [
      { paneId: 1, kind: "chart" as const },
      { paneId: 2, kind: "ladder" as const },
      { paneId: 3, kind: "chart" as const },
      { paneId: 4, kind: "chart" as const },
    ],
  };
  const charts = layoutCharts("desk/d1/chart/1", layout);
  expect(charts).toEqual(["desk/d1/chart/1", "desk/d1/chart/4"]);
  const posts = applyAllPosts(charts, { ...DEFAULTS, countdown: false, orders: false }, "left");
  expect(posts.map((one) => one.path)).toEqual(["desk/d1/chart/1/set_view", "desk/d1/chart/4/set_view"]);
  const body = posts[1]!.body as { settings: Record<string, unknown>; axis: string };
  expect(body.axis).toBe("left");
  expect(body.settings.countdown).toBe(false);
  expect(Object.keys(body.settings).filter((key) => key === "orders" || key === "executions" || key.startsWith("alert_"))).toEqual([]);
  expect(layoutCharts("desk/d1/chart/1", undefined)).toEqual([]);
});

test("Apply to all says each chart's refusal, and Cancel puts back what each applied chart had before the first apply", async () => {
  const views: Record<string, object> = {
    "desk/d1/chart/1/view": { settings: { countdown: true }, axis: "right" },
    "desk/d1/chart/4/view": { settings: { countdown: true, grid_v_color: "#123456" }, axis: "left" },
  };
  const posts: { path: string; body: unknown }[] = [];
  const verb = async (path: string, body: unknown) => (posts.push({ path, body }), path.includes("/4/") ? { status: 400, body: { error: "bad_ask", reason: "settings: grid" } } : { status: 200, body: {} });
  const io = { read: async (path: string) => views[path], send: ({ path, body }: { path: string; body: unknown }) => verb(path, body) };
  const was = new Map<string, { path: string; body: unknown }>();
  const said = await applyAll(["desk/d1/chart/1", "desk/d1/chart/4"], { ...DEFAULTS, countdown: false }, "left", was, io);
  expect(said).toBe("Chart 4: 400 · bad_ask: settings: grid");
  // A refused chart kept its own; the applied one is put back, once, from before the first apply.
  expect([...was.keys()]).toEqual(["desk/d1/chart/1"]);
  views["desk/d1/chart/1/view"] = { settings: { countdown: false }, axis: "left" };
  await applyAll(["desk/d1/chart/1"], { ...DEFAULTS, countdown: false }, "left", was, io);
  posts.length = 0;
  expect(await undoAll(was, verb)).toBeNull();
  expect(posts).toHaveLength(1);
  const body = posts[0]!.body as { settings: Record<string, unknown>; axis: string };
  expect([posts[0]!.path, body.axis, body.settings.countdown]).toEqual(["desk/d1/chart/1/set_view", "right", true]);
  expect(Object.keys(body.settings).filter((key) => key === "orders" || key === "executions" || key.startsWith("alert_"))).toEqual([]);
  expect(was.size).toBe(0);
});

test("the box the dialog shows is the kernel's snapped box_size, not the typed one", () => {
  expect(keptBox({ box: 0.333, box_size: "0.33" })).toBe(0.33);
  expect(keptBox({ box: 2, box_size: null })).toBe(2);
  expect(keptBox({ box: null, box_size: "1.2" })).toBeNull();
  expect(keptBox(undefined)).toBeNull();
});

test("the ladder field takes interval words as the kernel spells them, split by commas or spaces", () => {
  expect(ladderWords("1m, 5m 15m,1h, 4h, D, W, M")).toEqual(["1m", "5m", "15m", "1h", "4h", "D", "W", "M"]);
  expect(ladderWords("2W, 3M, Y")).toEqual(["2W", "3M", "Y"]);
  for (const bad of ["", "5m, 60m", "1D", "5", "5s", "0m", "5m, d"]) expect(ladderWords(bad)).toBeNull();
});

function ruleBody(css: string, selector: string): string {
  const open = css.indexOf(`${selector}{`) + selector.length;
  if (open < selector.length) throw new Error(`no ${selector}{…}`);
  for (let i = open, depth = 0; i < css.length; i++) {
    if (css[i] === "{") depth++;
    else if (css[i] === "}" && --depth === 0) return css.slice(open + 1, i);
  }
  throw new Error(`${selector}{ is not closed`);
}

function tokenHex(body: string, name: string): string {
  const m = body.replace(/\/\*[\s\S]*?\*\//g, "").match(new RegExp(`${name}:\\s*(#[0-9a-f]{6});`, "i"));
  if (!m) throw new Error(`no ${name}`);
  return m[1]!.toLowerCase();
}

test("DEFAULTS' up and down keys pin to tokens.css's --up and --down", () => {
  const css = readFileSync(new URL("../../../packages/kit/tokens.css", import.meta.url), "utf8");
  const root = ruleBody(css, ":root");
  const [up, down] = [tokenHex(root, "--up"), tokenHex(root, "--down")];

  const upKeys: (keyof Settings)[] = ["body_up", "wick_up", "border_up", "bar_up", "baseline_top", "column_up", "brick_up"];
  const downKeys: (keyof Settings)[] = ["body_down", "wick_down", "border_down", "bar_down", "baseline_bottom", "column_down", "brick_down"];
  for (const key of upKeys) expect(DEFAULTS[key]).toBe(up);
  for (const key of downKeys) expect(DEFAULTS[key]).toBe(down);
  const rest = Object.entries(DEFAULTS).filter(([key]) => ![...upKeys, ...downKeys].includes(key as keyof Settings));
  expect(rest.filter(([, value]) => value === up || value === down)).toEqual([]);
});

test("useChartSettings returns the kept settings under the draft, over DEFAULTS", () => {
  const chart = "desk/d1/chart/1";
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } });
  client.setQueryData(["read", `${chart}/view`], { settings: { body_up: "#112233" } });
  let seen: Settings | undefined;
  function Probe() {
    seen = useChartSettings(chart);
    return null;
  }
  try {
    preview(chart, { wick_down: "#abcdef" });
    renderToStaticMarkup(createElement(QueryClientProvider, { client }, createElement(Probe)));
    expect(seen!.body_up).toBe("#112233");
    expect(seen!.wick_down).toBe("#abcdef");
    expect(seen!.body_down).toBe(DEFAULTS.body_down);
  } finally {
    preview(chart, null);
  }
});
