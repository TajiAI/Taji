import { afterEach, expect, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";

globalThis.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;

registerDom();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { setFocused } = await import("./focus");
const { default: TableView, wantDownload } = await import("./TableView");

const rows = [100, 101, 102].map((c, i) => ({ t: 1_700_000_000 + i * 86_400, o: c, h: c, l: c, c, v: 1000 }));
setFocused({ rows, groups: [], price: (v: number) => v.toFixed(2), symbol: "SPY", exchange: "AMEX", description: null, timeframe: "1D", daily: true, zone: "UTC" } as never);

afterEach(() => {
  wantDownload(false);
  document.body.innerHTML = "";
});

test("wantDownload opens the export dialog on mount and clears the flag, and also opens when already mounted", async () => {
  document.documentElement.style.setProperty("--r-glass-dialog", "12px");
  const host = document.body.appendChild(document.createElement("div"));
  let root = createRoot(host);

  // Asked before mount (chart.downloadData@1 -> wantDownload(); openPane("table")).
  wantDownload();
  await act(async () => root.render(<TableView />));
  expect(document.querySelector('[data-eid="table.export"]')).not.toBeNull();

  // Consumed on mount: closing and reopening the pane must not pop the export dialog again.
  await act(async () => root.unmount());
  root = createRoot(host);
  await act(async () => root.render(<TableView />));
  expect(document.querySelector('[data-eid="table.export"]')).toBeNull();

  // Asked while TableView is already mounted.
  await act(async () => {
    wantDownload();
  });
  expect(document.querySelector('[data-eid="table.export"]')).not.toBeNull();

  await act(async () => root.unmount());
});

test("Download chart data offers ISO 8601 times first", async () => {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  wantDownload();
  await act(async () => root.render(<TableView />));
  expect(document.querySelector('[data-eid="table.export"]')!.textContent).toContain("ISO time");
  await act(async () => root.unmount());
});
