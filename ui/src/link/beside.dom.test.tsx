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
const { default: LinkSheet, closeLink, openLink, standBeside, useLinkOpen } = await import("./Sheet");
const { default: Connections } = await import("../connections/Page");

const heldRight = HTMLElement.prototype.getBoundingClientRect;

beforeEach(() => {
  queryClient.clear();
  document.body.innerHTML = "";
  closeLink();
  standBeside(0);
});

afterEach(async () => {
  standBeside(0);
  closeLink();
  HTMLElement.prototype.getBoundingClientRect = heldRight;
});

const mount = (element: React.ReactElement) => mountIn(createElement(QueryClientProvider, { client: queryClient }, element));

test("Sheet scrim stops left of the docked Agent while standBeside > 0", async () => {
  await mount(createElement(LinkSheet, { link: linked as unknown as LinkNode, first: true }));
  await act(async () => openLink("schwab"));
  const scrim = document.querySelector<HTMLElement>(".sheet-scrim")!;
  expect(scrim).not.toBeNull();
  expect(scrim.style.right).toBe("");

  await act(async () => standBeside(360));
  expect(scrim.style.right).toBe("calc(360px + 420px + 3 * var(--frame-gap))");

  await act(async () => standBeside(0));
  expect(scrim.style.right).toBe("");
});

test("Connections clears the docked Agent alone and beside an open sheet", async () => {
  Object.defineProperty(window, "innerWidth", { value: 1000, configurable: true });
  HTMLElement.prototype.getBoundingClientRect = function () {
    return {
      left: 0,
      top: 0,
      right: this.classList?.contains("connections-main") ? 900 : 0,
      bottom: 0,
      width: 900,
      height: 600,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    } as DOMRect;
  };

  await mount(createElement(Connections, { link: linked as unknown as LinkNode, board: true, onAgent: () => {} }));
  const main = document.querySelector<HTMLElement>(".connections-main")!;
  expect(main.style.paddingRight).toBe("");

  await act(async () => standBeside(360));
  expect(main.style.paddingRight).toBe("298px");

  await act(async () => openLink("schwab"));
  expect(main.style.paddingRight).toBe("718px");

  await act(async () => standBeside(0));
  expect(main.style.paddingRight).toBe("352px");
});

// The docked Agent beside the sheet is used while the sheet stays open: a press on it closes nothing and it stays in the accessibility tree.
test("an open sheet beside the docked Agent neither closes on a press outside it nor hides the page", async () => {
  const agent = document.body.appendChild(document.createElement("section"));
  agent.setAttribute("data-eid", "first.agent");
  await mount(createElement(LinkSheet, { link: linked as unknown as LinkNode, first: true }));
  await act(async () => standBeside(360));
  await act(async () => openLink("schwab"));
  await act(async () => {
    agent.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
    agent.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
    agent.dispatchEvent(new MouseEvent("click", { bubbles: true }));
  });
  expect(document.querySelector(".sheet-scrim")).not.toBeNull();
  expect(agent.closest("[aria-hidden='true'],[inert]")).toBeNull();
});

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

test("an open sheet serving a hand-off stays open on an outside press at beside 0", async () => {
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

test("an open sheet with hand null closes on an outside press at beside 0", async () => {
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
