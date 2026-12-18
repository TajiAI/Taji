// The frames watchdog (D3): a frame silent past its window is hung once, a slow one that answers is not, and a stop
// kills through the window's door once, reports through one pane, and tells every held frame of the plugins that shared
// the process; a restart revives each held frame of the plugin.
import { afterEach, expect, jest, test } from "bun:test";
import { held, restart, stopped, watch } from "./hung";

const g = globalThis as { taji?: unknown };
afterEach(() => {
  delete g.taji;
  jest.useRealTimers();
});
const sleep = (ms: number) => new Promise((wake) => setTimeout(wake, ms));
/** Moves the faked clock `ms` one millisecond at a time, settling every answer due at each before the next, so the
 *  watchdog's verdict depends on the clock alone, never on how fast the runner schedules. */
async function pass(ms: number) {
  for (let at = 0; at < ms; at++) {
    jest.advanceTimersByTime(1);
    await new Promise((settled) => setImmediate(settled));
  }
}

test("a frame that never answers is hung once, past its window and not before", async () => {
  jest.useFakeTimers();
  let hung = 0;
  let pings = 0;
  const stop = watch(() => (pings++, new Promise(() => {})), () => void hung++, 10, 60);
  await pass(69);
  expect(hung).toBe(0);
  await pass(1);
  expect(hung).toBe(1);
  await pass(100);
  stop();
  expect([hung, pings]).toEqual([1, 1]);
});

test("a slow frame that answers each ping, or throws back, is never hung", async () => {
  jest.useFakeTimers();
  let hung = 0;
  let pings = 0;
  const stop = watch(() => (pings++ % 2 ? sleep(40).then(() => Promise.reject(new Error("no function ping"))) : sleep(40)), () => void hung++, 10, 60);
  await pass(300);
  stop();
  expect(hung).toBe(0);
  expect(pings).toBe(6);
});

test("a stop kills through the door once, tells the plugin's frames it hung and the plugins that shared it to remount", async () => {
  const asked: string[] = [];
  g.taji = { stop: async (plugin: string) => (asked.push(plugin), [plugin, "other"]) };
  const heard: string[] = [];
  const said = (who: string) => () => void heard.push(`${who} faulted`);
  const offs = [
    held("loop", (hung) => heard.push(`layer ${hung}`)),
    held("loop", (hung) => heard.push(`loop ${hung}`), said("loop")),
    held("loop", (hung) => heard.push(`loop' ${hung}`), said("loop'")),
    held("other", (hung) => heard.push(`other ${hung}`), said("other")),
    held("third", (hung) => heard.push(`third ${hung}`)),
  ];
  const [first, second] = await Promise.all([stopped("loop"), stopped("loop")]);
  expect([first, second]).toEqual([true, false]);
  expect(asked).toEqual(["loop"]);
  expect(heard.sort()).toEqual(["layer true", "loop faulted", "loop true", "loop' true", "other false"]);
  offs.forEach((off) => off());
  expect(await stopped("loop")).toBe(true);
  expect(heard.length).toBe(5);
});

test("a restart revives every held frame of that plugin alone: its panes, its home frame, its layers", () => {
  const heard: string[] = [];
  const offs = [
    held("loop", () => {}, undefined, () => heard.push("pane")),
    held("loop", () => {}, undefined, () => heard.push("layer")),
    held("other", () => {}, undefined, () => heard.push("other")),
  ];
  restart("loop");
  expect(heard).toEqual(["pane", "layer"]);
  offs.forEach((off) => off());
  restart("loop");
  expect(heard).toEqual(["pane", "layer"]);
});

test("with no door (a phone, a browser tab) nothing is stopped", async () => {
  expect(await stopped("loop")).toBe(false);
});
