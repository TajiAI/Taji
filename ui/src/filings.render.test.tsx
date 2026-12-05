// The filings viewer is a modal dialog: focus moves in on open, Esc closes it and focus goes back to what opened it.
// A restated cell's note closes on Esc and on a press outside it.
import { registerDom } from "@taji/kit/test/dom";
import { afterAll, afterEach, beforeAll, expect, test } from "bun:test";

registerDom("http://localhost/app/");
const { act, createElement, useState } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { Viewer } = await import("../../plugins/reference/ui/filings/Viewer");
const { FinTable } = await import("../../plugins/reference/ui/Financials");
const { closeTopmost } = await import("@taji/plugin/host");

const realFetch = globalThis.fetch;
beforeAll(() => {
  globalThis.fetch = (() => new Promise<Response>(() => {})) as unknown as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = realFetch;
});

let root: ReturnType<typeof createRoot> | null = null;
afterEach(async () => {
  await act(async () => root?.unmount());
  document.body.replaceChildren();
});

const FILING = { accession: "0000000000-26-000001", cik: "1", company: "Acme", form: "10-Q", url: null, knowable_utc: 0 } as never;

function Opener() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button data-eid="opener" onClick={() => setOpen(true)}>
        Open
      </button>
      {open && <Viewer filing={FILING} onClose={() => setOpen(false)} />}
    </>
  );
}

test("opening the viewer moves focus into it, Esc closes it and focus returns to the opener", async () => {
  root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root!.render(createElement(QueryClientProvider, { client: new QueryClient() }, createElement(Opener))));
  const opener = document.querySelector<HTMLElement>('[data-eid="opener"]')!;
  opener.focus();
  await act(async () => opener.click());
  const viewer = document.querySelector<HTMLElement>('[data-eid="filings.viewer"]');
  expect(viewer?.getAttribute("role")).toBe("dialog");
  expect(viewer?.contains(document.activeElement)).toBe(true);
  await act(async () => void document.activeElement!.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
  expect(document.querySelector('[data-eid="filings.viewer"]')).toBeNull();
  expect(document.activeElement).toBe(opener);
});

// Float reads its corner token off the root.
document.documentElement.style.setProperty("--r-glass", "20px");
const VINTAGE = { value: 10, known: 0, accession: null };
const TABLE = { periods: ["2025"], lines: [{ name: "Revenue", values: [12], restated: [{ first: VINTAGE, latest: { ...VINTAGE, value: 12 } }] }] } as never;

test("a restated cell's note closes on Esc and on a press outside it, not on a press inside it", async () => {
  root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root!.render(createElement("div", { "data-eid": "outside" }, createElement(FinTable, { table: TABLE, eid: "t", label: "t" }))));
  const note = () => document.querySelector('[data-eid="financials.restated"]');
  const open = () => act(async () => document.querySelector<HTMLElement>(".fn-restated")!.click());
  const press = (target: Element) => act(async () => void target.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true })));
  await open();
  expect(note()).not.toBeNull();
  await press(note()!);
  expect(note()).not.toBeNull();
  await act(async () => void closeTopmost());
  expect(note()).toBeNull();
  await open();
  await press(document.querySelector('[data-eid="outside"]')!);
  expect(note()).toBeNull();
});
