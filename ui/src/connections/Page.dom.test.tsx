import { afterEach, expect, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";
import coverage from "../../../engine/crates/taji/tests/fixtures/wire/data-coverage.json";
import equity from "../../../engine/crates/taji/tests/fixtures/wire/data-coverage-equity.json";
import linked from "../../../engine/crates/taji/tests/fixtures/wire/link-linked.json";
import forms from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";
import panels from "../../../engine/crates/taji/tests/fixtures/wire/data-panels.json";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import type { LinkNode } from "@taji/plugin";

registerDom();
const reducedMotion = (media: string) => ({ media, matches: media.includes("reduced-motion"), addEventListener() {}, removeEventListener() {} });
Object.assign(globalThis, { matchMedia: reducedMotion });
window.matchMedia = reducedMotion as unknown as typeof window.matchMedia;
globalThis.fetch = (() => new Promise<Response>(() => {})) as unknown as typeof fetch;

const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const Connections = (await import("./Page")).default;

let host: HTMLElement | null = null;
let mounted: ReturnType<typeof createRoot> | null = null;
let activeClient: InstanceType<typeof QueryClient> | null = null;

afterEach(async () => {
  if (mounted) await act(async () => mounted!.unmount());
  activeClient?.clear();
  host?.remove();
  mounted = null;
  activeClient = null;
  host = null;
});

test("opening a provider moves focus to its page's heading; closing it returns focus to the row that opened it", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, gcTime: Infinity } } });
  activeClient = client;
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  client.setQueryData(["read", "data/coverage"], coverage);
  client.setQueryData(["read", "data/coverage/equity"], equity);
  client.setQueryData(["read", "data/panels"], panels);
  // The window's keymap listens from before the page mounts (`bindKeys`): what it sees of each Escape, prevented or not.
  const windowSaw: boolean[] = [];
  const keymap = (event: KeyboardEvent) => void windowSaw.push(event.defaultPrevented);
  window.addEventListener("keydown", keymap);
  host = document.body.appendChild(document.createElement("div"));
  mounted = createRoot(host);
  await act(async () =>
    mounted!.render(
      <QueryClientProvider client={client}>
        <Connections link={linked as unknown as LinkNode} onAgent={() => {}} />
      </QueryClientProvider>,
    ),
  );

  // The row's open spans it; Link or a state sits above it.
  const alpacaRow = () => host!.querySelector<HTMLElement>('[data-eid="prov.alpaca.open"]')!;
  alpacaRow().focus();
  await act(async () => alpacaRow().click());
  const alpacaH2 = host.querySelector<HTMLElement>('[data-eid="prov.page.alpaca"] h2');
  expect(alpacaH2).not.toBeNull();
  expect(document.activeElement === alpacaH2).toBe(true);
  // The page stands in place of the cards.
  expect(host.querySelector('[data-eid="cx.brokerages"]')).toBeNull();

  // Closing via Back returns focus to the row that opened it.
  await act(async () => host!.querySelector<HTMLElement>('[data-eid="prov.page.back"]')!.click());
  expect(host.querySelector('[data-eid="prov.page.alpaca"]')).toBeNull();
  expect(document.activeElement === alpacaRow()).toBe(true);

  // Re-open Alpaca and close via Escape: returns focus to Alpaca's row.
  await act(async () => alpacaRow().click());
  expect(document.activeElement === host.querySelector('[data-eid="prov.page.alpaca"] h2')).toBe(true);
  // The page's own Escape reaches the window's keymap prevented, so it does not also leave the page for the desk;
  // with nothing of its own to close, Escape is the window's.
  const escape = () => new KeyboardEvent("keydown", { key: "Escape", cancelable: true });
  await act(async () => window.dispatchEvent(escape()));
  expect(host.querySelector('[data-eid="prov.page.alpaca"]')).toBeNull();
  expect(document.activeElement === alpacaRow()).toBe(true);
  await act(async () => window.dispatchEvent(escape()));
  window.removeEventListener("keydown", keymap);
  expect(windowSaw.slice(-2)).toEqual([true, false]);

  // An unlinked row opens its page too: its Link in its form's words, what linking adds, and its Coverage.
  expect(host.querySelector('[data-eid="prov.schwab.link"]')).not.toBeNull();
  await act(async () => host!.querySelector<HTMLElement>('[data-eid="prov.schwab.open"]')!.click());
  const schwab = host.querySelector<HTMLElement>('[data-eid="prov.page.schwab"]')!;
  expect(schwab.querySelector('[data-eid="prov.page.status"]')!.textContent).toBe("Not linked");
  expect(schwab.querySelector('[data-eid="prov.page.link.schwab"]')).not.toBeNull();
  expect(schwab.querySelector('[data-eid="prov.page.adds"]')).not.toBeNull();
  expect(schwab.querySelector('[data-eid="prov.page.classes"]')).not.toBeNull();
  expect(schwab.querySelector('[data-eid="prov.page.unlink"]')).toBeNull();
  expect(schwab.querySelector('[data-eid="prov.page.use"]')).toBeNull();
  await act(async () => host!.querySelector<HTMLElement>('[data-eid="prov.page.back"]')!.click());
});

test("Compare coverage opens the matrix in place of the cards; Back and Escape close it, focus back on the act", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, gcTime: Infinity } } });
  activeClient = client;
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  client.setQueryData(["read", "data/coverage"], coverage);
  client.setQueryData(["read", "data/coverage/equity"], equity);
  client.setQueryData(["read", "data/panels"], panels);
  host = document.body.appendChild(document.createElement("div"));
  mounted = createRoot(host);
  await act(async () =>
    mounted!.render(
      <QueryClientProvider client={client}>
        <Connections link={linked as unknown as LinkNode} onAgent={() => {}} />
      </QueryClientProvider>,
    ),
  );
  const find = (eid: string) => host!.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
  expect(find("compare")).toBeNull();
  await act(async () => find("prov.compare")!.click());
  expect(find("compare")).not.toBeNull();
  expect(find("data.equity")).not.toBeNull();
  await act(async () => find("compare.back")!.click());
  expect(find("compare")).toBeNull();
  expect(document.activeElement === find("prov.compare")).toBe(true);

  await act(async () => find("prov.compare")!.click());
  await act(async () => window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", cancelable: true })));
  expect(find("compare")).toBeNull();
  expect(document.activeElement === find("prov.compare")).toBe(true);
});
