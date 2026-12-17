// Chapter 4, "Measured in the open", on the storyboard's clock: from chapter 3's desk, the call wall's touches replayed, the
// card taking the code's place, the replays fanned on the chart, the card's badge and Levels' count flipping to tested as the verdict posts.
// The kernel strip reads the study's run: running as it is asked, done as its card lands.
import type { LayoutNode } from "@taji/kit/shell/layout";
import { SCENES } from "../scenes";
import { said } from "../site";
import { isHead, STUDY_NODE, TESTING } from "../siteEdge";
import { CALL_WALL_BADGE } from "../siteLevels";
import { agent, at, chatOf, deskOf, framed, landing, load, mark, present, takeawayOf } from "./kit";
import { TAKEAWAY_AT } from "../kernel";

const scene = (id: string) => SCENES.find((one) => one.id === id)!;

export async function ch4() {
  const [built, tested] = [scene("site-tools-built"), scene("site-edge-tested")];
  const layout = Object.keys(tested.tree).find((path) => /^desk\/.+\/layout$/.test(path))!;
  const after = tested.tree[layout] as LayoutNode;
  const card = after.panes.find(isHead)!;
  const code = (built.tree[layout] as LayoutNode).panes.find((pane) => pane.paneId === card.paneId)!;
  // The card arrives wearing the code's badge, which flips once the replays are in.
  const unflipped = { ...after, panes: after.panes.map((pane) => (pane === card ? { ...card, badge: code.badge } : pane)) };
  const flips = [layout, CALL_WALL_BADGE];
  // The replays: every node the test changes but the card's study, the flips and the answer; `get/taji.paths` arrives with them.
  const fan = Object.fromEntries(Object.entries(tested.tree).filter(([path, node]) => node !== built.tree[path] && !TAKEAWAY_AT.test(path) && ![...flips, STUDY_NODE].includes(path)));
  const takeaway = takeawayOf(tested);
  // The verdict posts as the badges flip; the seconds before go to the replays' counter and fan.
  const flipped = 5.8;
  const landed = landing(flipped, takeaway);
  const say = said(chatOf(built.id));
  const turn = (...frames: Parameters<typeof agent>[1]) => agent(built.id, frames);
  const run = tested.tree[STUDY_NODE] as object;
  const steps: [number, () => unknown][] = [
    [0.3, () => turn(say.asked(TESTING.ask))],
    [0.4, () => framed({ [STUDY_NODE]: { ...run, state: "running", done: 0, card: null, elapsed_ms: null } })],
    [
      0.9,
      () =>
        Promise.all([
          framed({ [STUDY_NODE]: tested.tree[STUDY_NODE], [layout]: unflipped }),
          turn(
            ...say.called("c4a", "read", { route: `read/desk/${deskOf(built.id)}/chart/${after.chart_pane_id}/indicators` }),
            ...say.called("c4b", "commit", { route: `verb/${layout}/set_props`, body: { pane: card.paneId, props: card.props } }, { node: layout, pane_ids: [] }),
          ),
        ]),
    ],
    [2.0, () => framed(fan)],
    [2.6, () => turn(say.plan(TESTING.entries.slice(0, 1)))],
    [2.8, () => present("agent.thread.row", TESTING.entries[0])],
    [4.2, () => turn(say.plan(TESTING.entries))],
    [
      flipped,
      () =>
        Promise.all([
          framed(Object.fromEntries(flips.map((path) => [path, tested.tree[path]]))),
          turn(...say.called("c4c", "call", { route: "verb/ui/takeaway", body: takeaway }), ...say.answered()),
        ]),
    ],
    ...landed.steps,
    [landed.held, () => {}],
  ];
  mark(4, "tested");
  await load(built.id, {});
  for (const [s, step] of steps) await at(s, step);
}
