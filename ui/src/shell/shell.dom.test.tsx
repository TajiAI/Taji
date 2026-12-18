// A plugin's body that throws among the others it is drawn with, the frame's landmarks, and the agent's takeaway on the
// desk view alone, in a DOM over a fake kernel that answers none.
import { mountIn, registerDom } from "@taji/kit/test/dom";
import { allowConsoleError } from "@taji/kit/test/quiet";
import { beforeAll, beforeEach, expect, mock, test } from "bun:test";

registerDom("http://localhost/app/");
allowConsoleError(/a fill's own/); // `Throws` is thrown on purpose; React logs it
const { createElement } = await import("react");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { register } = await import("@taji/plugin/host");
const { Slot } = await import("@taji/plugin/window");
// The welcome's art draws on a canvas 2D context, which no test DOM has.
mock.module("../art/exchange", () => ({ mountExchange: () => ({ dispose() {} }) }));

const Body = (eid: string) => () => <i data-eid={eid} />;
const Throws = () => {
  throw new Error("a fill's own");
};
register([
  {
    id: "stub",
    // The frame's unmount tells the chart to drop its selection.
    commands: { "chart.wantSelected@1": () => {} },
    fills: [
      { slot: "toolbar.left@1", order: 10, Body: Body("test.fill.first") },
      { slot: "toolbar.left@1", order: 20, Body: Throws },
      { slot: "toolbar.left@1", order: 30, Body: Body("test.fill.last") },
    ],
  },
]);
const { default: Shell } = await import("./Shell");
const { default: Frame } = await import("./Frame");

beforeAll(() => {
  globalThis.fetch = (async () => new Promise<Response>(() => {})) as unknown as typeof fetch;
});
beforeEach(() => {
  queryClient.clear();
  document.body.innerHTML = "";
});

const mount = (element: React.ReactElement) => mountIn(createElement(QueryClientProvider, { client: queryClient }, element));
test("a fill that throws draws nothing, and its slot's other fills draw", async () => {
  await mount(<Slot name="toolbar.left@1" deskId={null} chart={null} enabled={false} link={undefined} linkRefused={null} onView={() => {}} />);
  expect([...document.querySelectorAll('[data-eid^="test.fill."]')].map((one) => one.getAttribute("data-eid"))).toEqual(["test.fill.first", "test.fill.last"]);
});

test("each bar of the frame is one Tab stop: one of its buttons at tabindex 0, the rest -1", async () => {
  await mount(<Shell />);
  const bars = [...document.querySelectorAll('[role="toolbar"]')];
  expect(bars.map((bar) => bar.getAttribute("aria-label"))).toEqual(expect.arrayContaining(["Top bar"]));
  for (const bar of bars) {
    // The stage's radios are a radio group of their own, one more stop.
    const stops = [...bar.querySelectorAll<HTMLButtonElement>('button:not([role="radio"])')].filter((one) => one.tabIndex === 0);
    expect([bar.getAttribute("aria-label"), stops.length]).toEqual([bar.getAttribute("aria-label"), 1]);
  }
});

test("the frame's centre is the window's one main landmark, the left bar its one nav, and the title names the desk shown", async () => {
  queryClient.setQueryData(["read", "desks"], [
    { id: "d1", name: "Morning", active: true, notes: 0 },
    { id: "d2", name: "Evening", active: false, notes: 0 },
  ]);
  queryClient.setQueryData(["read", "link"], { vault: { state: "unlocked" }, accounts: [], venues: {} });
  await mount(<Shell />);
  expect([...document.querySelectorAll("main")].map((one) => one.className)).toEqual(["fr-center"]);
  expect([...document.querySelectorAll("nav")].map((one) => one.getAttribute("aria-label"))).toEqual(["Desks and conversations"]);
  expect(document.title).toBe("Morning · Taji");
});

test.each([
  ["desk", true],
  ["connections", false],
] as const)("the active desk's takeaway on the %s view: drawn %p", async (view, drawn) => {
  queryClient.setQueryData(["read", "desk/d1/takeaway"], { desk: "d1", headline: "Held", tally: null, facts: [], aside: null, next: null, asks: [], chat: null, spotlight: [], at_utc: 1 });
  await mount(<Frame desks={[{ id: "d1", name: "Desk", active: true } as never]} link={undefined} linkRefused={null} view={view} onView={() => {}} undecided={false} refused={null} />);
  expect(document.querySelector('[data-eid="agent.takeaway"]') !== null).toBe(drawn);
});
