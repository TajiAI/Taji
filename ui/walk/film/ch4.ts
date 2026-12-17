// Chapter 4, "Measured in the open": on ch3's desk the agent reads the chart's indicators, runs the call-wall study on FAKEGAP
// (`study.ts`), shows it on ch3's card in its script's place, and draws its bands and fan on a FAKEGAP 5m chart, the study's symbol
// (FAKE's chart, ch3's, holds FAKE's chain). Asserts the card draws its head, Distribution, Most similar days and Like today, the
// bands and fan draw over `get/taji.paths`, and Levels' planted call wall reads tested; while each call runs, the working card
// and, where the call names a pane, the attention rim on it.
import type { Page } from "playwright-core";
import type { components } from "@taji/wire";
import { act } from "./agent";
import { drawn } from "./ch1";
import { PLANTED } from "./ch3";
import type { Film } from "./run";
import { callWall } from "./study";

type Arrangement = components["schemas"]["Arrangement"];
type Badge = components["schemas"]["Badge"];

const GAP = "equity:FAKEGAP";
/** The whole card's figures: its head, Distribution, Most similar days and Like today. */
const FIGURES = ["stock.card.head", "stock.card.distribution", "stock.card.near", "stock.card.like"];

/** Each of `FIGURES` pane `id` lacks, with its said or pending line, else `true`. */
const figured = (page: Page, id: number) =>
  page.evaluate(
    ([id, figures]) => {
      const pane = document.querySelector(`[data-eid="pane"][data-pane-id="${id}"]`);
      if (!pane) return "no such pane in the page";
      const missing = figures.filter((eid) => !pane.querySelector(`[data-eid="${eid}"]`));
      if (missing.length === 0) return true;
      const said = pane.querySelector('[data-eid="stock.card.said"], [data-eid="stock.card.pending"], [data-eid="stock.card.empty"]');
      return `no ${missing.join(", ")}${said ? `; ${said.textContent?.trim().slice(0, 160)}` : ""}`;
    },
    [String(id), FIGURES] as const,
  );

/** Whether chart pane `id` draws bars, both layers' legend rows unfaulted and their tags. */
const fanned = (page: Page, id: number, labels: string[]) =>
  page.evaluate(
    ([id, labels]) => {
      const pane = document.querySelector(`[data-eid="pane"][data-pane-id="${id}"]`);
      if (!pane) return "no such pane in the page";
      const rows = [...pane.querySelectorAll(".legend .r[data-name]")];
      for (const label of labels) {
        const row = rows.find((one) => one.getAttribute("data-name")?.startsWith(label));
        if (!row) return `no legend row ${label}; rows: ${rows.map((one) => one.getAttribute("data-name")).join(", ") || "none"}`;
        const fault = row.querySelector(".lg-fault");
        if (fault) return `${label} ${fault.getAttribute("aria-label")}: ${fault.getAttribute("data-tip")}`;
      }
      const tags = pane.querySelectorAll('[data-eid="pane.layer.tag"]').length;
      return tags > 0 ? true : "no layer tag on the chart";
    },
    [String(id), labels] as const,
  );

export async function ch4(film: Film) {
  const { page, see, read } = film;
  const desk = film.desk;
  const layout = await read<Arrangement>(`desk/${desk}/layout`);
  const chart = layout.chart_pane_id;

  film.step("read indicators");
  if (chart !== null) await act("What is on my chart?", [{ route: `read/desk/${desk}/chart/${chart}/indicators` }], { during: () => film.working("read indicators", async () => chart) });

  film.step("studies/run");
  const study = await callWall(film);

  film.step("card");
  const card = layout.panes.find((pane) => pane.kind === "taji.card");
  if (await see("a taji.card pane on the layout (ch3 lays it)", async () => (card ? true : `panes: ${layout.panes.map((pane) => pane.kind).join(", ")}`))) {
    await act("Show the study on the card.", [{ route: `verb/desk/${desk}/layout/set_props`, body: { pane: card!.paneId, props: { study } } }], { during: () => film.working("layout/set_props", async () => card!.paneId) });
    await see("the card to draw its head, Distribution, Most similar days and Like today", () => figured(page, card!.paneId));
  }

  film.step("paths");
  const before = layout.panes.map((pane) => pane.paneId);
  const fresh = async () => (await read<Arrangement>(`desk/${desk}/layout`)).panes.find((pane) => !before.includes(pane.paneId))?.paneId ?? null;
  const [added] = await act("Put FAKEGAP beside it.", [{ route: `verb/desk/${desk}/layout/add_pane`, body: { kind: "chart", symbol: GAP, timeframe: "5m", anchor_pane_id: chart, position: "right" } }], {
    during: () => film.working("add_pane FAKEGAP chart", fresh),
  });
  const gap = (added!.body as { pane_ids?: number[] } | null)?.pane_ids?.[0];
  if (gap !== undefined) {
    for (const definition of ["taji.path_bands", "taji.path_fan"]) {
      await act("Draw where price went next.", [{ route: `verb/desk/${desk}/chart/${gap}/add_indicator`, body: { definition, params: { study } } }], { during: () => film.working(`add_indicator ${definition}`, async () => gap) });
    }
    await see("the bands and fan to draw over get/taji.paths on the FAKEGAP chart", async () => {
      const seen = await drawn(page, gap, "chart");
      const drew = seen === true ? await fanned(page, gap, ["Path bands", "Path fan"]) : seen;
      if (drew === true) return true;
      const served = await film.get(`taji.paths?symbols=${GAP}&study=${study}`).then(
        (rows) => `${rows.length} rows`,
        (e: Error) => e.message,
      );
      return `${drew}; get/taji.paths ${served}`;
    });
  }

  film.step("badge");
  const levels = layout.panes.find((pane) => pane.kind === "taji.levels");
  const ask = `desk/${desk}/badge?product=${PLANTED.product}&column=${PLANTED.column}`;
  await see(`Levels' ${PLANTED.label} to read tested`, async () => {
    const badge = await read<Badge>(ask);
    if (!badge.tested) return `read/${ask}: ${badge.text}`;
    if (!levels) return `the kernel's badge is tested (${badge.short}), but no taji.levels pane is on the layout (ch3 lays it)`;
    const shown = await page
      .locator(`[data-eid="pane"][data-pane-id="${levels.paneId}"] [data-eid="stock.levels.row"]`)
      .filter({ hasText: PLANTED.label })
      .locator(".badge")
      .first()
      .textContent({ timeout: 1000 })
      .catch(() => null);
    return shown === badge.short ? true : `the row's badge reads ${JSON.stringify(shown)}, the kernel's ${badge.short}`;
  });
}
