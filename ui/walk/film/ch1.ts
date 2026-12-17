// Chapter 1, "Build any desk": the agent posts the five tools it read, builds a desk of chart (FAKE), ladder, footprint and
// ticket from a recipe, and posts a takeaway over its panes; the person's question carries the five tools' screenshots.
// Asserts, while each turn runs, the working card and (sources) its five source cards, each its screenshot; then the sources
// read back, each pane draws its content (not a refusal, a needs state or a failed body) and the takeaway card shows.
import type { Page } from "playwright-core";
import type { components } from "@taji/wire";
import SHOTS from "../../mock/app/site/shots.json";
import { act } from "./agent";
import type { Film } from "./run";

type Arrangement = components["schemas"]["Arrangement"];
type ToolSources = components["schemas"]["ToolSources"];

/** The film's five tools (`ui/mock/app/site.ts` `TOOLS`), each the question's image of its index. */
const TOOLS = [
  { name: "TradingView", parts: ["Chart layout · 14 parts", "Drawing tools · 110"] },
  { name: "Thinkorswim", parts: ["Active Trader ladder", "45 hotkeys"] },
  { name: "OpenMarket", parts: ["Footprint · bid × ask", "Order book heatmap"] },
  { name: "Unusual Whales", parts: ["Options flow tape", "Sweeps and blocks"] },
  { name: "Robinhood Legend", parts: ["Order ticket", "Buying power, curve"] },
];

const chart = (indicators: unknown[]) => ({ kind: "chart", symbol: "equity:FAKE", timeframe: "1m", indicators });
const stack = (pane: unknown) => ({ stack: { panes: [pane], active: 0 } });
/** Chart and ladder above, footprint and ticket below. */
const RECIPE = {
  layouts: [
    {
      name: "Layout 1",
      tree: {
        split: {
          dir: "col",
          at: 14,
          a: { split: { dir: "row", at: 16, a: stack(chart([])), b: stack({ kind: "ladder" }) } },
          b: { split: { dir: "row", at: 16, a: stack(chart([{ definition: "taji-orderflow.footprint", params: {}, visible: true }])), b: stack({ kind: "ticket" }) } },
        },
      },
    },
  ],
  active: 0,
  tools: [],
  customs: [],
  alerts: [],
  watchlist: [],
  watchlists: { columns: [] },
  playbooks: [],
};

/** Why pane `id` does not show content, else `true`: its kernel state, a needs line, a failed body, a legend fault, a chart with no bars. */
export const drawn = (page: Page, id: number, kind: string) =>
  page.evaluate(
    ([id, kind]) => {
      const pane = document.querySelector(`[data-eid="pane"][data-pane-id="${id}"]`);
      if (!pane) return "no such pane in the page";
      const state = pane.getAttribute("data-state");
      if (state === "no_data" || state === "not_built") return `state ${state}: ${pane.textContent?.trim().slice(0, 160)}`;
      const needs = pane.querySelector('[data-eid="pane.state"]');
      if (needs) return `needs: ${needs.textContent?.trim()}`;
      const failed = pane.querySelector('[data-eid="root.failed"]');
      if (failed) return `failed: ${failed.textContent?.trim()}`;
      // A legend row's fault key: a layer or binding that errored or needs a link.
      const fault = pane.querySelector(".lg-fault");
      if (fault) return `${fault.getAttribute("aria-label")}: ${fault.getAttribute("data-tip")}`;
      if (kind === "chart") {
        const bars = Number(pane.querySelector("[data-bars]")?.getAttribute("data-bars") ?? 0);
        if (!(bars > 0)) return "a chart with no bars";
      }
      return (pane.textContent ?? "").trim() !== "" || pane.querySelector("canvas") !== null ? true : "an empty pane";
    },
    [String(id), kind] as const,
  );

export async function ch1(film: Film) {
  const { page, see, read } = film;

  film.step("ui/sources");
  const sources = { desk: film.desk, items: TOOLS.map((tool, image) => ({ ...tool, image })) };
  const images = TOOLS.map((tool) => SHOTS[tool.name as keyof typeof SHOTS]);
  const cards = async () => {
    await film.working("ui/sources");
    await see("the working card to show the five sources, each its screenshot", async () => {
      const shown = await page.locator('[data-eid="agent.sources"] [data-eid="agent.source"]').evaluateAll((all) =>
        all.map((one) => ({ name: one.querySelector("strong")?.textContent ?? "", image: one.querySelector("img")?.getAttribute("src")?.startsWith("data:image/") ?? false })),
      );
      const names = shown.map((one) => one.name).join(", ");
      if (names !== TOOLS.map((tool) => tool.name).join(", ")) return `source cards [${names}]`;
      const bare = shown.filter((one) => !one.image).map((one) => one.name);
      return bare.length === 0 ? true : `no screenshot on ${bare.join(", ")}`;
    });
  };
  await act("Can these five be one desk?", [{ route: "verb/ui/sources", body: sources }], { images, during: cards });
  await see("ui/sources to read back the five tools on the desk", async () => {
    const held = await read<ToolSources>("ui/sources");
    const names = held.items.map((item) => item.name).join(", ");
    return held.desk === film.desk && names === TOOLS.map((tool) => tool.name).join(", ") ? true : `desk ${held.desk}, items [${names}]`;
  });

  film.step("desks/new");
  const [founded] = await act("Build that desk.", [{ route: "verb/desks/new", body: { name: "My Desk", recipe: RECIPE } }], { during: () => film.working("desks/new") });
  const desk = (founded!.body as { desk?: string | null } | null)?.desk;
  if (!desk) {
    await see("desks/new to build a desk", async () => `answer ${founded!.status} ${JSON.stringify(founded!.body).slice(0, 300)}`);
    return;
  }
  film.desk = desk;
  const layout = await read<Arrangement>(`desk/${desk}/layout`);
  for (const pane of layout.panes) {
    film.step(`pane ${pane.paneId} ${pane.kind}`);
    await see(`pane ${pane.paneId} (${pane.kind}) to draw its content`, () => drawn(page, pane.paneId, pane.kind));
  }

  film.step("ui/takeaway");
  const ids = layout.panes.map((pane) => pane.paneId);
  const takeaway = {
    desk,
    tally: `${TOOLS.length} tools · 1 desk`,
    headline: `Five tools, one desk: **${ids.length}** panes, every read checked.`,
    facts: [
      { tone: "ink", label: "Read", value: "**10** parts across 5 screenshots", to: [], bars: [], note: false, sketch: null },
      { tone: "up", label: "Built", value: `**${ids.length}** panes`, to: ids.slice(0, 3).map((pane) => ({ pane, price: null })), bars: [], note: false, sketch: null },
    ],
    next: "Next: what it needs to read.",
    spotlight: ids,
    asks: [],
    aside: null,
  };
  await act("What did you build?", [{ route: "verb/ui/takeaway", body: takeaway }]);
  await see("agent.takeaway to show the headline", async () => {
    const card = page.locator('[data-eid="agent.takeaway"]');
    if ((await card.count()) === 0) return "no agent.takeaway";
    const text = (await card.first().textContent()) ?? "";
    return text.includes("Five tools, one desk") ? true : `agent.takeaway reads "${text.slice(0, 120)}"`;
  });
}
