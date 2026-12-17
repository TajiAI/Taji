import { registerDom } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, test } from "bun:test";
import type { ReactElement } from "react";

registerDom("http://localhost/app/");

const { act, createElement } = await import("react");
const { createRoot } = await import("react-dom/client");
const { Steps } = await import("./Steps");

const STEPS = [
  { id: "access", title: "Allow Full Disk Access", say: "Open System Settings and turn on Taji.", done: true },
  { id: "chat", title: "Send yourself a message", say: "Start a self-chat in Messages.", done: false },
  { id: "test", title: "Send the test message", say: "Allow Taji to control Messages.", done: false },
];

let root: ReturnType<typeof createRoot> | null = null;
beforeEach(() => {
  document.body.innerHTML = "";
});
afterEach(async () => {
  await act(async () => root?.unmount());
  root = null;
});

async function mount(element: ReactElement) {
  const host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  await act(async () => root!.render(element));
}

const draw = (stand: string | null, status: string | null, onStand: (id: string) => void = () => {}) =>
  createElement(Steps, { steps: STEPS, stand, status, onStand }, createElement("div", null, "Body slot"));

const find = <T extends Element = HTMLElement>(eid: string) => document.querySelector<T>(`[data-eid="${eid}"]`);
const unfold = () => act(async () => find<HTMLButtonElement>("link.steps.fold")!.click());

test("the progress row opens shut: Step 2 of 3, one segment a step by state, the fold a button tied to its list", async () => {
  await mount(draw("chat", null));
  const fold = find("link.steps.fold")!;
  expect(fold.tagName).toBe("BUTTON");
  expect(fold.getAttribute("type")).toBe("button");
  expect(fold.getAttribute("aria-expanded")).toBe("false");
  expect(fold.textContent).toContain("Step 2 of 3");
  expect(fold.querySelector("svg.lucide-chevron-right")).not.toBeNull();
  expect(find("link.steps.access")).toBeNull();
  expect(document.getElementById(fold.getAttribute("aria-controls")!)).toBeNull();

  const segments = find("link.steps.progress")!;
  expect(segments.getAttribute("aria-hidden")).toBe("true");
  expect([...segments.children].map((one) => one.getAttribute("data-state"))).toEqual(["done", "now", "todo"]);
});

test("pressing the fold opens the list at one line a step and turns the chevron; pressing it again shuts it", async () => {
  await mount(draw("chat", null));
  await unfold();
  const fold = find("link.steps.fold")!;
  expect(fold.getAttribute("aria-expanded")).toBe("true");
  expect(fold.querySelector("svg.lucide-chevron-down")).not.toBeNull();
  const list = document.getElementById(fold.getAttribute("aria-controls")!)!;
  expect(list.querySelector(".ls-rail-list")).toBe(document.querySelector(".ls-rail-list"));
  expect(list.querySelectorAll("li")).toHaveLength(3);
  await unfold();
  expect(find("link.steps.fold")!.getAttribute("aria-expanded")).toBe("false");
  expect(find("link.steps.access")).toBeNull();
});

test("each rail step wears its state's word, and only the standing one is current", async () => {
  await mount(draw("chat", null));
  await unfold();

  const first = find("link.steps.access")!;
  const middle = find("link.steps.chat")!;
  const last = find("link.steps.test")!;

  expect(first.textContent).toContain("Done");
  expect(first.hasAttribute("aria-current")).toBe(false);
  expect(middle.textContent).toContain("Now");
  expect(middle.getAttribute("aria-current")).toBe("step");
  expect(middle.classList.contains("ls-rail-step-standing")).toBe(true);
  expect(last.textContent).toContain("To do");
  expect(last.hasAttribute("aria-current")).toBe(false);
});

test("the standing step's header shows its status only when there is one, and no header stands without a step", async () => {
  await mount(draw("chat", "No self-chat found yet."));
  const body = find("link.steps.body")!;
  expect(body.querySelector(".ls-steps-title")!.textContent).toBe("Send yourself a message");
  expect(body.querySelector(".ls-steps-say")!.textContent).toBe("Start a self-chat in Messages.");
  expect(body.querySelector('[role="status"]')!.textContent).toBe("No self-chat found yet.");
  expect(body.textContent).toContain("Body slot");

  await act(async () => root!.render(draw("chat", null)));
  expect(find("link.steps.body")!.querySelector('[role="status"]')!.textContent).toBe("");
  expect(find("link.steps.body")!.querySelector(".ls-steps-title")).not.toBeNull();

  await act(async () => root!.render(draw(null, "ignored")));
  const bare = find("link.steps.body")!;
  expect(bare.querySelector(".ls-steps-head")).toBeNull();
  expect(bare.textContent).toBe("Body slot");
  expect(document.querySelector('[aria-current="step"]')).toBeNull();
});

test("the status region is mounted before its sentence, so a screen reader announces the sentence", async () => {
  await mount(draw("chat", null));
  const region = find("link.steps.body")!.querySelector('[role="status"]');
  expect(region).not.toBeNull();
  await act(async () => root!.render(draw("chat", "No self-chat found yet.")));
  expect(find("link.steps.body")!.querySelector('[role="status"]')).toBe(region);
  expect(region!.textContent).toBe("No self-chat found yet.");
});

test("the rail stays a list to assistive tech, and a step ahead of the standing one is disabled", async () => {
  const stood: string[] = [];
  await mount(draw("chat", null, (id) => stood.push(id)));
  await unfold();
  expect(document.querySelector(".ls-rail-list")!.getAttribute("role")).toBe("list");
  expect(find("link.steps.access")!.hasAttribute("aria-disabled")).toBe(false);
  expect(find("link.steps.chat")!.hasAttribute("aria-disabled")).toBe(false);
  expect(find("link.steps.test")!.getAttribute("aria-disabled")).toBe("true");

  await act(async () => find<HTMLButtonElement>("link.steps.access")!.click());
  await act(async () => find<HTMLButtonElement>("link.steps.test")!.click());
  expect(stood).toEqual(["access"]);
});

test("under last, the rail is complete: All N steps done, every segment and row done, and no row is standing or current", async () => {
  const stood: string[] = [];
  await mount(
    createElement(
      Steps,
      { steps: STEPS, stand: "chat", status: null, last: true, onStand: (id) => stood.push(id) },
      createElement("div", null, "Linked body"),
    ),
  );
  const fold = find("link.steps.fold")!;
  expect(fold.textContent).toContain("All 3 steps done");
  expect([...find("link.steps.progress")!.children].map((one) => one.getAttribute("data-state"))).toEqual(["done", "done", "done"]);
  expect(find("link.steps.body")!.querySelector(".ls-steps-head")).toBeNull();

  await unfold();
  for (const id of ["access", "chat", "test"]) {
    const row = find(`link.steps.${id}`)!;
    expect(row.textContent).toContain("Done");
    expect(row.querySelector(".ls-rail-step-state.done")).not.toBeNull();
    expect(row.classList.contains("ls-rail-step-standing")).toBe(false);
    expect(row.hasAttribute("aria-current")).toBe(false);
    expect(row.hasAttribute("aria-disabled")).toBe(false);
  }
  expect(document.querySelector('[aria-current="step"]')).toBeNull();

  await act(async () => find<HTMLButtonElement>("link.steps.test")!.click());
  expect(stood).toEqual(["test"]);
});

test("an undone step wears Yours when lane and yours, else the agent caption; a done step wears none", async () => {
  const steps = [
    { id: "done-yours", title: "Open an account", say: "Sign up.", done: true, yours: true },
    { id: "done-agent", title: "Check status", say: "Wait.", done: true, yours: false },
    { id: "todo-yours", title: "Paste the key", say: "Enter your key.", done: false, yours: true },
    { id: "todo-agent", title: "Verify the link", say: "Finish linking.", done: false, yours: false },
  ];
  await mount(createElement(Steps, { steps, stand: "todo-agent", status: null, lane: true, agent: "Claude Code", onStand: () => {} }));
  await unfold();

  expect(find("link.steps.done-yours")!.querySelector(".ls-yours")).toBeNull();
  expect(find("link.steps.done-agent")!.querySelector(".ls-yours")).toBeNull();
  expect(find("link.steps.todo-yours")!.querySelector(".ls-yours")!.textContent).toBe(" Yours");
  expect(find("link.steps.todo-agent")!.querySelector(".ls-yours")!.textContent).toBe(" Claude Code");

  await act(async () => root!.render(createElement(Steps, { steps, stand: "todo-agent", status: null, lane: true, onStand: () => {} })));
  expect(find("link.steps.todo-yours")!.querySelector(".ls-yours")!.textContent).toBe(" Yours");
  expect(find("link.steps.todo-agent")!.querySelector(".ls-yours")).toBeNull();

  await act(async () => root!.render(createElement(Steps, { steps, stand: null, status: null, lane: true, agent: "Claude Code", last: true, onStand: () => {} })));
  expect(find("link.steps.todo-yours")!.querySelector(".ls-yours")).toBeNull();
  expect(find("link.steps.todo-agent")!.querySelector(".ls-yours")).toBeNull();
});
