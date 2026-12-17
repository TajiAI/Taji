// Chapter 6, "The trade is still yours": the agent sets an alert on FAKE's price crossing its planted live call wall
// (`examples/headless/drift.rs` `live_levels`, crossed at `LIVE_CROSS`), compares a long over the call-wall study (`study.ts`)
// three ways, and stages it on the sim account with a bracket, naming the comparison, on a FAKE layout of its own. The page
// then opens the proposal card's Instrument and Route tables, drags the take pill and presses Submit. Asserts the alert
// fires, the comparison answers and is kept (the stage names it), the stage shows Proposed with its Submit chip and the
// proposal card, each row opens its table, the drag edits the draft's take, and the sent bracket reads Working or the place
// is refused on approvals; while each call runs, the working card. Once the watch is judged it binds `taji-orderflow`'s
// absorption on the chart, and at the end asserts the mark the fake's wall tape (`examples/headless/book.rs` `WALL`)
// leaves: stored and drawn. It runs on a kernel of its own (`run.ts` `WATCH_KERNEL`) laying `taji-orderflow` alone, which
// first spawns, starting the clock, at the binding: until then only `startClock` moves it, so the watch is judged before
// the crossing.
import type { Page, Response } from "playwright-core";
import type { components } from "@taji/wire";
import { act } from "./agent";
import type { Film } from "./run";
import { callWall } from "./study";

type Arrangement = components["schemas"]["Arrangement"];
type WatchRow = components["schemas"]["WatchRow"];
type IdeaCompare = components["schemas"]["IdeaCompare"];
type Bindings = components["schemas"]["Bindings"];

const FAKE = "equity:FAKE";
/** A long resting under FAKE's quote (`fake.rs` `QUOTE`: 101.10 × 101.20, above every bar), so its bracket sits among the
 *  chart's bars: a short must rest over the quote, above the chart's price range, its Submit chip outside the window. */
const [ENTRY, TAKE, STOP, SPOT] = ["100.20", "100.50", "99.95", "101.15"];
/** The absorption the wall tape marks: its four buys at the call wall summed, held by the sellers, past `min_volume`. */
const ABSORBED = { price: 100.5, side: -1, size: 890, threshold: 700 };
/** A price column's Arrow decimal is `film.get`'s unscaled integer, at the wire's scale of 10 (`ch3.ts` `PRICE_SCALE`). */
const PRICE_SCALE = 1e10;
/** Where the take pill is dragged to. */
const DRAGGED = 100.35;

/** Pixels per dollar down chart pane `pane`, off two of its order lines (`.ol`, each at the chart's y of its `data-price`). */
const scaleOf = (page: Page, pane: number) =>
  page.evaluate((pane) => {
    const lines = [...document.querySelectorAll(`[data-eid="pane"][data-pane-id="${pane}"] .ol[data-price]`)].map((line) => ({ y: line.getBoundingClientRect().top, p: Number(line.getAttribute("data-price")) }));
    const [a, b] = [lines[0], lines.find((line) => line.p !== lines[0]?.p)];
    return a && b ? (b.y - a.y) / (b.p - a.p) : `order lines [${lines.map((line) => line.p).join(", ")}]`;
  }, String(pane));

/** Whether a press at `at` lands on `eid`'s element in chart pane `pane`, else what covers it. */
const lands = (page: Page, pane: number, eid: string, at: [number, number]) =>
  page.evaluate(
    ({ pane, eid, at }) => {
      const hit = document.elementFromPoint(at[0], at[1]);
      if (hit?.closest(`[data-eid="${eid}"]`)?.closest(`[data-eid="pane"][data-pane-id="${pane}"]`)) return true;
      return `${eid} at ${at.map(Math.round).join(",")} is under ${hit ? `${hit.tagName.toLowerCase()}${hit.getAttribute("data-eid") ? `[data-eid=${hit.getAttribute("data-eid")}]` : ""}.${hit.className}` : "nothing"}`;
    },
    { pane: String(pane), eid, at },
  );

/** Presses `eid` and sees `opened` drawn. */
async function opens(film: Film, eid: string, opened: string) {
  const row = film.page.locator(`[data-eid="${eid}"]`);
  if (!(await film.see(`${eid} on the proposal card, enabled`, async () => ((await row.count()) === 0 ? `no ${eid}` : (await row.first().isEnabled()) ? true : `${eid} disabled: ${await row.first().getAttribute("data-tip")}`)))) return;
  await row.first().click();
  await film.see(`${eid} to open ${opened}`, async () => ((await film.page.locator(`[data-eid="${opened}"]`).count()) > 0 ? true : `no ${opened}`));
}

export async function ch6(film: Film) {
  const { page, see, read } = film;
  const study = await callWall(film);
  const desk = film.desk;

  // The trade gets a layout of its own, as the film's chart is wide: on ch5's crowded layout the chart's legend covers the
  // take pill and its hover controls the Submit chip.
  film.step("layouts/add");
  const [opened] = await act("Set up the trade.", [{ route: `verb/desk/${desk}/layouts/add`, body: { name: "FAKE trade", preset: null } }], { during: () => film.working("layouts/add") });
  const layout = await read<Arrangement>(`desk/${desk}/layout`);
  const chart = layout.chart_pane_id;
  if (!(await see("layouts/add to open a layout with a chart", async () => (opened!.status === 200 && chart !== null ? true : `answer ${opened!.status}, chart ${chart}`)))) return;
  // A new layout's chart is on the focused chart's symbol (`wire/mod.rs` `layouts/add`): FAKEGAP here.
  film.step("chart FAKE");
  await act(
    "Chart FAKE at one minute.",
    [
      { route: `verb/desk/${desk}/chart/${chart}/set_symbol`, body: { symbol: FAKE } },
      { route: `verb/desk/${desk}/chart/${chart}/set_timeframe`, body: { timeframe: "1m" } },
    ],
    { during: () => film.working("set_symbol FAKE", async () => chart) },
  );
  const pane = page.locator(`[data-eid="pane"][data-pane-id="${chart}"]`);

  film.step("watches/add");
  const [added] = await act("Alert me at the call wall.", [
    {
      route: `verb/desk/${desk}/watches/add`,
      body: { symbol: FAKE, when: "crosses", of: "price", price: { product: { name: "fake.levels", column: "call_wall" } }, interval: "1m", session: "regular" },
    },
  ], { during: () => film.working("watches/add") });
  const watch = (added!.body as { id?: string } | null)?.id;
  await see("the watch judged on the session's first row", async () => {
    const row = (await read<WatchRow[]>(`desk/${desk}/watches`)).find((one) => one.id === watch);
    return row?.level != null ? true : `level ${JSON.stringify(row?.level)}`;
  });

  film.step("add_indicator taji-orderflow.absorption");
  await act("Show where the wall absorbs.", [{ route: `verb/desk/${desk}/chart/${chart}/add_indicator`, body: { definition: "taji-orderflow.absorption", params: { min_volume: ABSORBED.threshold } } }], {
    during: () => film.working("add_indicator taji-orderflow.absorption", async () => chart),
  });

  await film.startClock();
  // A 1m watch fires on the minute the planted row is knowable by (`tests/headless/generative.rs` `product_alert`): here
  // when that bar closes, about a minute after the clock starts, so this step waits 90 s.
  await see("the alert to fire on FAKE's price crossing its call wall", async () => {
    if (!watch) return `watches/add answered ${added!.status} ${JSON.stringify(added!.body).slice(0, 300)}`;
    const row = (await read<WatchRow[]>(`desk/${desk}/watches`)).find((one) => one.id === watch);
    if (!row) return `no watch ${watch}`;
    if (row.fires.length === 0) return `state ${row.state}, level ${JSON.stringify(row.level)}, ${row.waiting ?? row.refused ?? "no fire"}`;
    return (await page.locator('[data-eid="alert.toast"]').count()) > 0 ? true : "fired, but no alert.toast";
  }, 90_000);

  film.step("instruments/compare");
  const [compared] = await act("Which way should I go long?", [
    {
      route: `verb/desk/${desk}/instruments/compare`,
      body: {
        study,
        split: null,
        side: "buy",
        entry: ENTRY,
        stop: STOP,
        take: TAKE,
        candidates: [
          { kind: "item", symbol: FAKE, qty: "1", price: ENTRY },
          { kind: "item", symbol: "equity:FAKEGAP", qty: "100", price: "100" },
          { kind: "event", label: "Event · FAKEGAP over 100.5 at close ×100" },
        ],
      },
    },
  ], { during: () => film.working("instruments/compare") });
  const made = compared!.body as IdeaCompare | null;
  await see("instruments/compare to answer a row per candidate", async () =>
    compared!.status === 200 && made?.rows.length === 3 ? true : `answer ${compared!.status} ${JSON.stringify(compared!.body).slice(0, 300)}`,
  );
  // `compare.rs` `basis()`: the exits are judged on each bar's low and high.
  await see("instruments/compare's basis to say its exits are judged on each bar's low and high", async () =>
    made?.basis.includes("judged on each bar's low and high") ? true : `basis "${made?.basis}"`,
  );

  film.step("draft/stage");
  const account = (await read<{ accounts: { id: string; brokerage: string; bound: boolean }[] }>("link")).accounts.find((row) => row.brokerage === "sim" && row.bound)?.id;
  if (!(await see("a bound sim account", async () => (account ? true : "none in read/link")))) return;
  const [staged] = await act("Stage it with a bracket.", [
    {
      route: `verb/trading/${account}/draft/stage`,
      body: { symbol: FAKE, side: "buy", qty: 1, price: ENTRY, spot: SPOT, order_type: "limit", pairs: [{ take: TAKE, stop: STOP }], compare: made?.id ?? null },
    },
  ], { during: () => film.working("draft/stage") });
  if (!(await see("draft/stage to seat the draft, naming the kept comparison", async () => (staged!.status === 200 ? true : `answer ${staged!.status} ${JSON.stringify(staged!.body).slice(0, 300)}`)))) return;
  await see("the chart to show the draft Proposed with a Submit chip", async () => {
    const entry = (await pane.locator('[data-eid="ch.pill.entry"]').allTextContents()).join(" | ");
    const side = (await pane.locator('[data-eid="ch.side"]').allTextContents()).join(" | ");
    return entry.includes("Proposed") && side.includes("Submit") ? true : `ch.pill.entry "${entry}", ch.side "${side}"`;
  });
  await see("the proposal card to show", async () => ((await page.locator('[data-eid="agent.proposal"][data-state="proposed"]').count()) > 0 ? true : "no proposed agent.proposal"));

  film.step("proposal rows");
  await opens(film, "agent.proposal.instrument", "agent.proposal.instruments");
  await opens(film, "agent.proposal.route", "agent.proposal.routes");
  // The film's Route pressed again shuts its table.
  await page.locator('[data-eid="agent.proposal.route"]').first().click({ timeout: 2000 }).catch(() => {});
  await see("agent.proposal.route pressed again to shut agent.proposal.routes", async () => ((await page.locator('[data-eid="agent.proposal.routes"]').count()) === 0 ? true : "agent.proposal.routes still open"));

  film.step("drag take");
  const before = await read<{ pairs: { take: string | null }[] }>(`trading/${account}/draft`);
  const pill = pane.locator('[data-eid="ch.pill.tp1"]');
  let grip: [number, number] = [0, 0];
  let to = 0;
  const found = await see("the take pill, uncovered, and the chart's price scale", async () => {
    const box = await pill.boundingBox();
    const scale = await scaleOf(page, chart!);
    const take = Number(before.pairs[0]?.take);
    if (!box || typeof scale === "string" || !Number.isFinite(take)) return `pill box ${JSON.stringify(box)}, scale ${scale}, take ${take}`;
    grip = [box.x + 12, box.y + box.height / 2];
    to = grip[1] + (DRAGGED - take) * scale;
    return lands(page, chart!, "ch.pill.tp1", grip);
  });
  if (found) {
    const edited = page.waitForResponse((response) => new URL(response.url()).pathname === `/verb/trading/${account}/draft/edit`, { timeout: 10_000 }).catch(() => null);
    await page.mouse.move(...grip);
    await page.mouse.down();
    await page.mouse.move(grip[0], to, { steps: 12 });
    await page.mouse.up();
    const answer = await edited;
    await see(`the drag to post draft/edit and move the take from ${before.pairs[0]?.take} to ${DRAGGED}`, async () => {
      if (answer === null) return "no draft/edit posted";
      if (answer.status() >= 300) return `draft/edit ${answer.status()}`;
      const take = (await read<{ pairs: { take: string | null }[] }>(`trading/${account}/draft`)).pairs[0]?.take;
      return Math.abs(Number(take) - DRAGGED) < 0.05 ? true : `take ${take}`;
    });
  }

  film.step("submit");
  const places: string[] = [];
  const heard = (response: Response) => {
    if (new URL(response.url()).pathname !== `/verb/trading/${account}/draft/place`) return;
    void response.json().then(
      (body: { error?: string; reason?: string }) => places.push(`${response.status()} ${body.error ?? ""} ${body.reason ?? ""}`.trim()),
      () => places.push(String(response.status())),
    );
  };
  page.on("response", heard);
  const side = pane.locator('[data-eid="ch.side"]');
  const window = page.viewportSize()!;
  const reachable = await see("the Submit chip inside the window, enabled and uncovered", async () => {
    if ((await side.count()) === 0) return "no ch.side";
    const at = await side.first().boundingBox();
    if (!at || at.y < 0 || at.y + at.height > window.height || at.x < 0 || at.x + at.width > window.width) return `ch.side at ${JSON.stringify(at)}`;
    if (!(await side.first().isEnabled())) return `ch.side disabled: ${await side.first().getAttribute("data-tip")}`;
    return lands(page, chart!, "ch.side", [at.x + at.width / 2, at.y + at.height / 2]);
  });
  if (reachable) {
    await side.first().click();
    await see("the bracket to read Working, or draft/place refused on approvals", async () => {
      // The chip asks first with One-click trading off (`orders.tsx` `sendStaged`), and again where Taji holds an exit the
      // row will not seat (409 `held_exits`, `HeldConfirm`): each is the person's press, as the page asks it.
      for (const eid of ["ch.confirm.send.send", "ch.confirm.held.send"]) {
        const ask = page.locator(`[data-eid="${eid}"]`);
        if ((await ask.count()) > 0 && (await ask.first().isEnabled())) await ask.first().click();
      }
      const working = await pane.locator('.ol[data-state="working"] [data-eid^="ch.pill.entry"]').allTextContents();
      if (working.some((text) => text.includes("Working"))) return true;
      if (places.at(-1)?.includes("approv")) return true;
      return `draft/place answers [${places.join("; ")}]; working entry pills [${working.join(" | ")}]`;
    });
  }
  page.off("response", heard);

  film.step("absorption");
  let binding: { id: string; query: string } | null = null;
  await see("the absorption binding on the chart, reading a product", async () => {
    const one = (await read<Bindings>(`desk/${desk}/chart/${chart}/indicators`)).find((row) => row.definition.id === "taji-orderflow.absorption");
    if (!one) return "no taji-orderflow.absorption binding";
    const reads = (await film.getMeta(`indicators?chart=desk/${desk}/chart/${chart}&binding=${one.id}`)).get("reads");
    const query = (JSON.parse(reads ?? "[]") as { query: string }[])[0]?.query;
    if (!query) return `reads ${reads}`;
    binding = { id: one.id, query };
    return true;
  });
  if (!binding) return;
  const { id, query } = binding;
  console.log(`  absorption binding ${id} reads taji-orderflow.absorption?${query}`);
  await see(`the stored absorption mark at ${ABSORBED.price}, side ${ABSORBED.side}, size ${ABSORBED.size}, threshold ${ABSORBED.threshold}`, async () => {
    const rows = (await film.get(`taji-orderflow.absorption?${query}`)).map((row) => ({ ts_ms: Number(row.ts_ms), price: Number(row.price) / PRICE_SCALE, side: Number(row.side), size: Number(row.size), threshold: Number(row.threshold) }));
    const mark = rows.find((row) => row.price === ABSORBED.price && row.side === ABSORBED.side && row.size === ABSORBED.size && row.threshold === ABSORBED.threshold);
    if (!mark) return `rows ${JSON.stringify(rows)}`;
    console.log(`  absorption mark ${JSON.stringify(mark)}`);
    return true;
  }, 60_000);
  await see("the absorption legend row unfaulted and its disc drawn", async () => {
    const row = await page.evaluate((chart) => {
      const row = [...document.querySelectorAll(`[data-eid="pane"][data-pane-id="${chart}"] .legend .r[data-id]`)].find((one) => one.getAttribute("data-name")?.startsWith("Absorption"));
      if (!row) return null;
      const fault = row.querySelector(".lg-fault");
      return { id: row.getAttribute("data-id"), fault: fault ? `${fault.getAttribute("aria-label")}: ${fault.getAttribute("data-tip")}` : row.getAttribute("data-layer-error") };
    }, String(chart));
    if (!row?.id || row.fault) return row?.fault ?? "no legend row Absorption";
    const shapes = (await pane.locator("canvas[data-layer-shapes]").first().getAttribute("data-layer-shapes", { timeout: 1000 }).catch(() => null)) ?? "";
    const circles = Number(new RegExp(`${row.id}:circles:(\\d+)`).exec(shapes)?.[1] ?? 0);
    return circles >= 1 ? true : `data-layer-shapes "${shapes}"`;
  }, 60_000);
}
