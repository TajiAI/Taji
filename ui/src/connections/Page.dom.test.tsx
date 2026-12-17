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
  // Its heading takes focus, as a provider's page's does: never the body.
  expect(document.activeElement === find("compare.title")).toBe(true);
  expect(find("data.equity")).not.toBeNull();
  await act(async () => find("compare.back")!.click());
  expect(find("compare")).toBeNull();
  expect(document.activeElement === find("prov.compare")).toBe(true);

  await act(async () => find("prov.compare")!.click());
  await act(async () => window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", cancelable: true })));
  expect(find("compare")).toBeNull();
  expect(document.activeElement === find("prov.compare")).toBe(true);
});

test("each entry lands on the cards: a provider's page left open does not come back when Connections is entered again", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, gcTime: Infinity } } });
  activeClient = client;
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  client.setQueryData(["read", "data/coverage"], coverage);
  client.setQueryData(["read", "data/coverage/equity"], equity);
  client.setQueryData(["read", "data/panels"], panels);
  host = document.body.appendChild(document.createElement("div"));
  const enter = async () => {
    mounted = createRoot(host!);
    await act(async () =>
      mounted!.render(
        <QueryClientProvider client={client}>
          <Connections link={linked as unknown as LinkNode} onAgent={() => {}} />
        </QueryClientProvider>,
      ),
    );
  };
  await enter();
  await act(async () => host!.querySelector<HTMLElement>('[data-eid="prov.alpaca.open"]')!.click());
  expect(host.querySelector('[data-eid="prov.page.alpaca"]')).not.toBeNull();
  // Account › Settings, then Account › Connections: the view unmounts and mounts again.
  await act(async () => mounted!.unmount());
  await new Promise((tick) => setTimeout(tick));
  await enter();
  expect(host.querySelector('[data-eid="prov.page.alpaca"]')).toBeNull();
  expect(host.querySelector('[data-eid="cx.brokerages"]')).not.toBeNull();
});

test("a page the address names survives StrictMode's dev unmount and remount", async () => {
  const { StrictMode } = await import("react");
  const { pick } = await import("./Page");
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, gcTime: Infinity } } });
  activeClient = client;
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  client.setQueryData(["read", "data/coverage"], coverage);
  client.setQueryData(["read", "data/panels"], panels);
  pick({ kind: "provider", key: "alpaca" });
  host = document.body.appendChild(document.createElement("div"));
  mounted = createRoot(host);
  await act(async () =>
    mounted!.render(
      <StrictMode>
        <QueryClientProvider client={client}>
          <Connections link={linked as unknown as LinkNode} onAgent={() => {}} />
        </QueryClientProvider>
      </StrictMode>,
    ),
  );
  await new Promise((tick) => setTimeout(tick));
  expect(host.querySelector('[data-eid="prov.page.alpaca"]')).not.toBeNull();
  await act(async () => host!.querySelector<HTMLElement>('[data-eid="prov.page.back"]')!.click());
});

test("arrow keys rove a card's rows: one tab stop per card, ↑/↓ and Home/End move it, a row's acts stay a Tab away", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, gcTime: Infinity } } });
  activeClient = client;
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  client.setQueryData(["read", "data/coverage"], coverage);
  client.setQueryData(["read", "data/panels"], panels);
  const channel = (id: string, name: string) => ({ id, name, fields: [], inbound: true, state: "unlinked", error: null, qr: null, code: null, pair: null, owner: null, last_sent_utc: null });
  client.setQueryData(["read", "channels"], [channel("discord", "Discord"), channel("slack", "Slack"), channel("webhook", "Webhook")]);
  host = document.body.appendChild(document.createElement("div"));
  mounted = createRoot(host);
  await act(async () =>
    mounted!.render(
      <QueryClientProvider client={client}>
        <Connections link={linked as unknown as LinkNode} onAgent={() => {}} />
      </QueryClientProvider>,
    ),
  );
  const card = (eid: string) => host!.querySelector<HTMLElement>(`[data-eid="${eid}"]`)!;
  const rows = (eid: string) => [...card(eid).querySelectorAll<HTMLElement>(".cx-rows > .cx-row")];
  /** A row's stop: its open, or its one act where it opens no page (a channel's). */
  const stop = (row: HTMLElement) => row.querySelector<HTMLElement>(".cx-open") ?? row.querySelector<HTMLElement>("button")!;
  const tabbable = (eid: string) => [...card(eid).querySelectorAll<HTMLElement>(".cx-rows button, .cx-rows [tabindex]")].filter((el) => el.tabIndex >= 0);
  const press = async (key: string) =>
    act(async () => void (document.activeElement as HTMLElement).dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true })));

  for (const eid of ["cx.brokerages", "cx.data", "cx.channels"]) {
    const all = rows(eid);
    expect(all.length).toBeGreaterThan(2);
    // One row in the tab order: the first's stop and its acts; every other row's controls are -1.
    expect(tabbable(eid).every((el) => all[0]!.contains(el))).toBe(true);
    expect(stop(all[0]!).tabIndex).toBe(0);
    stop(all[0]!).focus();
    await press("ArrowDown");
    expect(document.activeElement === stop(all[1]!)).toBe(true);
    expect(tabbable(eid).every((el) => all[1]!.contains(el))).toBe(true);
    await press("ArrowUp");
    expect(document.activeElement).toBe(stop(all[0]!));
    await press("ArrowUp");
    expect(document.activeElement).toBe(stop(all[0]!));
    await press("End");
    expect(document.activeElement).toBe(stop(all.at(-1)!));
    await press("Home");
    expect(document.activeElement).toBe(stop(all[0]!));
  }
  // From an act inside a row (Brokerages' Link) ↓ goes on to the next row's stop.
  const broker = rows("cx.brokerages");
  const linkAct = broker.find((row) => row.querySelector(".cx-trail button"))!;
  const at = broker.indexOf(linkAct);
  stop(linkAct).focus();
  linkAct.querySelector<HTMLElement>(".cx-trail button")!.focus();
  expect(linkAct.querySelector<HTMLElement>(".cx-trail button")!.tabIndex).toBe(0);
  if (at < broker.length - 1) {
    await press("ArrowDown");
    expect(document.activeElement).toBe(stop(broker[at + 1]!));
  }
});

test("a down row's Reopen posts `link/data/reopen` with its provider and does not open its page", async () => {
  const posts: [string, unknown][] = [];
  const real = globalThis.fetch;
  // A read stays on its way, as the file's other tests hold it; a verb answers 200.
  globalThis.fetch = ((url: string, init?: RequestInit) => {
    if (init?.method !== "POST") return new Promise<Response>(() => {});
    posts.push([String(url), JSON.parse(String(init.body))]);
    return Promise.resolve(Response.json({}));
  }) as unknown as typeof fetch;
  try {
    const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, gcTime: Infinity, staleTime: Infinity } } });
    activeClient = client;
    client.setQueryData(["read", "link/forms"], forms);
    client.setQueryData(["read", "plugins"], root.plugins);
    client.setQueryData(["read", "data/coverage"], coverage);
    client.setQueryData(["read", "data/coverage/equity"], equity);
    client.setQueryData(["read", "data/panels"], panels);
    client.setQueryData(["read", "data/liveness"], { state: "live", last_tick_utc: null, upstreams: [], down: [{ provider: "edgar", reason: "Sign in to EDGAR in its window", reopen: true }] });
    host = document.body.appendChild(document.createElement("div"));
    mounted = createRoot(host);
    await act(async () =>
      mounted!.render(
        <QueryClientProvider client={client}>
          <Connections link={linked as unknown as LinkNode} onAgent={() => {}} />
        </QueryClientProvider>,
      ),
    );
    await act(async () => host!.querySelector<HTMLElement>('[data-eid="prov.edgar.reopen"]')!.click());
    expect(posts.filter(([url]) => url.endsWith("/verb/link/data/reopen")).map(([, body]) => body)).toEqual([{ provider: "edgar" }]);
    expect(host.querySelector('[data-eid="prov.page.edgar"]')).toBeNull();
  } finally {
    globalThis.fetch = real;
  }
});

test("a row's Delayed chip is the kernel's delays: late on every class it serves, Delayed; on some, those classes", async () => {
  const { FRESHNESS } = await import("../../mock/fixtures");
  const { setProviders } = await import("@taji/kit/link/forms");
  // The window names providers off `plugins` (`followPlugins`).
  setProviders(root.plugins as Parameters<typeof setProviders>[0]);
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, gcTime: Infinity } } });
  activeClient = client;
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  client.setQueryData(["read", "data/coverage"], coverage);
  client.setQueryData(["read", "data/panels"], panels);
  client.setQueryData(["read", "data/freshness"], FRESHNESS);
  host = document.body.appendChild(document.createElement("div"));
  mounted = createRoot(host);
  await act(async () =>
    mounted!.render(
      <QueryClientProvider client={client}>
        <Connections link={linked as unknown as LinkNode} onAgent={() => {}} />
      </QueryClientProvider>,
    ),
  );
  await act(async () => host!.querySelector<HTMLElement>('[data-eid="cx.data.free.show"]')!.click());
  const chip = (key: string) => host!.querySelector<HTMLElement>(`[data-eid="prov.${key}.delayed"]`);
  // Yahoo: equities live, futures 600 s.
  expect(chip("yahoo")!.textContent).toBe("D· Futures 10m");
  expect(chip("yahoo")!.dataset.tip).toBe("Delayed data: Yahoo Finance is 10 min delayed on futures");
  // Alpaca: equities 900 s, crypto live.
  expect(chip("alpaca")!.textContent).toBe("D· Equities 15m");
  // Late on every class it serves: Delayed.
  client.setQueryData(["read", "data/freshness"], { ...FRESHNESS, delays: { ...FRESHNESS.delays, yahoo: [{ class: "equity", lag_s: 900 }, { class: "future", lag_s: 600 }] } });
  await act(async () => new Promise((tick) => setTimeout(tick)));
  expect(chip("yahoo")!.textContent).toBe("D· Delayed 10m");
  // Absent from `delays`: no chip.
  expect(chip("databento")).toBeNull();
});
