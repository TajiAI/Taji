// Chapter 5, "Understand your edge": on the call-wall study (`study.ts`) the agent lays four of its card's parts as panes in a
// layout of its own (Distribution, Like today, Most similar days, What moves the odds), posts its verdict with two asks, the first of which is
// pressed in the page, then posts the explanation and asks for a recount. Asserts each part draws, each takeaway shows, the
// pressed ask posts `agent/prompt` to the chat that posted the card, the card gives way to the asked turn, the desk's chat keeps the ask, and
// the recount runs to done; while each call but a takeaway runs, the working card, and the rim on each part as it is laid.
import type { Page } from "playwright-core";
import type { components } from "@taji/wire";
import { act } from "./agent";
import { drawn } from "./ch1";
import type { Film } from "./run";
import { callWall } from "./study";

type Arrangement = components["schemas"]["Arrangement"];
type StudyRun = components["schemas"]["StudyRun"];
type Only = components["schemas"]["Only"];

/** The film's asks (`ui/mock/app/siteEdge.ts` `SPLITTING`): the first is pressed. */
const ASKS = ["What's positive gamma, and the call wall?", "Try 15 minutes"];

/** `drawn`, then the part's own words for no content: a said, pending or empty line. */
const part = async (page: Page, id: number) => {
  const seen = await drawn(page, id, "taji.card");
  if (seen !== true) return seen;
  return page.evaluate((id) => {
    const pane = document.querySelector(`[data-eid="pane"][data-pane-id="${id}"]`)!;
    const said = pane.querySelector('[data-eid="stock.card.said"], [data-eid="stock.card.pending"], [data-eid="stock.card.empty"], .stock-empty');
    if (said) return `${said.getAttribute("data-eid") ?? said.className}: ${said.textContent?.trim().slice(0, 160)}`;
    return pane.querySelector('[data-eid="stock.card"]') ? true : "no stock.card";
  }, String(id));
};

/** Whether `agent.takeaway` shows `words`. */
const showing = (page: Page, words: string) => async () => {
  const card = page.locator('[data-eid="agent.takeaway"]');
  if ((await card.count()) === 0) return "no agent.takeaway";
  const text = (await card.first().textContent()) ?? "";
  return text.includes(words) ? true : `agent.takeaway reads "${text.slice(0, 120)}"`;
};

const fact = (tone: string, label: string, value: string, to: { pane: number; price: number | null }[] = []) => ({ tone, label, value, to, bars: [], note: false, sketch: null });

export async function ch5(film: Film) {
  const { page, see, read } = film;
  const study = await callWall(film);
  const desk = film.desk;

  // The parts get a layout of their own, so the run's earlier panes leave them room.
  film.step("layouts/add");
  const [opened] = await act("Show me my edge.", [{ route: `verb/desk/${desk}/layouts/add`, body: { name: "Edge", preset: null } }], { during: () => film.working("layouts/add") });
  const chart = (await read<Arrangement>(`desk/${desk}/layout`)).chart_pane_id;
  if (!(await see("layouts/add to open a layout with a chart", async () => (opened!.status === 200 && chart !== null ? true : `answer ${opened!.status}, chart ${chart}`))) || chart === null) return;

  // Beside the chart, Distribution over Like today; under it, Most similar days beside What moves the odds.
  const parts: [string, string, number | null, string][] = [
    ["distribution", "Distribution", chart, "right"],
    ["today", "Like today", null, "below"],
    ["near", "Most similar days", chart, "below"],
    ["splits", "What moves the odds", null, "right"],
  ];
  const ids: number[] = [];
  let anchor = chart;
  for (const [name, label, on, position] of parts) {
    film.step(`add_pane ${name}`);
    const before = (await read<Arrangement>(`desk/${desk}/layout`)).panes.map((pane) => pane.paneId);
    const fresh = async () => (await read<Arrangement>(`desk/${desk}/layout`)).panes.find((pane) => !before.includes(pane.paneId))?.paneId ?? null;
    const [added] = await act(`Show ${label}.`, [{ route: `verb/desk/${desk}/layout/add_pane`, body: { kind: "taji.card", anchor_pane_id: on ?? anchor, position, props: { study, part: name } } }], {
      during: () => film.working(`add_pane ${name}`, fresh),
    });
    const id = (added!.body as { pane_ids?: number[] } | null)?.pane_ids?.[0];
    if (id === undefined) {
      await see(`add_pane ${name} to lay a pane`, async () => `answer ${added!.status} ${JSON.stringify(added!.body).slice(0, 300)}`);
      continue;
    }
    ids.push(id);
    anchor = id;
    await see(`the ${label} part (pane ${id}) to draw`, () => part(page, id));
  }

  // A turn whose one call posts the takeaway draws no working card: none before its first call, the card once posted
  // (`ui/src/agent/takeaway/Takeaway.tsx` `working`), as ch1's takeaway.
  film.step("ui/takeaway verdict");
  const run = await read<StudyRun>(`desk/${desk}/studies/${study}`);
  const near = (run.card as { near?: { days: unknown[] } | null } | null)?.near?.days.length ?? 0;
  await act("What's the verdict?", [
    {
      route: "verb/ui/takeaway",
      body: {
        desk,
        tally: `${near} days · 1 split matters`,
        headline: "Most days like today turned back at the wall.",
        facts: [fact("ink", `${near} nearest`, "Side by side in **Most similar days**", ids.slice(2, 3).map((pane) => ({ pane, price: null })))],
        next: null,
        spotlight: ids,
        asks: ASKS,
        aside: null,
      },
    },
  ]);
  await see("the verdict to show", showing(page, "Most days like today"));

  film.step("press ask");
  const ask = page.locator('[data-eid="agent.takeaway.ask"]', { hasText: ASKS[0]! });
  if (await see("the verdict's asks to draw", async () => ((await ask.count()) > 0 ? true : `${await page.locator('[data-eid="agent.takeaway.ask"]').count()} asks`))) {
    const prompted = page.waitForResponse((response) => new URL(response.url()).pathname === "/verb/agent/prompt", { timeout: 10_000 }).catch(() => null);
    await ask.first().click();
    const answer = await prompted;
    await see("the ask to post agent/prompt to the card's chat", async () => (answer === null ? "no agent/prompt posted" : answer.status() < 300 ? true : `agent/prompt ${answer.status()}`));
    await see("the verdict to give way to the asked turn", async () => ((await page.locator('[data-eid="agent.takeaway"]').count()) === 0 ? true : "agent.takeaway still drawn"));
    // A turn of words alone draws no working card (`Thread.tsx` draws one with a row: a plan entry or the newest tool call,
    // `turn.ts` `rowOf`), so the ask is read where the desk's chat keeps it, written at the turn's end.
    await see("the desk's chat to keep the person's ask", async () => {
      const kept = await read<{ desk: string; snippet: string }[]>(`agent/search?q=${encodeURIComponent(ASKS[0]!)}`);
      return kept.some((one) => one.desk === desk) ? true : `agent/search: ${JSON.stringify(kept).slice(0, 200)}`;
    });
  }

  film.step("ui/takeaway explanation");
  await act("Why did the wall hold?", [
    {
      route: "verb/ui/takeaway",
      body: {
        desk,
        tally: "2 ideas · from your desk",
        headline: "Why the wall held: dealers here hedge **against** the move.",
        facts: [
          { ...fact("up", "Positive gamma", "Dealers sell rallies and buy dips, so moves stall.", ids.slice(3).map((pane) => ({ pane, price: null }))), note: true, sketch: { path: [0, 19, -18, 13, -12, 8, -6, 4, -2, 1], level: null } },
          fact("accent", "Call wall", "Most call gamma. Hedging pushes back hardest here.", [{ pane: chart, price: null }]),
        ],
        next: null,
        spotlight: [chart, ...ids.slice(3)],
        asks: ["Positive-gamma days, alert me at the wall"],
        aside: null,
      },
    },
  ]);
  await see("the explanation to show", showing(page, "Why the wall held"));

  film.step("recount");
  // The ask is positive-gamma days: the study's own spec narrowed by `only` on its positive-gamma split's feature and figure.
  const splits = (run.spec?.splits ?? []) as { of: Only["of"]; above: number; as?: string[] | null }[];
  const gamma = splits.find((one) => one.as?.[0] === "Positive gamma");
  if (!(await see("the study's spec to carry a Positive gamma split", async () => (gamma ? true : `splits ${JSON.stringify(splits).slice(0, 200)}`)))) return;
  const narrowed = { ...run.spec, only: [{ of: gamma!.of, above: gamma!.above, holds: true }] };
  const [recounted] = await act("Only the positive-gamma days?", [{ route: `verb/desk/${desk}/studies/run`, body: narrowed }], { during: () => film.working("studies/run recount") });
  const id = (recounted!.body as { id?: string } | null)?.id;
  await see("the recount to run to done", async () => {
    if (!id) return `studies/run answered ${recounted!.status} ${JSON.stringify(recounted!.body).slice(0, 300)}`;
    const again = await read<StudyRun>(`desk/${desk}/studies/${id}`);
    return again.state === "done" ? true : `state ${again.state}${again.reason ? `: ${again.reason}` : ""}`;
  });
  // The narrowed run's whole row counts what the earlier run's Positive gamma side counted (the card's "Positive gamma · 11 of 15").
  await see("the recount's n and hits to equal the study's Positive gamma side", async () => {
    if (!id) return "no recount id";
    const again = await read<StudyRun>(`desk/${desk}/studies/${id}`);
    const at = splits.indexOf(gamma!);
    const side = (run.card?.splits?.[at]?.rows ?? []).filter((row) => row.above)[0]?.all;
    const whole = again.card?.rows[0]?.all;
    if (!side || !whole) return `no row: side ${JSON.stringify(side)}, recount ${JSON.stringify(whole)}`;
    return whole.n === side.n && whole.hits === side.hits ? true : `recount ${whole.hits} of ${whole.n}, Positive gamma side ${side.hits} of ${side.n}`;
  });
}
