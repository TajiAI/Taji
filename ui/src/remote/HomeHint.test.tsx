import { registerDom } from "@taji/kit/test/dom";
import { expect, test } from "bun:test";

registerDom("https://taji.example.ts.net/app/", { navigator: { userAgent: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) Safari/604.1" } });
globalThis.fetch = (async () => Response.json({})) as unknown as typeof fetch;

const { act, createElement } = await import("react");
const { createRoot } = await import("react-dom/client");
const { closeLink, openLink } = await import("../link/Sheet");
const { showAgent } = await import("../agent/place");
const { default: HomeHint } = await import("./HomeHint");

test("the Home Screen card steps aside while a link form or the floating Agent is open", async () => {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(createElement(HomeHint)));
  const card = () => document.querySelector('[data-eid="phone.home"]');
  expect(card()).not.toBeNull();
  expect(card()!.querySelector(".hh-line")!.textContent).toBe("Add to Home Screen is in Safari's Share menu.");
  await act(async () => openLink("alpaca-paper"));
  expect(card()).toBeNull();
  await act(async () => closeLink());
  expect(card()).not.toBeNull();
  await act(async () => showAgent("float"));
  expect(card() === null).toBe(true);
  await act(async () => showAgent(""));
  expect(card() !== null).toBe(true);
  await act(async () => root.unmount());
});

test("no Home Screen card in the Home Screen app, which iOS may report as fullscreen", async () => {
  localStorage.clear();
  Object.assign(navigator, { standalone: true });
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(createElement(HomeHint)));
  expect(document.querySelector('[data-eid="phone.home"]')).toBeNull();
  await act(async () => root.unmount());
  Object.assign(navigator, { standalone: undefined });
});
