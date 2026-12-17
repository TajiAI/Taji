// The kernel strip: a heard study frame lights tests with the run's readout, read after the frame; the desk's working
// turn shimmers it; the hold lapses to no segment lit, the readout kept.
import { mountIn, registerDom, until } from "@taji/kit/test/dom";
import { expect, test } from "bun:test";
import { mockModule } from "@taji/kit/test/mockModule";

registerDom("http://localhost/app/");

const STUDY = "desk/a/studies/s1";
const RUN = { state: "done", done: 12, of: 12, card: { rows: [{ all: { n: 34 } }], variant: 1, variants: 1, not_point_in_time: null }, elapsed_ms: 1449 };
globalThis.fetch = (async (url: string) => (String(url) === `/read/${STUDY}` ? Response.json(RUN) : new Promise<Response>(() => {}))) as unknown as typeof fetch;

const at = (spec: string) => Bun.resolveSync(spec, import.meta.dir);
await mockModule(at("../agent/Chat"), () => ({ useChat: () => ({ deskId: "a" }) }));
await mockModule(at("../agent/takeaway/Thread"), () => ({ useTurn: () => ({ live: true }) }));
const { act } = await import("react");
const { heard } = await import("@taji/plugin/test");
const { HOLD_MS } = await import("./strip");
const { default: KernelStrip } = await import("./KernelStrip");

test("a heard study frame lights tests with its readout, busy while the turn is live; the hold lapses to none", async () => {
  const host = await mountIn(<KernelStrip />);
  const lit = () => [...host.querySelectorAll(".kernel-strip span[data-lit]")].map((one) => one.textContent);
  const readout = () => host.querySelector(".kernel-readout")!;
  expect([...host.querySelectorAll(".kernel-strip span")].map((one) => one.textContent)).toEqual(["data", "keys", "figures", "tests", "orders"]);
  expect(lit()).toEqual([]);

  heard("changed", { seq: 1, paths: [{ path: STUDY }] });
  await until(() => lit().length > 0);
  expect(lit()).toEqual(["tests"]);
  expect(readout().textContent).toBe("34 events · point-in-time · 1.4 s");
  expect(readout().hasAttribute("data-busy")).toBe(true);

  await act(() => Bun.sleep(HOLD_MS));
  await until(() => lit().length === 0);
  expect(readout().textContent).toBe("34 events · point-in-time · 1.4 s");
});
