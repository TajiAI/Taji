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

  const alpacaRow = () => host!.querySelector<HTMLElement>('[data-eid="prov.alpaca"]')!;
  alpacaRow().focus();
  await act(async () => alpacaRow().click());
  const alpacaH2 = host.querySelector<HTMLElement>('[data-eid="prov.page.alpaca"] h2');
  expect(alpacaH2).not.toBeNull();
  expect(document.activeElement === alpacaH2).toBe(true);

  // Switching directly to another linked provider moves focus to its heading.
  const yahooRow = () => host!.querySelector<HTMLElement>('[data-eid="prov.yahoo"]')!;
  await act(async () => yahooRow().click());
  const yahooH2 = host.querySelector<HTMLElement>('[data-eid="prov.page.yahoo"] h2');
  expect(yahooH2).not.toBeNull();
  expect(document.activeElement === yahooH2).toBe(true);

  // Closing via Back returns focus to the row that opened it.
  await act(async () => host!.querySelector<HTMLElement>('[data-eid="prov.page.back"]')!.click());
  expect(host.querySelector('[data-eid="prov.page.yahoo"]')).toBeNull();
  expect(document.activeElement === yahooRow()).toBe(true);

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

  // A linked provider's switch anchor is not a focusable Tab stop; the switch inside it is.
  const anchor = host.querySelector<HTMLElement>('[data-eid="prov.alpaca"] .prov-sw-anchor');
  expect(anchor).not.toBeNull();
  expect(anchor!.getAttribute("tabindex")).toBeNull();
  expect(host.querySelector<HTMLElement>('[data-eid="prov.alpaca.link"]')?.getAttribute("role")).toBe("switch");
});

const HELD = { off: false, bytes: 48_300_000, rows: [{ product: "chains", symbol: "equity:SPY", provider: "alpaca", refused: null, rows: 61_240, since: "2026-09-02", words: {} }] };

/** Connections mounted over the fixtures and a recorder read, at `columns` grid columns. */
async function mountWith(columns: string) {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, gcTime: Infinity } } });
  activeClient = client;
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  client.setQueryData(["read", "data/coverage"], coverage);
  client.setQueryData(["read", "data/coverage/equity"], equity);
  client.setQueryData(["read", "data/panels"], panels);
  client.setQueryData(["read", "recorder"], HELD);
  const real = window.getComputedStyle.bind(window);
  window.getComputedStyle = ((el: Element, pseudo?: string | null) => {
    const style = real(el, pseudo);
    return el.classList.contains("grid") ? new Proxy(style, { get: (to, key) => (key === "gridTemplateColumns" ? columns : Reflect.get(to, key)) }) : style;
  }) as typeof window.getComputedStyle;
  const scrolled: Element[] = [];
  Element.prototype.scrollIntoView = function (this: Element) {
    scrolled.push(this);
  };
  host = document.body.appendChild(document.createElement("div"));
  mounted = createRoot(host);
  await act(async () =>
    mounted!.render(
      <QueryClientProvider client={client}>
        <Connections link={linked as unknown as LinkNode} onAgent={() => {}} />
      </QueryClientProvider>,
    ),
  );
  return { scrolled, restore: () => (window.getComputedStyle = real) };
}

for (const [eid, page] of [["recorder", "recorder.page"], ["vault", "vault.page"]] as const) {
  test(`at one column, picking ${eid} scrolls its page into view and focuses its Back; Back returns focus to the row`, async () => {
    const { scrolled, restore } = await mountWith("400px");
    const row = () => host!.querySelector<HTMLElement>(`[data-eid="${eid}.row"]`)!;
    row().focus();
    await act(async () => row().click());
    expect(host!.querySelector(`[data-eid="${page}"]`)).not.toBeNull();
    expect(scrolled.some((el) => el.classList.contains("morph"))).toBe(true);
    expect(document.activeElement === host!.querySelector(`[data-eid="${page}.back"]`)).toBe(true);
    await act(async () => host!.querySelector<HTMLElement>(`[data-eid="${page}.back"]`)!.click());
    expect(host!.querySelector(`[data-eid="${page}"]`)).toBeNull();
    expect(document.activeElement === row()).toBe(true);
    restore();
  });
}

test("at two columns, picking the recorder neither scrolls nor moves focus to its Back", async () => {
  const { scrolled, restore } = await mountWith("320px 800px");
  await act(async () => host!.querySelector<HTMLElement>('[data-eid="recorder.row"]')!.click());
  expect(host!.querySelector('[data-eid="recorder.page"]')).not.toBeNull();
  expect(scrolled).toHaveLength(0);
  expect(document.activeElement === host!.querySelector('[data-eid="recorder.page.back"]')).toBe(false);
  restore();
});

test("the recorder's row list is no scroll region, however its box measures", async () => {
  const wide = Object.getOwnPropertyDescriptor(Element.prototype, "scrollWidth");
  Object.defineProperty(HTMLElement.prototype, "scrollWidth", { configurable: true, get: () => 600 });
  Object.defineProperty(HTMLElement.prototype, "clientWidth", { configurable: true, get: () => 400 });
  try {
    const { restore } = await mountWith("320px 800px");
    expect(host!.querySelector('[data-eid="recorder.list"] .tbl')).not.toBeNull();
    expect(host!.querySelector('[data-eid="recorder.list"] .tbl')!.hasAttribute("tabindex")).toBe(false);
    restore();
  } finally {
    delete (HTMLElement.prototype as unknown as Record<string, unknown>).scrollWidth;
    delete (HTMLElement.prototype as unknown as Record<string, unknown>).clientWidth;
    if (wide) Object.defineProperty(Element.prototype, "scrollWidth", wide);
  }
});

test("the tape's field adds an entry on Enter and Esc clears it, a chip's remove drops one, each sending the whole list; days clamp at 1, an emptied field sends none", async () => {
  const { RecorderPage } = await import("./Recorder");
  const { hold } = await import("@taji/plugin/state/settings");
  const sent: { key: string; value: unknown }[] = [];
  const real = globalThis.fetch;
  const node = { ...HELD, tape_bytes: 0, tape_days: 30 };
  globalThis.fetch = (async (url: string, init?: RequestInit) => {
    if (String(url).endsWith("/verb/ui/settings/set")) sent.push(JSON.parse(String(init!.body)));
    return Response.json(String(url).includes("/read/recorder") ? node : {});
  }) as unknown as typeof fetch;
  hold("recorder_tape", ["equity:SPY", "SPY?"]);
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, gcTime: Infinity } } });
  activeClient = client;
  client.setQueryData(["read", "recorder"], node);
  host = document.body.appendChild(document.createElement("div"));
  mounted = createRoot(host);
  try {
    await act(async () =>
      mounted!.render(
        <QueryClientProvider client={client}>
          <RecorderPage onBack={() => {}} />
        </QueryClientProvider>,
      ),
    );
    const find = <T extends Element = HTMLElement>(eid: string) => host!.querySelector<T>(`[data-eid="${eid}"]`)!;
    const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
    const type = async (field: HTMLInputElement, text: string) =>
      act(async () => {
        set.call(field, text);
        field.dispatchEvent(new Event("input", { bubbles: true }));
      });
    const key = async (field: HTMLElement, name: string) => act(async () => void field.dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true })));
    const add = find<HTMLInputElement>("recorder.tape.add");

    await type(add, " equity:QQQ ");
    await key(add, "Enter");
    expect(sent).toEqual([{ key: "recorder_tape", value: ["equity:SPY", "SPY?", "equity:QQQ"] }]);
    expect(add.value).toBe("");
    expect([...host.querySelectorAll(".rec-chip-name")].map((one) => one.textContent)).toEqual(["equity:SPY", "SPY?", "equity:QQQ"]);

    await type(add, "equity:IWM");
    await key(add, "Escape");
    expect(add.value).toBe("");
    expect(sent).toHaveLength(1);

    await act(async () => host!.querySelectorAll<HTMLElement>('[data-eid="recorder.tape.remove"]')[1]!.click());
    expect(sent[1]).toEqual({ key: "recorder_tape", value: ["equity:SPY", "equity:QQQ"] });

    const days = find<HTMLInputElement>("recorder.tape.days");
    expect(days.value).toBe("30");
    await type(days, "0");
    await key(days, "Enter");
    expect(sent[2]).toEqual({ key: "recorder_tape_days", value: 1 });
    await type(days, "7");
    await act(async () => void days.dispatchEvent(new FocusEvent("focusout", { bubbles: true })));
    expect(sent[3]).toEqual({ key: "recorder_tape_days", value: 7 });
    await type(days, "");
    await key(days, "Enter");
    expect(sent).toHaveLength(4);
    expect(days.value).toBe("30");
  } finally {
    globalThis.fetch = real;
    await act(async () => {
      hold("recorder_tape", null);
      hold("recorder_tape_days", null);
    });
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
