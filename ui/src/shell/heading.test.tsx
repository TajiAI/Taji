import { afterEach, expect, test } from "bun:test";
import { act } from "react";
import { registerDom } from "@taji/kit/test/dom";

if (!("document" in globalThis)) registerDom();
const { createRoot } = await import("react-dom/client");
const { useArrival } = await import("./heading");

let root: ReturnType<typeof createRoot> | null = null;
let host: HTMLElement | null = null;
let arrive: () => void = () => {};

/** The frame's centre holding a page's heading only while the view is a page. */
function Probe({ view }: { view: string }) {
  arrive = useArrival(view);
  return <main className="fr-center">{view === "desk" ? <button type="button">desk</button> : <h1 tabIndex={-1}>Connections</h1>}</main>;
}
const show = (view: string) => act(() => root!.render(<Probe view={view} />));

afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
  host = null;
});

test("a view the user opens moves focus to the new page's heading; a view that arrives unasked leaves focus alone", () => {
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  show("desk");
  act(() => arrive());
  show("connections");
  expect(document.activeElement?.tagName).toBe("H1");

  (document.activeElement as HTMLElement).blur();
  show("desk");
  show("connections");
  expect(document.activeElement?.tagName).toBe("BODY");
});
