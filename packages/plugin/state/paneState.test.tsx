// What a frame pushes of its declared state, and what the next frame of the pane is handed: each test binds as a frame's
// boot does, with a `send` that records, and draws the hooks in a DOM with no layout (a region's `scrollTop` is clamped here).
import { afterAll, expect, jest, test } from "bun:test";
import type { ReactNode } from "react";
import { registerDom } from "@taji/kit/test/dom";

registerDom();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { Refused } = await import("./wire");
const { bindPaneState, dropPaneState, scrollRestored, STATE_MAX, STATE_MS, usePaneState, useScrollRegion } = await import("./paneState");

// The push is a timer of STATE_MS: the clock is the test's, so a push is a step of it.
jest.useFakeTimers();
afterAll(() => jest.useRealTimers());
const wait = (ms: number) => act(async () => void jest.advanceTimersByTime(ms));
const pushed = () => wait(STATE_MS);

async function draw(node: ReactNode) {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () => root.render(node));
  return { host, root, again: (next: ReactNode) => act(async () => root.render(next)) };
}

function recorder(answers: (() => Promise<unknown>)[] = []) {
  const sends: string[] = [];
  return { sends, send: (text: string) => (sends.push(text), (answers.shift() ?? (() => Promise.resolve(null)))()) };
}

function Counter({ k = "count" }: { k?: string }) {
  const [n, set] = usePaneState(k, 0);
  return (
    <button data-n={n} onClick={() => set((m) => m + 1)}>
      {n}
    </button>
  );
}

const Big = () => (usePaneState("big", "x".repeat(STATE_MAX)), null);

const click = (host: HTMLElement) => act(async () => host.querySelector("button")!.click());

test("unbound, it is useState and pushes nothing", async () => {
  const { host } = await draw(<Counter />);
  await click(host);
  expect(host.textContent).toBe("1");
});

test("a set value is pushed once within STATE_MS, and a second bind with that text seeds it", async () => {
  const { sends, send } = recorder();
  bindPaneState(null, send);
  const { host } = await draw(<Counter />);
  await click(host);
  await click(host);
  await click(host);
  await pushed();
  expect(sends).toEqual(['{"state":{"count":3},"scroll":{}}']);
  bindPaneState(sends[0]!, recorder().send);
  expect((await draw(<Counter />)).host.textContent).toBe("3");
});

test("a handed key no hook has read yet is carried by the next push, and a hook mounted later still recovers it", async () => {
  const { sends, send } = recorder();
  bindPaneState('{"state":{"lazy":7,"count":2},"scroll":{"Tab":[0,5]}}', send);
  expect((await draw(<Counter />)).host.textContent).toBe("2");
  await pushed();
  expect(sends).toEqual([]);
  const lazy = await draw(<Counter k="lazy" />);
  expect(lazy.host.textContent).toBe("7");
  await click(lazy.host);
  await pushed();
  expect(sends).toEqual(['{"state":{"lazy":8,"count":2},"scroll":{"Tab":[0,5]}}']);
});

test("a handed key is gone once dropPaneState runs", async () => {
  const { sends, send } = recorder();
  bindPaneState('{"state":{"old":1},"scroll":{}}', send);
  dropPaneState();
  await draw(<Counter />);
  await pushed();
  expect(sends.at(-1)).toBe('{"state":{"count":0},"scroll":{}}');
});

test("unparseable held text is nothing", async () => {
  bindPaneState("{not json", recorder().send);
  expect((await draw(<Counter />)).host.textContent).toBe("0");
});

test("a value JSON cannot hold is left out, with one warning", async () => {
  const { sends, send } = recorder();
  const warns: string[] = [];
  const real = console.warn;
  console.warn = (line: string) => void warns.push(line);
  try {
    bindPaneState(null, send);
    const Both = () => {
      usePaneState("fn", () => () => 1);
      usePaneState("n", 1);
      return null;
    };
    await draw(<Both />);
    await draw(<Both />);
    await pushed();
  } finally {
    console.warn = real;
  }
  expect(sends).toEqual(['{"state":{"n":1},"scroll":{}}']);
  expect(warns).toHaveLength(1);
});

test("over STATE_MAX the host's stale snapshot is cleared, with a warning, and a later fit is pushed and warns again if it grows", async () => {
  const { sends, send } = recorder();
  const warns: string[] = [];
  const real = console.warn;
  console.warn = (line: string) => void warns.push(line);
  try {
    bindPaneState('{"state":{"other":"old"},"scroll":{}}', send);
    const Big = () => {
      const [n, set] = usePaneState("big", "x".repeat(STATE_MAX));
      return <button onClick={() => set(n.length > 10 ? "ok" : "x".repeat(STATE_MAX))} />;
    };
    const { host } = await draw(<Big />);
    await pushed();
    expect(sends).toEqual(['{"state":{},"scroll":{}}']);
    expect(warns).toHaveLength(1);
    await click(host);
    await pushed();
    expect(sends.at(-1)).toBe('{"state":{"other":"old","big":"ok"},"scroll":{}}');
    await click(host);
    await pushed();
    expect(warns).toHaveLength(2);
    expect(sends.at(-1)).toBe('{"state":{},"scroll":{}}');
  } finally {
    console.warn = real;
  }
});

test("over STATE_MAX with nothing held sends nothing", async () => {
  const { sends, send } = recorder();
  const real = console.warn;
  console.warn = () => {};
  try {
    bindPaneState(null, send);
    await draw(<Big />);
    await pushed();
  } finally {
    console.warn = real;
  }
  expect(sends).toEqual([]);
});

test("a 429 arms the push again", async () => {
  const { sends, send } = recorder([() => Promise.reject(new Refused("state", 429, { error: "rate" }))]);
  bindPaneState(null, send);
  await draw(<Counter />);
  await pushed();
  await pushed();
  expect(sends).toEqual(['{"state":{"count":0},"scroll":{}}', '{"state":{"count":0},"scroll":{}}']);
});

test("a labelled region records its offset; a handed one is applied once its rows arrive, and once only", async () => {
  // No layout here: a div scrolls as far as its rows, 20px each, overflow a 100px box.
  Object.defineProperty(HTMLDivElement.prototype, "scrollTop", {
    configurable: true,
    get(this: HTMLDivElement & { top?: number }) {
      return this.top ?? 0;
    },
    set(this: HTMLDivElement & { top?: number }, v: number) {
      this.top = Math.max(0, Math.min(v, this.children.length * 20 - 100));
    },
  });
  try {
    const Rows = ({ n }: { n: number }) => {
      const region = useScrollRegion("Rows");
      return (
        <div {...region} data-rows>
          {Array.from({ length: n }, (_, i) => (
            <p key={i}>{i}</p>
          ))}
        </div>
      );
    };
    const first = recorder();
    bindPaneState(null, first.send);
    const { host } = await draw(<Rows n={50} />);
    const box = host.querySelector<HTMLDivElement>("[data-rows]")!;
    box.scrollTop = 400;
    box.dispatchEvent(new Event("scroll"));
    await pushed();
    expect(first.sends.at(-1)).toBe('{"state":{},"scroll":{"Rows":[0,400]}}');

    bindPaneState(first.sends.at(-1)!, recorder().send);
    let restored = false;
    const next = await draw(<Rows n={0} />);
    void scrollRestored().then(() => (restored = true));
    const box2 = next.host.querySelector<HTMLDivElement>("[data-rows]")!;
    await wait(0);
    expect([box2.scrollTop, restored]).toEqual([0, false]);
    await next.again(<Rows n={50} />);
    await wait(0);
    expect([box2.scrollTop, restored]).toEqual([400, true]);

    const third = await draw(<Rows n={50} />);
    await wait(0);
    expect(third.host.querySelector<HTMLDivElement>("[data-rows]")!.scrollTop).toBe(0);
  } finally {
    delete (HTMLDivElement.prototype as { scrollTop?: number }).scrollTop;
  }
});

test("dropPaneState is true once, when handed state existed, and pushes the empty snapshot", async () => {
  const { sends, send } = recorder();
  bindPaneState('{"state":{"a":1},"scroll":{}}', send);
  expect(dropPaneState()).toBe(true);
  expect(dropPaneState()).toBe(false);
  expect(sends).toEqual(['{"state":{},"scroll":{}}']);
  bindPaneState(null, send);
  expect(dropPaneState()).toBe(false);
});
