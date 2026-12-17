import { expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import { mockModule } from "@taji/kit/test/mockModule";

// The chart the window watches publishes its state for sibling panes, even when another pane holds focus.
const seen: { paneId: number; watched?: boolean }[] = [];
await mockModule(Bun.resolveSync("./Pane", import.meta.dir), () => ({ default: (props: { paneId: number; watched?: boolean }) => (seen.push(props), null) }));
await mockModule(Bun.resolveSync("./BottomBar", import.meta.dir), () => ({ default: () => null }));
const { default: plugin } = await import("./plugin");
const Body = plugin.panes!.find((pane) => pane.kind === "chart")!.Body;

test("a chart is watched when the host's chart is its node, focused or not", () => {
  const at = { deskId: "d", place: "d/1", active: false, maximized: false, onMaximize: null, linked: false };
  renderToStaticMarkup(<Body {...at} paneId={1} chart="desk/d/chart/1" />);
  renderToStaticMarkup(<Body {...at} paneId={2} chart="desk/d/chart/1" />);
  expect(seen.map(({ paneId, watched }) => [paneId, watched])).toEqual([[1, true], [2, false]]);
});
