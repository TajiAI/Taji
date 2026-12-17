// `#reads=<desk_id>` opens that desk's Plan, as `#form=` opens a link sheet.
import { mountIn, registerDom } from "@taji/kit/test/dom";
import { beforeEach, expect, mock, test } from "bun:test";

registerDom("http://localhost/app/");
mock.module("../art/exchange", () => ({ mountExchange: () => ({ dispose() {} }) }));
const given: unknown[] = [];
mock.module("../catalog/Plan", () => ({
  default: ({ of, title }: { of: unknown; title: string }) => {
    given.push([of, title]);
    return <i data-eid="plan" />;
  },
}));
globalThis.fetch = (async () => new Promise<Response>(() => {})) as unknown as typeof fetch;

const { act, createElement } = await import("react");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { register } = await import("@taji/plugin/host");
register([{ id: "stub", commands: { "chart.wantSelected@1": () => {} } }]);
const { readOpening } = await import("./asked");
const { default: Shell } = await import("./Shell");

beforeEach(() => {
  queryClient.clear();
  document.body.innerHTML = "";
  given.length = 0;
});

test("#reads=<id> opens that desk's plan over a live desk, and an unknown id opens none", async () => {
  queryClient.setQueryData(["read", "desks"], [
    { id: "d1", name: "Morning", active: true, notes: 0 },
    { id: "d2", name: "Evening", active: false, notes: 0 },
  ]);
  queryClient.setQueryData(["read", "link"], { vault: { state: "unlocked" }, accounts: [], venues: {} });
  readOpening();
  await mountIn(createElement(QueryClientProvider, { client: queryClient }, createElement(Shell)));
  expect(document.querySelector('[data-eid="plan"]')).toBeNull();

  const ask = async (id: string) =>
    act(async () => {
      location.hash = `reads=${id}`;
      dispatchEvent(new HashChangeEvent("hashchange"));
    });
  await ask("nobody");
  expect(document.querySelector('[data-eid="plan"]')).toBeNull();
  await ask("d2");
  expect(document.querySelector('[data-eid="plan"]')).not.toBeNull();
  expect(given.at(-1)).toEqual([{ desk: "d2" }, "Evening"]);
});
