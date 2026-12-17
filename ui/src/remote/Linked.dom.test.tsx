// The link's words change only when a reader shows them: a fresh link's last-heard minute ticking renders no reader.
import { expect, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";
import { mockModule } from "@taji/kit/test/mockModule";
import type { Link } from "@taji/kit/state/link";

registerDom();
let heard = { at: Date.UTC(2026, 11, 7, 15, 0, 30), stale: false };
await mockModule(Bun.resolveSync("@taji/plugin", import.meta.dir), () => ({ useConnection: () => "open", useDisplayTz: () => "America/New_York" }));
await mockModule(Bun.resolveSync("@taji/plugin/host", import.meta.dir), () => ({ useLastHeard: () => heard }));
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { useLink } = await import("@taji/kit/state/link");
const { default: Linked } = await import("./Linked");

test("frames heard across a minute render no reader of a fresh link; gone stale, the reader reads when it was last heard", async () => {
  const read: Link[] = [];
  const reader = h(() => (read.push(useLink()), null));
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  const show = () => act(async () => root.render(h(Linked, { window: true, children: reader })));
  await show();
  heard = { at: Date.UTC(2026, 11, 7, 15, 1, 5), stale: false };
  await show();
  expect(read).toHaveLength(1);
  heard = { ...heard, stale: true };
  await show();
  expect(read.at(-1)).toEqual({ state: "on", heard: "10:01 AM", stale: true, window: true });
  await act(async () => root.unmount());
});
