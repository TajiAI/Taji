// The frame's live region: a feed or a venue going stale, down or back is said once; an unchanged state says nothing.
import { registerDom } from "@taji/kit/test/dom";
import { afterEach, expect, test } from "bun:test";
import type { AccountRow } from "@taji/plugin";

registerDom("http://localhost/app/");
const { act, createElement } = await import("react");
const { createRoot } = await import("react-dom/client");
const { default: Announce } = await import("./Announce");

type Feeds = Parameters<typeof Announce>[0]["upstreams"];
const feed = (provider: string, state: "live" | "dialing" | "lapsed") => ({ provider, state, symbol: "equity:AAPL", timeframe: "1m", last_tick_utc: null }) as Feeds[number];
const venue = (brokerage: string, state: AccountRow["state"]) => ({ brokerage, state }) as AccountRow;

let root: ReturnType<typeof createRoot> | null = null;
const show = async (upstreams: Feeds, accounts: AccountRow[] = []) => {
  if (!root) {
    const host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
  }
  await act(async () => root!.render(createElement(Announce, { upstreams, accounts })));
};
const said = () => document.querySelector('[data-eid="frame.said"]')!.textContent;
afterEach(async () => {
  await act(async () => root?.unmount());
  root = null;
  document.body.innerHTML = "";
});

test("a feed going stale, then back, is announced once each; an unchanged state says nothing", async () => {
  await show([feed("massive", "live")]);
  expect(said()).toBe("");
  await show([feed("massive", "live")]);
  expect(said()).toBe("");
  await show([feed("massive", "lapsed")]);
  expect(said()).toBe("Massive data is stale");
  expect(document.querySelectorAll('[data-eid="frame.said"] > span').length).toBe(1);
  await show([feed("massive", "lapsed"), feed("massive", "lapsed")]);
  expect(said()).toBe("Massive data is stale");
  await show([feed("massive", "live")]);
  expect(said()).toBe("Massive data reconnected");
});

test("a venue going down, then back, is announced by name; a sim book and an unbound row are not", async () => {
  await show([], [venue("schwab", "bound"), venue("sim", "bound")]);
  expect(said()).toBe("");
  await show([], [venue("schwab", "failed"), venue("sim", "failed")]);
  expect(said()).toBe("Schwab account is down");
  await show([], [venue("schwab", "bound"), venue("sim", "failed")]);
  expect(said()).toBe("Schwab account reconnected");
  await show([], [venue("schwab", "unbound")]);
  expect(said()).toBe("Schwab account reconnected");
});

test("a source coming up at boot says nothing: reconnecting and reconnected follow a fault only", async () => {
  await show([feed("databento", "dialing")], [venue("schwab", "connecting")]);
  await show([feed("databento", "live")], [venue("schwab", "bound")]);
  expect(said()).toBe("");
  await show([feed("databento", "lapsed")], [venue("schwab", "bound")]);
  expect(said()).toBe("Databento data is stale");
  await show([feed("databento", "dialing")], [venue("schwab", "bound")]);
  expect(said()).toBe("Databento data is reconnecting");
  await show([feed("databento", "live")], [venue("schwab", "bound")]);
  expect(said()).toBe("Databento data reconnected");
});
