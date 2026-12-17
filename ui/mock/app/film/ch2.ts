// Chapter 2, "Bring any data", on the storyboard's clock: What My Desk reads opened as the product's Plan sheet (`#reads=`),
// its rows' providers read as the feeds open, Flow's Link provider pressed, Unusual Whales picked and its link sheet opened, its
// done screen held as the link lands and Flow's prints arrive top-down, the sheet closed, Robinhood's Connect pressed and its
// link sheet's done screen shown, the Plan closed, the takeaway. The kernel strip reads what each moves: the agent's focus
// logged, the feeds opening, Unusual Whales and Robinhood linked.
import { type Scene, SCENES } from "../scenes";
import { CH1, CH2, feeds, LINKED_ANSWER, RH, readsLink, said, UW } from "../site";
import { acted, agent, at, centre, chatOf, deskOf, framed, glide, landing, load, mark, page, present, press, ring, takeawayOf, wait } from "./kit";

export async function ch2() {
  const [sheet, linked] = ["site-data-sheet", "site-data-linked"].map((id) => SCENES.find((one) => one.id === id)!) as [Scene, Scene];
  const desk = deskOf(sheet.id);
  const layout = `desk/${desk}/layout`;
  const link = sheet.tree.link as Parameters<typeof readsLink>[0];
  const robinhood = link.accounts.find((row) => row.brokerage === RH)!.id;
  // Each link sheet's hold on its done screen pushes every later beat on by it.
  const HOLD = 2.2;
  const takeaway = takeawayOf(linked);
  const landed = landing(8.1 + HOLD, takeaway);
  const say = said(chatOf(sheet.id));
  const turn = (...frames: Parameters<typeof agent>[1]) => agent(sheet.id, frames);
  // Flow, the pane the answer spotlights.
  const flow = takeaway.spotlight[0]!;
  // The link sheet, the window's own view: in the mock, a frame over the page.
  const view = () => page.frameLocator("iframe.mock-sheet").locator('[data-eid="link.sheet"]');
  const flows = linked.tree.flows as Record<string, unknown>;
  const plan = () => page.locator('[data-eid="plan"]');
  // Pressed as a person does, then the sheet seen open on its first step before the link lands, so it turns to its done screen.
  const pressed = async (frames: Record<string, unknown>) => {
    await Promise.all([ring(true), page.mouse.down()]);
    await page.mouse.up();
    await centre(view());
    await wait(30);
    await Promise.all([ring(false), framed(frames)]);
  };
  // Flow's prints, newest first, arriving top-down 45 ms apart once linked.
  const prints = (linked.tree["get/option_flow"] as { rows: unknown[] }).rows;
  const arrive = prints.map((_, k): [number, () => unknown] => [4.6 + k * 0.045, () => framed({ "get/option_flow": { ...(linked.tree["get/option_flow"] as object), rows: prints.slice(0, k + 1) } })]);
  const steps: [number, () => unknown][] = [
    [0.2, () => present("agent.thread.row", CH1[6])],
    [0.4, () => page.evaluate((id) => void (location.hash = `reads=${id}`), desk)],
    [0.6, () => Promise.all([turn(...say.called("t2", "call", { route: `verb/${layout}/focus_pane`, body: { pane_id: flow } }, { node: layout, pane_ids: [] })), acted(desk, "layout focus pane")])],
    // The feeds My Desk reads open one by one as the sheet checks where each comes from.
    ...[1.4, 1.8, 2.2].map((s, i): [number, () => unknown] => [s, () => framed({ "data/liveness": feeds(i + 2) })]),
    [2.8, () => turn(say.plan(CH2.slice(0, 1)))],
    // Flow's Link provider pressed, its picker open, the pointer down to Unusual Whales, pressed: its link sheet opens.
    [3.0, () => press(plan().locator('[data-eid="pane.needs.link"]'), 700)],
    [3.85, async () => glide(await centre(`pane.needs.provider.${UW}`), 450)],
        [4.4, () => pressed({ [layout]: linked.tree[layout], flows: { ...flows, [RH]: (sheet.tree.flows as Record<string, unknown>)[RH] }, link: readsLink(link, true, false) })],
    ...arrive,
    [5.0, () => turn(say.plan(CH2.slice(0, 2)))],
    // The pointer off the sheet's words to Done, then Done pressed after the hold.
    [5.2, async () => glide(await centre(view().locator(".ls-go")), 900)],
    [6.8, () => press(view().locator(".ls-go"), 200)],
    // Robinhood's Connect: its link sheet's done screen held 1.2 s, then Done, then the Plan closed.
    [5.4 + HOLD, async () => glide(await centre(`plan.account.${robinhood}.connect`), 400)],
    [5.8 + HOLD, () => pressed({ flows, link: readsLink(link, true, true) })],
    [6.1 + HOLD, async () => glide(await centre(view().locator(".ls-go")), 700)],
    [7.0 + HOLD, () => press(view().locator(".ls-go"), 200)],
    [7.3 + HOLD, () => press("plan.close", 300)],
    [7.9 + HOLD, () => turn(say.plan(CH2))],
    [8.1 + HOLD, () => turn(...say.called("t3", "call", { route: "verb/ui/takeaway", body: takeaway }), ...say.answered(LINKED_ANSWER))],
    ...landed.steps,
    [landed.held, () => {}],
  ];
  mark(2, "data");
  await load(sheet.id);
  for (const [s, step] of steps.sort((a, b) => a[0] - b[0])) await at(s, step);
}
