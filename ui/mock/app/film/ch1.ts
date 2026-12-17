// Chapter 1, "Build any desk", on the storyboard's clock: five tools' screens attached and the ask typed, their cards read
// into the orb, then the chart giving way to the desk the agent built, the takeaway.
import type { LayoutNode } from "@taji/kit/shell/layout";
import { SCENES, SOURCES_UNSET, type Tree } from "../scenes";
import { ANSWER, CH1, said, sourcesOf } from "../site";
import { acted, agent, at, chatOf, deskOf, film, framed, landing, load, mark, present, send, spawn, takeawayOf, tween, wait } from "./kit";
import { TAKEAWAY_AT } from "../kernel";

const scene = (id: string) => SCENES.find((one) => one.id === id)!;

/** The nodes `to` holds that `from` lacks or holds otherwise: what the kernel frames as one changes into the other. Not the
 *  answer, which only `landing` frames. */
export const changed = (from: Tree, to: Tree): Tree =>
  Object.fromEntries(Object.entries(to).filter(([path, node]) => !TAKEAWAY_AT.test(path) && JSON.stringify(from[path]) !== JSON.stringify(node)));

/** `tree`'s layout node with `panes` not yet built, drawn empty: a pane enters when the agent's build of it lands. */
export function building(tree: Tree, panes: number[]): Tree {
  const path = Object.keys(tree).find((one) => /^desk\/[^/]+\/layout$/.test(one))!;
  const layout = tree[path] as LayoutNode;
  return { [path]: { ...layout, panes: layout.panes.map((pane) => (panes.includes(pane.paneId) ? { ...pane, state: "not_built", sentence: "" } : pane)) } };
}

/** The build plays slower than the storyboard's clock, so each read and pane can be followed; the answer holds as long. */
const SLOW = 1.35;
const slow = (s: number) => s * SLOW;

export async function ch1() {
  const [asked, open, built] = [scene("site-desk-ask"), scene("site-desk-open"), scene("site-desk-built")];
  const { text, shots } = asked.film!.composer!;
  const takeaway = takeawayOf(built);
  const landed = landing(slow(6.1), takeaway);
  const say = said(chatOf(asked.id));
  const turn = (...frames: Parameters<typeof agent>[1]) => agent(asked.id, frames);
  const planned = (n: number) => turn(say.plan(CH1.slice(0, n)));
  // The question with its five screens, as the open scene's chat holds it.
  const sources = sourcesOf(chatOf(asked.id));
  const question = open.chats![deskOf(open.id)]!.frames[0]!;
  // Chart, Ladder, Flow, Footprint, Ticket: the order the storyboard's bursts and panes take.
  const steps: [number, () => unknown][] = [
    [slow(0.2), () => film({ composer: { text: "", shots } })],
    [slow(0.4), () => tween(slow(1.0), (t) => film({ composer: { text: text.slice(0, Math.round(text.length * t)), shots } }))],
    [slow(1.5), () => send().then(() => turn(question))],
    [slow(2.3), () => Promise.all([turn(...say.called("t0", "call", { route: "verb/ui/sources", body: sources }, sources)), framed({ "ui/sources": sources })])],
    [slow(2.2), () => Promise.all([film({ composer: null }), planned(1)])],
    [slow(2.4), () => present("agent.thread.row", CH1[0])],
    ...[2.6, 3.0, 3.4, 3.8].map((at, i): [number, () => unknown] => [slow(at), () => planned(i + 2)]),
    // The product hides them when `desks/new` switches the window to the new desk; the film keeps its desk id, so it clears them.
    [slow(4.4), () => framed({ "ui/sources": SOURCES_UNSET })],
    [slow(4.2), () => planned(6)],
    [slow(4.5), () => Promise.all([framed({ ...changed(asked.tree, built.tree), ...building(built.tree, [2, 3, 4, 5]) }), acted(deskOf(asked.id), "new desk")])],
    // Ladder, Flow, Footprint, Ticket are built one by one: each enters as the product draws it.
    ...[2, 3, 4, 5].map((_, i, all): [number, () => unknown] => [
      slow(4.8 + i * 0.4),
      () => framed(building(built.tree, all.slice(i + 1))),
    ]),
    [slow(6.0), () => void spawn(() => wait(280).then(() => framed(building(built.tree, []))))],
    // The chat finishes with the build: its last row as the ticket enters, the answer as it lands.
    [slow(5.95), () => planned(7)],
    [slow(6.1), () => turn(...say.called("t1", "call", { route: "verb/ui/takeaway", body: takeaway }), ...say.answered(ANSWER))],
    ...landed.steps,
    [landed.held, () => {}],
  ];
  mark(1, "desk");
  await load(asked.id);
  for (const [s, step] of steps.sort((a, b) => a[0] - b[0])) await at(s, step);
}
