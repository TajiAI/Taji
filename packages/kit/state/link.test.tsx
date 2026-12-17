import { expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import { LinkNow, useRefused, type Link } from "./link";

function Probe() {
  const down = useRefused("Orders");
  return <i data-refused={down.refused}>{down.line}</i>;
}
const shown = (link: Link) =>
  renderToStaticMarkup(
    <LinkNow.Provider value={link}>
      <Probe />
    </LinkNow.Provider>,
  );

test("a commit is refused while the link is down", () => {
  expect(shown({ state: "off", heard: "2:41 PM", stale: false })).toContain("Can&#x27;t reach your device · last heard 2:41 PM");
});

test("a commit is refused while the socket is open but nothing has been heard for 15 s, over the stale line", () => {
  const html = shown({ state: "on", heard: "2:41 PM", stale: true });
  expect(html).toContain('data-refused="true"');
  expect(html).toContain("Your device has not been heard from since 2:41 PM. Orders are refused, not queued.");
});

test("a commit is not refused while the link is on and fresh, its line an empty status region already in the tree", () => {
  const html = shown({ state: "on", heard: "2:41 PM", stale: false });
  expect(html).toMatch(/<p role="status" class="said-live ph-refusal" data-eid="ph.refusal" id="[^"]*"><\/p>/);
  expect(html).toContain('data-refused="false"');
});

test("the desktop window's words name Taji, not a device, while the link is down or stale", () => {
  const off = shown({ state: "off", heard: "2:41 PM", stale: false, window: true });
  expect(off).toContain("Taji isn&#x27;t answering · last heard 2:41 PM. Orders at your broker keep working. Orders are refused, not queued.");
  expect(off).not.toContain("device");
  const stale = shown({ state: "on", heard: "2:41 PM", stale: true, window: true });
  expect(stale).toContain('data-refused="true"');
  expect(stale).toContain("Taji has not answered since 2:41 PM. Orders are refused, not queued.");
});
