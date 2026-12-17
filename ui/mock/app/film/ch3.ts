// Chapter 3, "Evolve your trading", on the storyboard's clock: the ask typed, My Desk giving way to NQ day trading,
// the chart's layers arriving one by one and the trader's sketch leaving, the takeaway as Levels lands.
// The kernel strip reads each of the agent's desk writes as the kernel logs it.
import { SCENES } from "../scenes";
import { chartAs } from "../site";
import { said } from "../site";
import { CARD, CARD_PROPS, CHART, FLOW, LEVELS, LEVELS_ANSWER, LEVELS_PLAN, LEVELS_QUESTION, MACRO, STRIKES } from "../siteLevels";
import { building, changed } from "./ch1";
import { acted, agent, at, centre, chatOf, deskOf, film, framed, glide, landing, load, mark, page, present, send, spawn, takeawayOf, tween } from "./kit";

type Layer = { meta?: { definition?: string } };

/** `framed`, the nodes sent as one JSON string: Playwright's own encoding of an argument takes some 400 ms over the book's
 *  1.3 MB, a stall on film. */

export async function ch3() {
  const scene = (id: string) => SCENES.find((one) => one.id === id)!;
  const [asked, built] = [scene("site-tools-ask"), scene("site-tools-built")];
  const takeaway = takeawayOf(built);
  const landed = landing(5.9, takeaway);
  const { text } = asked.film!.composer!;
  const say = said(chatOf(asked.id));
  const act = (title: string) => acted(deskOf(asked.id), title);
  const turn = (...frames: Parameters<typeof agent>[1]) => agent(asked.id, frames);
  const layout = `desk/${deskOf(built.id)}/layout`;
  const chart = Object.keys(built.tree).find((path) => path.endsWith(`/chart/${CHART}/series`))!.replace(/\/series$/, "");
  const series = built.tree[`${chart}/series`] as { indicators: Layer[] };
  // My Desk's chart and its sketch, drawn on the new chart until the layers replace it.
  const sketch = Object.fromEntries(Object.entries(chartAs(asked.tree, CHART)).filter(([path]) => path.includes("/objects")));
  const layers = (...definitions: string[]) =>
    framed({ [`${chart}/series`]: { ...series, indicators: series.indicators.filter((one) => definitions.some((d) => one.meta?.definition?.startsWith(d))) } });
  const entering = [STRIKES, MACRO, CARD, FLOW, LEVELS];
  const swap = { ...changed(asked.tree, built.tree), [`${chart}/series`]: { ...series, indicators: [] }, ...sketch, ...building(built.tree, entering) };
  const steps: [number, () => unknown][] = [
    [0.3, () => tween(1.0, (t) => film({ composer: { text: text.slice(0, Math.round(text.length * t)) } }))],
    [1.4, () => send().then(() => turn(say.asked(LEVELS_QUESTION)))],
    [2.2, () => Promise.all([film({ composer: null }), turn(say.plan(LEVELS_PLAN.slice(0, 1)))])],
    [2.4, () => present("agent.thread.row", LEVELS_PLAN[0])],
    // What the new layout reads lands first, unseen; then the layout, swapping My Desk's panes for its own.
    [2.3, () => framed(Object.fromEntries(Object.entries(swap).filter(([path]) => !/\/layouts?$/.test(path))))],
    [
      2.5,
      () =>
        Promise.all([
          framed(Object.fromEntries(Object.entries(swap).filter(([path]) => /\/layouts?$/.test(path)))),
          act("layouts add"),
        ]),
    ],
    // Strikes, the tape, the call-wall card and Order flow enter as the product draws them;
    // Levels, which lists the walls, enters once the chart has drawn them.
    ...[2.8, 3.3, 3.8, 4.3, 5.7].map((s, i): [number, () => unknown] => [
      s,
      () => framed(building(built.tree, entering.slice(i + 1))),
    ]),
    [2.9, () => act("layout add pane")],
    [3.4, () => turn(say.plan(LEVELS_PLAN.slice(0, 2)))],
    [3.5, () => layers("taji-orderflow.liquidity")],
    // The script written as the card that shows it enters, then the kernel checks it.
    [3.6, () => Promise.all([act("indicators write"), turn(...say.called("l0", "commit", { route: `verb/${layout}/set_props`, body: { pane: CARD, props: CARD_PROPS } }, { node: layout, pane_ids: [] }))])],
    [4.3, () => Promise.all([turn(say.plan(LEVELS_PLAN)), act("indicators check")])],
    [4.4, () => layers("taji-orderflow")],
    [4.6, () => framed({ [`${chart}/objects`]: built.tree[`${chart}/objects`] })],
    [4.9, () => layers("taji-orderflow", "vwap")],
    [5.3, () => Promise.all([layers("taji-orderflow", "vwap", "taji-gex"), act("add indicator"), turn(...say.called("l2", "call", { route: `verb/${chart}/add_indicator`, body: { definition: "taji-gex.walls" } }))])],
    // The answer posts as Levels lands: the chat ends with the desk.
    [5.9, () => turn(...say.called("l1", "call", { route: "verb/ui/takeaway", body: takeaway }), ...say.answered(LEVELS_ANSWER))],
    ...landed.steps,
    // The pointer rests on the call wall's tag, its two levels' card open, then leaves before the cut.
    [landed.held - 2.6, () => void spawn(async () => glide(await centre(page.locator('[data-eid="pane.layer.tag"]:has(.pips)')), 700))],
    [landed.held - 0.6, () => void spawn(() => glide([720, 900], 500))],
    [landed.held, () => {}],
  ];
  mark(3, "tools");
  await load(asked.id, {});
  for (const [s, step] of steps.sort((a, b) => a[0] - b[0])) await at(s, step);
}
