// `frame(loader)`: the port is connected before the loader runs, so a module that fails to load leaves a frame that
// still answers the host, having said no `hello`, and the fault is reported instead, marked `render`. A body that throws, and an unhandled
// rejection, are reported once per message too, the body's marked `render` once nothing of it is drawn. The frame takes the pane's declared state at boot, and `mount` answers once drawn.
// A body reads `usePaneShown` false while the host says the pane is hidden, and is first drawn with the last props heard before it was.
import { afterAll, expect, jest, test } from "bun:test";
import type { Plugin } from "../plugin";
import { registerDom, until } from "@taji/kit/test/dom";

registerDom();
const { act, useState } = await import("react");
const { frame, served } = await import("./boot");
const { connect } = await import("./channel");
const { setTransport } = await import("../state/transport");
const { STATE_MS, usePaneState } = await import("../state/paneState");
const { useNode } = await import("../state/store");
const { Refused } = await import("../state/wire");
const { usePaneShown } = await import("../ui/shown");
const { RENDERED_WAIT_MS } = await import("./boot");

afterAll(() => setTransport(null));

test("a loader that rejects sends no hello and leaves the port connected", async () => {
  document.body.append(Object.assign(document.createElement("div"), { id: "root" }));
  const failed = new Error("the pane's module failed to load");
  const { port1, port2 } = new MessageChannel();
  let hellos = 0;
  const faults: { message: string; render: boolean }[] = [];
  const host = connect(port2, { hello: () => void hellos++, fault: (f) => void faults.push(f as { message: string; render: boolean }) });
  const started = frame(() => Promise.reject(failed));
  dispatchEvent(new MessageEvent("message", { source: window, ports: [port1] }));
  await started;
  expect(await host.call("closeTopmost")).toBe(false);
  expect(faults.map((f) => [f.message, f.render])).toEqual([[failed.message, true]]);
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
  const faults: { message: string; stack: string; render: boolean }[] = [];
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

test("a body that throws is reported once across renders, marked render, and draws nothing: the host draws its fault", async () => {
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
  expect(faults.map((f) => [f.message, f.render])).toEqual([["the body threw", true]]);
  expect(document.getElementById("root")!.textContent).toBe("");
  host.close();
});

test("an unhandled rejection is reported", async () => {
  const { host, faults } = await up({ id: "t2" } as Plugin);
  const reason = new Error("nobody caught this");
  dispatchEvent(Object.assign(new Event("unhandledrejection"), { reason }));
  await until(() => faults.length > 0);
  expect(faults.map((f) => [f.message, f.render])).toEqual([["nobody caught this", false]]);
  host.close();
});

test("a refused read is a sentence where a pane draws it, and is reported to its author with its route and status", async () => {
  const { host, faults } = await up({ id: "t3" } as Plugin);
  const reason = new Refused("get/acme.levels", 501, { error: "not_served", reason: "no provider serves it" });
  expect(reason.message).toBe("No provider serves it");
  dispatchEvent(Object.assign(new Event("unhandledrejection"), { reason }));
  await until(() => faults.length > 0);
  expect(faults.map((f) => f.message)).toEqual(["read get/acme.levels: 501: No provider serves it"]);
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

test("a body told it is hidden reads usePaneShown false, is not handed that prop, nor the names and tapes its frame is, and keeps its own state", async () => {
  const Shown = (props: object) => {
    const [first] = useState(() => mounts++);
    return <p>{[usePaneShown(), Object.keys(props).join(), first].join(" ")}</p>;
  };
  let mounts = 0;
  const { host } = await up({ id: "s6", panes: [{ kind: "shown", Body: Shown }] } as unknown as Plugin, holding(null).serve);
  const text = () => document.getElementById("root")!.textContent;
  await mounted(host, "shown");
  expect(text()).toBe("true  0");
  void host.call("props", { chart: null, hidden: true, providers: [], tapes: [] });
  await until(() => text() !== "true  0");
  expect(text()).toBe("false chart 0");
  void host.call("props", { chart: null });
  await until(() => text() !== "false chart 0");
  expect(text()).toBe("true chart 0");
  host.close();
});

test("props that change before the body is drawn are the ones it is drawn with, once", async () => {
  const plugin = { id: "s7", panes: [{ kind: "shown", Body: () => null }] } as unknown as Plugin;
  const booted = Promise.withResolvers<void>();
  const drawn: unknown[] = [];
  const { mount, props } = served(Promise.resolve(plugin), (_body, given) => void drawn.push(given), booted.promise);
  // Its tab opened while the frame still boots.
  const mounting = mount("panes", "shown", { chart: "a", hidden: true });
  const told = [props({ chart: "b", hidden: true }), props({ chart: "b" })];
  booted.resolve();
  await Promise.all([mounting, ...told]);
  expect(drawn).toEqual([{ chart: "b" }]);
  await props({ chart: "c" });
  expect(drawn).toEqual([{ chart: "b" }, { chart: "c" }]);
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

test("a body that throws on handed state is drawn again without it, with one fault the frame drew past", async () => {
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
  expect(faults.map((f) => [f.message, f.render])).toEqual([["the old shape", false]]);
  expect(document.getElementById("root")!.textContent).toBe("clean");
  expect(held.pushes.at(-1)).toBe('{"state":{"v":{"ok":true}},"scroll":{}}');
  host.close();
});

test("a body that throws on handed state and again without it is reported twice, the second marked render", async () => {
  const Bad = () => {
    usePaneState("v", 0);
    throw new Error("always");
  };
  const { host, faults } = await up({ id: "s5", panes: [{ kind: "bad", Body: Bad }] } as unknown as Plugin, holding('{"state":{"v":1},"scroll":{}}').serve);
  const quiet = console.error;
  console.error = () => {};
  jest.useFakeTimers();
  try {
    let answered = false;
    void host.call("mount", "panes", "bad", {}).then(() => void (answered = true));
    // As above: the mount's own turns.
    while (!answered || faults.length < 2)
      await act(async () => (jest.advanceTimersByTime(STATE_MS), void (await new Promise((turn) => setImmediate(turn)))));
  } finally {
    jest.useRealTimers();
    console.error = quiet;
  }
  expect(faults.map((f) => [f.message, f.render])).toEqual([["always", false], ["always", true]]);
  host.close();
});
