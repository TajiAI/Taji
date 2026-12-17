// Chapter 3, "Evolve your trading": on the desk ch1 left (alone, the active one) the agent opens a layout over FAKE, adds Strikes,
// today's tape, a card, Order flow and Levels (`ui/mock/app/siteLevels.ts`, FAKE in NQ's place), writes and checks the card's
// script and shows it on the card, and adds the book's heatmap and the GEX walls to the chart. Asserts each pane draws its
// content, the heatmap draws a raster and the walls draw their tags from FAKE's chain; while each call runs, the working card
// and, where the call names a pane (the one it adds, sets or charts on), the attention rim on it.
import type { Page } from "playwright-core";
import type { components } from "@taji/wire";
import type { CalendarProps } from "../../../plugins/calendar/ui/Today";
import type { LevelsProps } from "../../../plugins/stock/ui/Levels";
import type { ProfileProps } from "../../../plugins/stock/ui/Profile";
import type { TableProps } from "../../../plugins/stock/ui/Table";
import { SOURCE } from "../../mock/app/site/zones";
import { CARD_PROPS } from "../../mock/app/siteLevels";
import { act } from "./agent";
import { drawn } from "./ch1";
import type { Film } from "./run";

type Arrangement = components["schemas"]["Arrangement"];
type Layouts = components["schemas"]["Layouts"];

const FAKE = "equity:FAKE";
/** The planted call wall the ch4 study tests on FAKEGAP: `fake.levels` stands in for `taji-gex.levels` there. */
export const PLANTED = { label: "Planted call wall", tone: "up", product: "fake.levels", column: "call_wall" } as const;

/** A price column's Arrow decimal is `film.get`'s unscaled integer, at the wire's scale of 10. */
const PRICE_SCALE = 1e10;

const strikes = {
  source: { product: "taji-gex.strikes", words: { symbols: FAKE } },
  columns: ["puts", "calls"],
  marks: {
    product: "taji-gex.levels",
    words: { symbols: FAKE },
    columns: [{ column: "call_wall" }, { column: "flip", label: "flip" }, { column: "put_wall" }],
    foot: { column: "net", label: "Net GEX", format: "dollars" },
    aside: { column: "same_day", label: "0DTE", format: "dollars" },
  },
  line: { product: "taji-gex.curve", words: { symbols: FAKE }, column: "value" },
  title: "Strikes · gamma",
} satisfies ProfileProps;
const tape = { view: "today", symbols: [FAKE], regime: { product: "taji-gex.levels", words: { symbols: FAKE }, column: "net" }, title: "Today's tape" } satisfies CalendarProps;
/** FAKE's three prints are 10 to 30 lots: the film's 350 floor would leave the table empty. */
const flow = {
  source: { product: "taji-orderflow.prints", words: { limit: "20", min_size: "10", symbols: FAKE } },
  columns: [
    { column: "ts_utc", label: "Large prints", format: "time" },
    { column: "size", label: "size" },
    { column: "price", label: "price", format: "price" },
  ],
  sort: { column: "ts_utc", dir: "desc" },
  line: { product: "taji-orderflow.delta", words: { symbols: FAKE }, column: "delta" },
  title: "Order flow · cumulative delta",
} satisfies TableProps;
const levels = (chart: number) =>
  ({
    chart,
    levels: [
      { label: "Call wall", tone: "up", product: "taji-gex.levels", column: "call_wall" },
      { label: "Prior day high", tone: "muted", product: "taji.sessions", column: "prior_high" },
      { label: "Gamma flip", tone: "accent", product: "taji-gex.levels", column: "flip" },
      { label: "Put wall", tone: "down", product: "taji-gex.levels", column: "put_wall" },
      PLANTED,
    ],
    title: "Levels · distance",
  }) satisfies LevelsProps;

/** `drawn`, then a stock pane's own words for no content: a refusal, an unserved read, an empty or a pending line, a table of no
 *  rows, a level unpriced. */
const shows = async (page: Page, id: number, kind: string) => {
  const seen = await drawn(page, id, kind);
  if (seen !== true) return seen;
  return page.evaluate((id) => {
    const pane = document.querySelector(`[data-eid="pane"][data-pane-id="${id}"]`)!;
    // A live region stays in the page while silent: only one saying something counts.
    const said = [...pane.querySelectorAll(':is([role="alert"], .unserved, [data-eid$=".empty"], [data-eid$=".pending"], .pending-line)')].find((el) => el.textContent?.trim());
    if (said) return `${said.getAttribute("data-eid") ?? said.className}: ${said.textContent?.trim().slice(0, 160)}`;
    const head = pane.querySelector('[data-eid="stock.table.head"]')?.textContent ?? "";
    if (/^0 rows/.test(head)) return `stock.table.head: ${head}`;
    const unpriced = [...pane.querySelectorAll('[data-eid="stock.levels.row"]')].filter((row) => row.querySelector('[data-eid="stock.levels.distance"]')?.textContent === "—");
    return unpriced.length === 0 ? true : `levels unpriced: ${unpriced.map((row) => row.querySelector("th")?.textContent).join(", ")}`;
  }, String(id));
};

/** The chart pane's legend row named `label`: its binding id and fault, or why there is none. */
const legendRow = (page: Page, chart: number, label: string) =>
  page.evaluate(
    ([chart, label]) => {
      const pane = document.querySelector(`[data-eid="pane"][data-pane-id="${chart}"]`);
      const row = [...(pane?.querySelectorAll(".legend .r[data-id]") ?? [])].find((one) => one.getAttribute("data-name")?.startsWith(label));
      if (!row) return { id: null, fault: `no legend row ${label}; rows: ${[...(pane?.querySelectorAll(".legend .r[data-name]") ?? [])].map((one) => one.getAttribute("data-name")).join(", ") || "none"}` };
      const fault = row.querySelector(".lg-fault");
      return { id: row.getAttribute("data-id"), fault: fault ? `${fault.getAttribute("aria-label")}: ${fault.getAttribute("data-tip")}` : row.getAttribute("data-layer-error") };
    },
    [String(chart), label] as const,
  );

export async function ch3(film: Film) {
  const { page, see, read } = film;
  const desk = film.desk;

  film.step("layouts/add");
  const [added] = await act("Set up FAKE for day trading.", [{ route: `verb/desk/${desk}/layouts/add`, body: { name: "FAKE day trading", preset: null } }], { during: () => film.working("layouts/add") });
  const id = (added!.body as { id?: number } | null)?.id;
  const opened = await see("layouts/add to open the layout, active", async () => {
    const active = (await read<Layouts>(`desk/${desk}/layouts`)).find((one) => one.active);
    return id !== undefined && active?.id === id ? true : `answer ${added!.status}, active layout ${JSON.stringify(active)}`;
  });
  if (!opened) return;
  const chart = (await read<Arrangement>(`desk/${desk}/layout`)).chart_pane_id;
  if (chart === null) {
    await see("the new layout to hold a chart", async () => "chart_pane_id null");
    return;
  }

  const add = async (name: string, body: Record<string, unknown>) => {
    film.step(`add_pane ${name}`);
    const before = (await read<Arrangement>(`desk/${desk}/layout`)).panes.map((pane) => pane.paneId);
    const added = async () => (await read<Arrangement>(`desk/${desk}/layout`)).panes.find((pane) => !before.includes(pane.paneId))?.paneId ?? null;
    const [answer] = await act(`Add ${name} to the layout.`, [{ route: `verb/desk/${desk}/layout/add_pane`, body }], { during: () => film.working(`add_pane ${name}`, added) });
    return (answer!.body as { pane_ids?: number[] } | null)?.pane_ids?.[0] ?? null;
  };
  const strikesPane = await add("Strikes", { kind: "taji.profile", anchor_pane_id: chart, position: "right", props: strikes });
  await add("tape", { kind: "calendar", anchor_pane_id: strikesPane, position: "below", props: tape });
  const card = await add("card", { kind: "taji.card", anchor_pane_id: chart, position: "below" });
  const flowPane = await add("Order flow", { kind: "taji.table", anchor_pane_id: card, position: "right", props: flow });
  await add("Levels", { kind: "taji.levels", anchor_pane_id: flowPane, position: "right", props: levels(chart) });

  film.step("indicators/write");
  const [written] = await act("Write me session zones.", [{ route: `verb/desk/${desk}/indicators/write`, body: { name: "session_zones", source: SOURCE } }], { during: () => film.working("indicators/write") });
  if (written!.status < 400) {
    const definition = (written!.body as { definition?: string }).definition;
    await see(`indicators/write to store ${CARD_PROPS.indicator}`, async () => (definition === CARD_PROPS.indicator ? true : `definition ${definition}`));
  }
  film.step("indicators/check");
  const [checked] = await act("Does the script compile?", [{ route: `verb/desk/${desk}/indicators/check`, body: { source: SOURCE } }], { during: () => film.working("indicators/check") });
  if (checked!.status < 400) {
    const { errors } = checked!.body as components["schemas"]["IndicatorChecked"];
    await see("indicators/check to compile the script", async () => (errors.length === 0 ? true : errors.map((one) => `${one.line}:${one.column} ${one.message}`).join("; ")));
  }
  film.step("layout/set_props");
  if (card !== null) await act("Show it on the card.", [{ route: `verb/desk/${desk}/layout/set_props`, body: { pane: card, props: CARD_PROPS } }], { during: () => film.working("layout/set_props", async () => card) });

  film.step("add_indicator taji-orderflow.liquidity");
  await act("Show the book's liquidity.", [{ route: `verb/desk/${desk}/chart/${chart}/add_indicator`, body: { definition: "taji-orderflow.liquidity", params: {} } }], {
    during: () => film.working("add_indicator taji-orderflow.liquidity", async () => chart),
  });
  await see("the heatmap to draw a raster on the chart", async () => {
    const row = await legendRow(page, chart, "Liquidity");
    if (row.id === null || row.fault) return row.fault ?? "a legend row with no id";
    const shapes = (await page.locator(`[data-eid="pane"][data-pane-id="${chart}"] canvas[data-layer-shapes]`).first().getAttribute("data-layer-shapes", { timeout: 1000 }).catch(() => null)) ?? "";
    const share = Number(new RegExp(`${row.id}:raster:\\d+x\\d+:([\\d.]+)`).exec(shapes)?.[1] ?? 0);
    return share > 0 ? true : `data-layer-shapes "${shapes}"`;
  });

  film.step("add_indicator taji-gex.walls");
  await act("Where are the gamma walls?", [{ route: `verb/desk/${desk}/chart/${chart}/add_indicator`, body: { definition: "taji-gex.walls", params: {} } }], { during: () => film.working("add_indicator taji-gex.walls", async () => chart) });
  await see("each wall inside the chart's price range to draw its tag, one at least, from FAKE's chain", async () => {
    const row = await legendRow(page, chart, "GEX levels");
    if (row.id === null || row.fault) return row.fault ?? "a legend row with no id";
    const pane = page.locator(`[data-eid="pane"][data-pane-id="${chart}"]`);
    const tags = await pane.locator('[data-eid="pane.layer.tag"]').allTextContents();
    const axis = await pane.locator(".axis-p").boundingBox();
    const ticks = await pane.locator(".axis-p .tk").evaluateAll((all) =>
      all.map((tick) => {
        const box = tick.getBoundingClientRect();
        return { y: box.top + box.height / 2, price: Number(tick.textContent!.replace(/,/g, "")) };
      }),
    );
    const served = (await film.get(`taji-gex.levels?symbols=${FAKE}`)).at(-1);
    const [a, b] = [ticks[0], ticks.at(-1)];
    if (!served || !axis || !a || !b || a.y === b.y) return `served row ${JSON.stringify(served)}; axis ticks [${ticks.map((tick) => tick.price).join(", ")}]`;
    // The plot reaches past its outer ticks: the scale, off two of them, at the price axis's top and bottom edges.
    const priceAt = (y: number) => a.price + ((y - a.y) * (b.price - a.price)) / (b.y - a.y);
    const [low, high] = [priceAt(axis.y + axis.height), priceAt(axis.y)];
    const inside = (["call_wall", "put_wall"] as const).flatMap((column) => {
      const price = served[column] === null || served[column] === undefined ? null : Number(served[column]) / PRICE_SCALE;
      return price !== null && price >= low && price <= high ? [{ column, price }] : [];
    });
    const missing = inside.filter(({ price }) => !tags.some((tag) => tag.endsWith(price.toFixed(2))));
    if (inside.length > 0 && missing.length === 0) return true;
    return `walls in ${low}-${high}: ${inside.map((wall) => `${wall.column} ${wall.price}`).join(", ") || "none"}; tags [${tags.join(", ")}]; served call_wall ${served.call_wall} put_wall ${served.put_wall} (unscaled)`;
  });

  const layout = await read<Arrangement>(`desk/${desk}/layout`);
  for (const pane of layout.panes) {
    film.step(`pane ${pane.paneId} ${pane.kind}`);
    await see(`pane ${pane.paneId} (${pane.kind}) to draw its content`, () => shows(page, pane.paneId, pane.kind));
  }
}
