// The readout: a heard study frame's words, read after the frame, shown only while the desk's agent works; idle, nothing.
import { mountIn, registerDom, until } from "@taji/kit/test/dom";
import { expect, test } from "bun:test";
import { mockModule } from "@taji/kit/test/mockModule";

registerDom("http://localhost/app/");

const STUDY = "desk/a/studies/s1";
const RUN = { state: "done", done: 12, of: 12, card: { rows: [{ all: { n: 34 } }], variant: 1, variants: 1, not_point_in_time: null }, elapsed_ms: 1449 };
globalThis.fetch = (async (url: string) => (String(url) === `/read/${STUDY}` ? Response.json(RUN) : new Promise<Response>(() => {}))) as unknown as typeof fetch;

let live = true;
const at = (spec: string) => Bun.resolveSync(spec, import.meta.dir);
await mockModule(at("../agent/Chat"), () => ({ useChat: () => ({ deskId: "a" }) }));
await mockModule(at("../agent/takeaway/Thread"), () => ({ useTurn: () => ({ live }) }));
const { heard } = await import("@taji/plugin/test");
const { default: KernelStrip } = await import("./KernelStrip");

test("a heard study frame's readout shows while the turn is live; idle, nothing renders and no strip is drawn", async () => {
  const host = await mountIn(<KernelStrip />);
  const readout = () => host.querySelector('[data-eid="prompt.readout"]');
  expect(host.querySelector(".kernel-strip")).toBeNull();
  heard("changed", { seq: 1, paths: [{ path: STUDY }] });
  await until(() => readout()?.textContent === "34 events · point-in-time · 1.4 s");

  live = false;
  const idle = await mountIn(<KernelStrip />);
  expect(idle.innerHTML).toBe("");
});
