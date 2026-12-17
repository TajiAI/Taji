import { mountIn, registerDom, until } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, mock, test } from "bun:test";
import type { LinkNode } from "@taji/plugin";
import type { Flow, FlowsNode, Hand } from "./flows";
import linked from "../../../engine/crates/taji/tests/fixtures/wire/link-linked.json";

registerDom("http://localhost/app/");
globalThis.fetch = (() => new Promise<Response>(() => {})) as unknown as typeof fetch;

// A loopback tab never loads the sheet's forms: the module, were it imported, would say so.
let formsLoaded = false;
mock.module("../sheet/Forms", () => {
  formsLoaded = true;
  return {};
});

const { act, createElement } = await import("react");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { default: LinkSheet, closeLink, openLink, useLinkOpen } = await import("./Sheet");

beforeEach(() => {
  queryClient.clear();
  document.body.innerHTML = "";
  closeLink();
});

afterEach(async () => {
  closeLink();
});

const mount = (element: React.ReactElement) => mountIn(createElement(QueryClientProvider, { client: queryClient }, element));

const flowOf = (form: string, hand: Hand | null): Flow => ({
  title: form,
  plugin: form,
  form,
  prompt: null,
  steps: [],
  carried: [],
  done: false,
  at: null,
  after: null,
  after_open: null,
  can: null,
  hand,
});

const pressOutside = () => {
  const scrim = document.querySelector<HTMLElement>(".sheet-scrim")!;
  scrim.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
  scrim.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
  scrim.dispatchEvent(new MouseEvent("click", { bubbles: true }));
};

test("an open sheet serving a hand-off stays open on an outside press", async () => {
  queryClient.setQueryData<FlowsNode>(["read", "flows"], {
    schwab: flowOf("schwab", { session: "s1", agent: "claude", name: "Claude Code", state: "working", why: null, last: null, flow: "schwab" }),
  });
  let isOpen = false;
  const Probe = () => {
    isOpen = useLinkOpen();
    return createElement(LinkSheet, { link: linked as unknown as LinkNode, first: false });
  };
  await mount(createElement(Probe));
  await act(async () => openLink("schwab"));
  expect(isOpen).toBe(true);

  await act(async () => pressOutside());
  expect(isOpen).toBe(true);
  expect(document.querySelector(".sheet-scrim")).not.toBeNull();
});

test("an open sheet with hand null closes on an outside press", async () => {
  queryClient.setQueryData<FlowsNode>(["read", "flows"], {
    schwab: flowOf("schwab", null),
  });
  let isOpen = false;
  const Probe = () => {
    isOpen = useLinkOpen();
    return createElement(LinkSheet, { link: linked as unknown as LinkNode, first: false });
  };
  await mount(createElement(Probe));
  await act(async () => openLink("schwab"));
  expect(isOpen).toBe(true);

  await act(async () => pressOutside());
  expect(isOpen).toBe(false);
  expect(document.querySelector(".sheet-scrim")).toBeNull();
});

test("a loopback tab with no bridge draws Slot's note and never loads the sheet's forms", async () => {
  await mount(createElement(LinkSheet, { link: linked as unknown as LinkNode, first: false }));
  await act(async () => openLink("alpaca-paper"));
  await until(() => document.body.textContent!.includes("Link in Taji's window"));
  expect(document.body.textContent).toContain("Link in Taji's window");
  expect(document.querySelector('[data-eid="link.sheet.key"]')).toBeNull();
  expect(formsLoaded).toBe(false);
});
