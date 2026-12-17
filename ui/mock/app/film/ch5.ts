// Chapter 5, "Understand your edge", on the storyboard's clock: from chapter 4's tested desk, the four history panes entering
// while the agent compares days, the nearest days' replays lit, the takeaway, its ask on the two terms pressed and answered on
// the desk, that answer's own ask pressed, the recount. The kernel strip reads the study's run: done again as the split lands,
// running once the recount is asked.
import type { LayoutNode } from "@taji/kit/shell/layout";
import { SCENES } from "../scenes";
import { said } from "../site";
import { SPLITTING, STUDY_NODE } from "../siteEdge";
import { building } from "./ch1";
import { after, agent, at, centre, chatOf, framed, glide, landing, load, mark, page, present, press, spawn, takeawayOf } from "./kit";
import { TAKEAWAY_AT } from "../kernel";

const scene = (id: string) => SCENES.find((one) => one.id === id)!;

export async function ch5() {
  const [tested, split, explained] = [scene("site-edge-tested"), scene("site-edge-split"), scene("site-edge-explain")];
  const layout = Object.keys(split.tree).find((path) => /^desk\/.+\/layout$/.test(path))!;
  const before = (tested.tree[layout] as LayoutNode).panes.map((pane) => pane.paneId);
  const added = (split.tree[layout] as LayoutNode).panes.filter((pane) => !before.includes(pane.paneId));
  const history = added.map((pane) => pane.paneId);
  const ask = (words: string) => page.locator('[data-eid="agent.takeaway.ask"]', { hasText: words });
  // A pressed ask is a real click sent to the desk's chat; the card gives way only to a running turn that has not posted,
  // so its leaving proves the prompt reached the chat.
  const asked = async (pressed: Promise<void>) => {
    await after(pressed);
    await page.locator('[data-eid="agent.takeaway"]').waitFor({ state: "detached", timeout: 3000 });
  };
  let hand: Promise<void> = Promise.resolve();
  const run = split.tree[STUDY_NODE] as object;
  const takeaway = takeawayOf(split);
  const landed = landing(3.0, takeaway);
  const explanation = takeawayOf(explained);
  const told = landing(9.1, explanation);
  // The explanation's γ− row, by its label in the card wherever the card is seated.
  const negative = explanation.facts.flatMap((fact) => fact.bars ?? []).find((bar) => bar.tone === "down")!.label;
  const row = () => page.locator('[data-eid="agent.takeaway"] .ta-bars').getByText(negative, { exact: true });
  const say = said(chatOf(tested.id));
  const turn = (...frames: Parameters<typeof agent>[1]) => agent(tested.id, frames);
  const steps: [number, () => unknown][] = [
    [
      0.3,
      () =>
        Promise.all([
          framed({
            ...Object.fromEntries(Object.entries(split.tree).filter(([path, node]) => !TAKEAWAY_AT.test(path) && node !== tested.tree[path])),
            ...building(split.tree, history.slice(1)),
          }),
          turn(
            say.asked(SPLITTING.ask),
            ...added.flatMap((pane, i) => say.called(`c5${i}`, "call", { route: `verb/${layout}/add_pane`, body: { kind: pane.kind } }, { node: layout, pane_ids: [pane.paneId] })),
          ),
        ]),
    ],
    // The rest of the history panes enter one by one as the product draws them.
    ...history.slice(1).map((_, i): [number, () => unknown] => [
      0.75 + i * 0.45,
      () => framed(building(split.tree, history.slice(i + 2))),
    ]),
    [0.6, () => turn(say.plan(SPLITTING.entries.slice(0, 1)))],
    [0.8, () => present("agent.thread.row", SPLITTING.entries[0])],
    [1.3, () => turn(say.plan(SPLITTING.entries))],
    // The run the split read ends, its card unchanged: the card stays drawn while the days compare.
    [2.0, () => framed({ [STUDY_NODE]: { ...run, elapsed_ms: 1800 } })],
    [3.0, () => turn(...say.called("c5p", "call", { route: "verb/ui/takeaway", body: takeaway }), ...say.answered())],
    ...landed.steps,
    // Once the card has been read (`landed.held`, 7.1), its first ask is pressed: what the two terms mean.
    [7.1, () => void (hand = spawn(() => press(ask(SPLITTING.asks[0]!), 900)))],
    [8.3, () => asked(hand).then(() => turn(say.plan([SPLITTING.explain.entry], true)))],
    [8.6, () => Promise.all([present("agent.thread", SPLITTING.asks[0]), present("agent.thread.row", SPLITTING.explain.entry)])],
    [9.1, () => turn(...say.called("c5e", "call", { route: "verb/ui/takeaway", body: explanation }), ...say.answered())],
    ...told.steps,
    // The pointer leaves the pressed ask's place for the γ− row as the card reveals it, and rests there while it is read.
    [10.0, () => void (hand = spawn(async () => glide(await centre(row()), 900)))],
    // The reel fails if the first note is not drawn once its step has passed.
    [11.1, () => present("agent.takeaway.note", "Positive gamma")],
    // The explanation is read longer than a verdict (`told.held`, 12.7), then its ask starts the recount.
    [12.7, () => void (hand = spawn(() => after(hand).then(() => press(ask(SPLITTING.recount.ask), 900))))],
    [13.8, () => asked(hand).then(() => turn(say.plan([SPLITTING.recount.entry], true)))],
    [
      14.1,
      () =>
        Promise.all([
          present("agent.thread", SPLITTING.recount.ask),
          present("agent.thread.row", SPLITTING.recount.entry),
          framed({ [STUDY_NODE]: { ...run, state: "running", done: 0, card: null, elapsed_ms: null } }),
        ]),
    ],
    [14.3, () => {}],
  ];
  mark(5, "edge");
  await load(tested.id, {});
  for (const [s, step] of steps.sort((a, b) => a[0] - b[0])) await at(s, step);
}
