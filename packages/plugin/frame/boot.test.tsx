// `frame(loader)`: the port is connected before the loader runs, so a module that fails to load leaves a frame that
// still answers the host, having said no `hello`, and the fault is reported instead. A body that throws, and an unhandled
// rejection, are reported once per message too. The frame takes the pane's declared state at boot, and `mount` answers once drawn.
import { afterAll, expect, jest, test } from "bun:test";
import type { Plugin } from "../plugin";
import { registerDom, until } from "@taji/kit/test/dom";

registerDom();
const { act } = await import("react");
const { frame } = await import("./boot");
const { connect } = await import("./channel");
const { setTransport } = await import("../state/transport");
const { STATE_MS, usePaneState } = await import("../state/paneState");
const { useNode } = await import("../state/store");
const { RENDERED_WAIT_MS } = await import("./boot");

afterAll(() => setTransport(null));

test("a loader that rejects sends no hello and leaves the port connected", async () => {
  document.body.append(Object.assign(document.createElement("div"), { id: "root" }));
  const failed = new Error("the pane's module failed to load");
  const { port1, port2 } = new MessageChannel();
  let hellos = 0;
  const faults: { message: string }[] = [];
  const host = connect(port2, { hello: () => void hellos++, fault: (f) => void faults.push(f as { message: string }) });
  const started = frame(() => Promise.reject(failed));
  dispatchEvent(new MessageEvent("message", { source: window, ports: [port1] }));
  await started;
  expect(await host.call("closeTopmost")).toBe(false);
  expect(faults.map((f) => f.message)).toEqual([failed.message]);
  expect(hellos).toBe(0);
  host.close();
});

/** `mount` of `kind`, its renders flushed a turn at a time until it answers: one `act` held open across it would hold back the commit it waits on. */
async function mounted(host: { call(name: string, ...args: unknown[]): Promise<unknown> }, kind: string) {
  let answered = false;
  const mounting = host.call("mount", "panes", kind, {}).then(() => void (answered = true));
  await until(() => answered);
  await mounting;
}

async function up(plugin: Plugin, more: Record<string, (...args: any[]) => unknown> = {}) {
  document.body.replaceChildren(Object.assign(document.createElement("div"), { id: "root" }));
  const { port1, port2 } = new MessageChannel();
  const faults: { message: string; stack: string }[] = [];
  const host = connect(port2, { hello: () => {}, read: () => ({}), fault: (f) => void faults.push(f as never), overlay: () => {}, ...more });
  const started = frame(plugin);
  dispatchEvent(new MessageEvent("message", { source: window, ports: [port1] }));
  await started;
  return { host, faults };
}

// First of the tests that draw: a root this file mounted earlier would draw a tip of its own.
test("a data-tip in the frame's body shows one kit tip in the frame, across a remount of the body", async () => {
  const Tipped = () => <button data-tip="pane tip">x</button>;
  const Other = () => <p>other</p>;
  const { host } = await up({ id: "t3", panes: [{ kind: "other", Body: Other }, { kind: "tipped", Body: Tipped }] } as unknown as Plugin);
  await mounted(host, "other");
  await mounted(host, "tipped");
  jest.useFakeTimers();
  try {
    await act(async () => {
      document.querySelector("[data-tip]")!.dispatchEvent(new PointerEvent("pointerover", { bubbles: true }));
    });
    await act(async () => void jest.advanceTimersByTime(500));
  } finally {
    jest.useRealTimers();
  }
  expect([...document.querySelectorAll(".tip")].map((tip) => tip.textContent)).toEqual(["pane tip"]);
  host.close();
});

test("a body that throws is reported once across renders and draws the sentence", async () => {
  const Bad = () => {
    throw new Error("the body threw");
  };
  const { host, faults } = await up({ id: "t", panes: [{ kind: "bad", Body: Bad }] } as unknown as Plugin);
  const quiet = console.error;
  console.error = () => {};
  try {
    await host.call("mount", "panes", "bad", {});
    await host.call("props", { n: 1 });
    await host.call("props", { n: 2 });
    await until(() => faults.length > 0);
  } finally {
    console.error = quiet;
  }
  expect(faults.map((f) => f.message)).toEqual(["the body threw"]);
  expect(document.querySelector(".framed-off")?.textContent).toBe("This pane failed.");
  host.close();
});

test("an unhandled rejection is reported", async () => {
  const { host, faults } = await up({ id: "t2" } as Plugin);
  const reason = new Error("nobody caught this");
  dispatchEvent(Object.assign(new Event("unhandledrejection"), { reason }));
  await until(() => faults.length > 0);
  expect(faults.map((f) => f.message)).toEqual(["nobody caught this"]);
  host.close();
});

/** A host that holds `held` for the pane, as `Framed` does, and records each push. */
function holding(held: string | null) {
  const pushes: string[] = [];
  return { pushes, serve: { state: (next?: string) => (next === undefined ? held : (pushes.push(next), null)) } };
}

test("a host serving no state still mounts", async () => {
  const Shown = () => <p>shown</p>;
  const { host } = await up({ id: "s1", panes: [{ kind: "shown", Body: Shown }] } as unknown as Plugin);
  const real = console.warn;
  console.warn = () => {};
  try {
    await mounted(host, "shown");
  } finally {
    console.warn = real;
  }
  expect(document.getElementById("root")!.textContent).toBe("shown");
  host.close();
});

test("a body reading handed state draws it on its first commit", async () => {
  const drawn: number[] = [];
  const Count = () => {
    const [n] = usePaneState("n", 0);
    drawn.push(n);
    return <p>{n}</p>;
  };
  const { host } = await up({ id: "s2", panes: [{ kind: "count", Body: Count }] } as unknown as Plugin, holding('{"state":{"n":7},"scroll":{}}').serve);
  await mounted(host, "count");
  expect([drawn[0], document.getElementById("root")!.textContent]).toEqual([7, "7"]);
  host.close();
});

test("mount does not answer while a read is out, and does once RENDERED_WAIT_MS is up", async () => {
  const Reads = () => <p>{String(useNode("held").data ?? "pending")}</p>;
  let reading = false;
  const { host } = await up({ id: "s3", panes: [{ kind: "reads", Body: Reads }] } as unknown as Plugin, { ...holding(null).serve, read: (path: string) => (path === "held" ? ((reading = true), new Promise(() => {})) : {}) });
  /** `ms` on, then a call whose answer comes after any the frame gave by then. */
  const on = (ms: number) => act(async () => (jest.advanceTimersByTime(ms), void (await host.call("closeTopmost"))));
  jest.useFakeTimers();
  try {
    let answered = false;
    void host.call("mount", "panes", "reads", {}).then(() => void (answered = true));
    while (!reading) await act(() => new Promise((turn) => setImmediate(turn)));
    // A mount that did not wait has a timer turn and then its painted frame left, 100 ms at most: each step is past one.
    for (const ms of [1, 100, RENDERED_WAIT_MS - 102]) await on(ms);
    expect(answered).toBe(false);
    for (const ms of [1, 1, 100]) await on(ms);
    expect(answered).toBe(true);
  } finally {
    jest.useRealTimers();
  }
  expect(document.getElementById("root")!.textContent).toBe("pending");
  host.close();
});

test("a body that throws on handed state is drawn again without it, with one fault", async () => {
  const Shaped = () => {
    const [v] = usePaneState<{ ok: boolean }>("v", { ok: true });
    if (!v.ok) throw new Error("the old shape");
    return <p>clean</p>;
  };
  const held = holding('{"state":{"v":1},"scroll":{}}');
  const { host, faults } = await up({ id: "s4", panes: [{ kind: "shaped", Body: Shaped }] } as unknown as Plugin, held.serve);
  const quiet = console.error;
  console.error = () => {};
  jest.useFakeTimers();
  try {
    let answered = false;
    void host.call("mount", "panes", "shaped", {}).then(() => void (answered = true));
    // Its timers are the mount's own turns and the push of its state, one per `STATE_MS`.
    while (!answered || faults.length === 0 || held.pushes.length === 0)
      await act(async () => (jest.advanceTimersByTime(STATE_MS), void (await new Promise((turn) => setImmediate(turn)))));
  } finally {
    jest.useRealTimers();
    console.error = quiet;
  }
  expect(faults.map((f) => f.message)).toEqual(["the old shape"]);
  expect(document.getElementById("root")!.textContent).toBe("clean");
  expect(held.pushes.at(-1)).toBe('{"state":{"v":{"ok":true}},"scroll":{}}');
  host.close();
});
