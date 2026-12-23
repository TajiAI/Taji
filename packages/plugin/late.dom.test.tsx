// `late` against React: a held body renders in the commit that opens it, a cold one behind its fallback, a failed load is
// asked again; and `warmLate` loads the bodies one at a time.
import { registerDom, until } from "@taji/kit/test/dom";
import { afterEach, expect, jest, test } from "bun:test";

registerDom();
const { act, Suspense } = await import("react");
const { createRoot } = await import("react-dom/client");
const { late, warmLate } = await import("./late");

type Module = { default: () => React.ReactElement };
const BODY: Module = { default: () => <b>body</b> };

let root: ReturnType<typeof createRoot> | null = null;
let host: HTMLElement;
afterEach(() => {
  if (root) act(() => root!.unmount());
  root = null;
  jest.useRealTimers();
});

/** One synchronous render, which flushes no promise: what the host holds after it is what the opening commit drew. */
function open(Body: React.ComponentType): string {
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  act(() => root!.render(<Suspense fallback={<i>waiting</i>}><Body /></Suspense>));
  return host.innerHTML;
}

test("after load(), the first open renders the body in its own commit, never the fallback", async () => {
  const Body = late(() => Promise.resolve(BODY));
  await Body.load();
  expect(open(Body)).toBe("<b>body</b>");
});

test("a cold open shows the fallback, then the body, and shares the one fetch with a load under way", async () => {
  let asked = 0;
  let land: (module: Module) => void = () => {};
  const Body = late(() => (asked++, new Promise<Module>((done) => (land = done))));
  const loading = Body.load();
  expect(open(Body)).toBe("<i>waiting</i>");
  await act(async () => {
    land(BODY);
    await loading;
  });
  await until(() => host.innerHTML === "<b>body</b>");
  expect(asked).toBe(1);
});

test("a load that failed is dropped: the open asks again and draws the body", async () => {
  let asked = 0;
  let land: (module: Module) => void = () => {};
  const Body = late(() => (asked++ === 0 ? Promise.reject(new Error("offline")) : new Promise<Module>((done) => (land = done))));
  await Body.load();
  open(Body);
  await act(async () => land(BODY));
  await until(() => host.innerHTML === "<b>body</b>");
  expect(asked).toBe(2);
});

test("warmLate loads the bodies not yet held one at a time, goes on past a failed one, and stops when told", async () => {
  const asked: string[] = [];
  const lands: Record<string, () => void> = {};
  const body = (name: string) => late(() => (asked.push(name), new Promise<Module>((done, fail) => (lands[name] = () => (name === "b" ? fail(new Error("offline")) : done(BODY))))));
  const held = body("held");
  const holding = held.load();
  lands.held!();
  await holding;
  for (const name of ["a", "b", "c", "d"]) body(name);
  asked.length = 0;

  jest.useFakeTimers();
  const idle = () => act(async () => void jest.advanceTimersByTime(200));
  const stop = warmLate();
  expect(asked).toEqual([]);
  for (const name of ["a", "b", "c"]) {
    await idle();
    expect(asked.at(-1)).toBe(name);
    // Idle again with this one still loading: no second load begins beside it.
    await idle();
    expect(asked.at(-1)).toBe(name);
    if (name === "c") stop();
    await act(async () => lands[name]!());
  }
  await idle();
  expect(asked).toEqual(["a", "b", "c"]);
});
