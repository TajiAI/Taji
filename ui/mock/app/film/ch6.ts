// Chapter 6, "The trade is still yours": NQ ticking under the call wall, the alert firing, the woken
// agent comparing the idea five ways and the order at each linked broker, its short staged on the chart and proposed on the
// island's card, on TradeStation's paper account (Proposed on the chart) and its Instrument and Route rows pressed open and shut; the target dragged to 21,420, the bracket sent
// by pressing the chart's Submit sell chip and, from the mock kernel's send, Working. The camera's zoom onto the bracket is two
// cues for post. The kernel strip reads the recount's run ending, the agent's draft as it is staged and dragged, and the placed row.
import { SCENES, SITE_TRADE } from "../scenes";
import { STUDY_NODE } from "../siteEdge";
import { said } from "../site";
import { CHART } from "../siteLevels";
import { acted, after, agent, at, centre, chatOf, cue, deskOf, drag, framed, glide, leftEnd, load, mark, page, present, press, spawn, ticking, yOf } from "./kit";

const PILLS = ["ch.pill.entry", "ch.pill.tp1", "ch.pill.sl1"];

export async function ch6() {
  const t = SITE_TRADE;
  const kept = "site-trade-kept";
  // Chapter 5 ends on the recount it started; chapter 6 opens on it running until it lands.
  const run = SCENES.find((one) => one.id === kept)!.tree[STUDY_NODE] as object;
  const say = said(chatOf(kept));
  const turn = (...frames: Parameters<typeof agent>[1]) => agent(kept, frames);
  let take = "";
  // The hand runs beside the steps: a drag or press awaited in its step would hold every step after it.
  let hand: Promise<void> = Promise.resolve();
  const steps: [number, () => unknown][] = [
    [0.0, () => present("agent.thread.row", t.plan[0])],
    // The chart and card are lit from the cut: the scene's chat holds the recount's calls.
    [0.2, () => turn(say.plan(t.plan.slice(0, 2)))],
    [0.3, () => framed({ [STUDY_NODE]: run })],
    [0.5, () => turn(say.plan(t.plan.slice(0, 3)))],
    [0.8, () => turn(say.plan(t.plan), ...say.answered())],
    [1.0, () => framed(t.fired)],
    [1.3, () => turn(...t.woke.ask)],
    [1.6, () => Promise.all([turn(...t.woke.compared), acted(deskOf(kept), "compare instruments")])],
    [2.3, () => turn(...t.woke.priced)],
    [2.9, () => Promise.all([turn(...t.woke.staged), framed(t.draft)])],
    // The working card hushes 2.6 s past the turn's end (~5.7 s), then the proposal enters.
    [3.1, () => turn(...t.woke.done)],
    // The card's Instrument row opens its table (held ~1.5 s), its Route row the routes' (~1.2 s), and Route again closes it.
    [5.8, () => void (hand = spawn(() => press("agent.proposal.instrument", 700)))],
    // The alert's toast closes once the proposal is up: left, the order's toast stacks under it past the chart's foot.
    // Each table grows the card up under the pointer: the hand follows onto the table it opened, off the rows whose tips would rise.
    [6.8, () => void (hand = spawn(async () => glide(await centre("agent.proposal.instruments"), 400)))],
    [6.1, () => page.locator('[data-eid="alert.toast.dismiss"]').dispatchEvent("click")],
    [8.0, () => void (hand = spawn(() => press("agent.proposal.route", 400)))],
    [8.7, () => void (hand = spawn(async () => glide(await centre("agent.proposal.routes"), 400)))],
    [9.6, () => void (hand = spawn(() => press("agent.proposal.route", 200)))],
    // Shut, the card shrinks under the pointer: the hand leaves it before a figure's tip rises.
    [9.95, () => void (hand = spawn(() => glide([720, 900], 400)))],
    // The zoom frames the Submit chip, the pills and the entry's axis tag: the bars at the wall, their footprint, sit between.
    [10.1, () => cue("zoom-in", ["ch.side", ...PILLS, "ch.tag.entry"])],
    // `drag` glides 0.8 s to the grip and presses at 11.7, moves it 11.85–12.65, releases.
    [
      10.9,
      async () => {
        const grip = await leftEnd("ch.pill.tp1");
        const to: [number, number] = [grip[0], await yOf(CHART, 21_420)];
        hand = spawn(() => drag(grip, to, 800));
      },
    ],
    [
      12.7,
      async () => {
        await after(hand);
        take = await page.evaluate((path) => (window as unknown as { __tree: Record<string, { pairs: { take: string }[] }> }).__tree[path]!.pairs[0]!.take, `trading/${t.account}/draft`);
        // `press` glides 0.8 s to the Submit chip and clicks at 13.5.
        hand = spawn(() => press("ch.side"));
      },
    ],
    [
      13.5,
      async () => {
        await after(hand);
        // The hand rests past the last bar, as on the board: anywhere over the bars the crosshair's tooltip would cover them.
        hand = spawn(() => glide([730, 250], 900));
      },
    ],
    [13.6, () => cue("zoom-out")],
    [14.9, () => after(hand)],
  ];
  mark(6, "trade");
  await load(kept, {}, () => framed({ [STUDY_NODE]: { ...run, state: "running", done: 0, card: null, elapsed_ms: null } }));
  await page.evaluate(ticking, { symbol: "NQZ26", timeframe: "5m", low: 21466, high: 21474 });
  for (const [s, step] of steps) await at(s, step);
  if (take !== "21420.00") throw new Error(`the take landed at ${take}, not 21420.00`);
}
