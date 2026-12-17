import { afterEach, expect, test } from "bun:test";
import { act } from "react";
import { registerDom } from "@taji/kit/test/dom";

if (!("document" in globalThis)) registerDom();
const { createRoot } = await import("react-dom/client");
const { default: Said, useSaid } = await import("@taji/kit/ui/Said");

let root: ReturnType<typeof createRoot> | null = null;
let host: HTMLElement | null = null;

afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
  host = null;
});

test("Said keeps the same role=status DOM node across empty -> refusal -> empty transitions", () => {
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  act(() => root!.render(<Said className="tb-said" data-eid="layouts.said">{null}</Said>));

  const node = host.querySelector('[role="status"]');
  expect(node).not.toBeNull();
  expect(node?.textContent).toBe("");
  expect(node?.childNodes.length).toBe(0);

  act(() => root!.render(<Said className="tb-said" data-eid="layouts.said">Layout limit reached</Said>));
  expect(host.querySelector('[role="status"]')).toBe(node);
  expect(node?.textContent).toBe("Layout limit reached");

  act(() => root!.render(<Said className="tb-said" data-eid="layouts.said">{null}</Said>));
  expect(host.querySelector('[role="status"]')).toBe(node);
  expect(node?.textContent).toBe("");
  expect(node?.childNodes.length).toBe(0);
});

test("useSaid + Said replaces the keyed child node when say('x') is called twice, keeping the same region node", () => {
  let sayNow: (text: string | null) => void = () => {};
  function Probe() {
    const [said, say] = useSaid();
    sayNow = say;
    return <Said className="tb-said" data-eid="probe.said" said={said} />;
  }
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  act(() => root!.render(<Probe />));

  const region = host.querySelector('[data-eid="probe.said"]');
  expect(region?.getAttribute("role")).toBe("status");
  expect(region?.childNodes.length).toBe(0);

  act(() => sayNow("x"));
  expect(host.querySelector('[data-eid="probe.said"]')).toBe(region);
  const firstChild = region?.firstChild;
  expect(firstChild).not.toBeNull();
  expect(firstChild?.textContent).toBe("x");

  act(() => sayNow("x"));
  expect(host.querySelector('[data-eid="probe.said"]')).toBe(region);
  const secondChild = region?.firstChild;
  expect(secondChild).not.toBeNull();
  expect(secondChild?.textContent).toBe("x");
  expect(secondChild === firstChild).toBe(false);
});
