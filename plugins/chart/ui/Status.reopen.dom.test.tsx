// A provider the kernel says is down: the status card names it, says why, and carries Reopen where the kernel offers one.
import { expect, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";

registerDom();
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { StatusCard, statusOf } = await import("./Status");

const reason = "Robinhood's window closed";

type State = "starting" | "sign_in" | "retrying" | "stopped";
async function shown(down?: { name: string; reason: string; state: State; reopen: (() => void) | null }[]) {
  const sections = statusOf({
    market: null, day: null, venue: null, now: 1_790_710_200, liveness: "live", simulated: false, late: null, why: null, feed: "Yahoo", symbol: "AAPL", tick: null, down,
  });
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () => root.render(h(StatusCard, { sections })));
  return { host, done: () => act(async () => root.unmount()) };
}

test("a down row draws its title, its reason and a Reopen that runs once", async () => {
  let reopened = 0;
  const { host, done } = await shown([{ name: "Robinhood Web", reason, state: "stopped", reopen: () => void reopened++ }]);
  expect(host.textContent).toContain("Robinhood Web: Stopped");
  expect(host.textContent).toContain(`${reason}.`);
  const button = host.querySelector<HTMLButtonElement>('[data-eid="pane.legend.reopen"]')!;
  expect(button.textContent).toBe("Reopen");
  await act(async () => button.click());
  expect(reopened).toBe(1);
  await done();
});

test("a down row without reopen draws no button", async () => {
  const { host, done } = await shown([{ name: "Robinhood Web", reason, state: "stopped", reopen: null }]);
  expect(host.textContent).toContain("Robinhood Web: Stopped");
  expect(host.querySelector('[data-eid="pane.legend.reopen"]')).toBeNull();
  await done();
});

test("no down row, no section", async () => {
  const { host, done } = await shown();
  expect(host.textContent).not.toContain("feed broken");
  expect(host.querySelector('[data-chip="down"]')).toBeNull();
  await done();
});

test("a down row's title and act follow its state, never \"feed broken\"", async () => {
  const cases: [State, string, string | null][] = [
    ["starting", "Starting", null],
    ["sign_in", "Needs sign-in", "Reopen"],
    ["retrying", "Reconnecting", "Retry now"],
    ["stopped", "Stopped", "Reopen"],
  ];
  for (const [state, title, label] of cases) {
    const { host, done } = await shown([{ name: "Robinhood Web", reason, state, reopen: () => {} }]);
    expect(host.textContent).toContain(`Robinhood Web: ${title}`);
    expect(host.textContent).not.toContain("feed broken");
    expect(host.querySelector('[data-eid="pane.legend.reopen"]')?.textContent ?? null).toBe(label);
    await done();
  }
});
