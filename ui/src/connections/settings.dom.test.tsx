// Settings: the vault's and the Recorder's rows, each its section's h2, open their pages in place; Back and Escape return focus to the row's button.
import { afterEach, expect, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";
import linked from "../../../engine/crates/taji/tests/fixtures/wire/link-linked.json";
import forms from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import type { LinkNode } from "@taji/plugin";

registerDom();
globalThis.fetch = (() => new Promise<Response>(() => {})) as unknown as typeof fetch;

const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const Settings = (await import("../settings/Page")).default;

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

const HELD = { off: false, bytes: 48_300_000, rows: [{ product: "chains", symbol: "equity:SPY", provider: "alpaca", refused: null, rows: 61_240, since: "2026-09-02", words: {} }] };

/** Settings mounted over the fixtures and a recorder read. */
async function mount() {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, gcTime: Infinity } } });
  activeClient = client;
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  client.setQueryData(["read", "recorder"], HELD);
  client.setQueryData(["read", "voice"], []);
  host = document.body.appendChild(document.createElement("div"));
  mounted = createRoot(host);
  await act(async () =>
    mounted!.render(
      <QueryClientProvider client={client}>
        <Settings link={linked as unknown as LinkNode} />
      </QueryClientProvider>,
    ),
  );
}

const find = (eid: string) => host!.querySelector<HTMLElement>(`[data-eid="${eid}"]`);

test("the page is Settings' card, its sections in order, each under its h2, Startup only where the window can open at login; then Voice mode's own card", async () => {
  await mount();
  expect(find("settings.head")!.querySelector("h1")!.textContent).toBe("Settings");
  const sections = [...host!.querySelectorAll("[data-eid^='settings.']")].map((one) => one.getAttribute("data-eid")).filter((eid) => eid !== "settings.head");
  expect(sections).toEqual(["settings.vault", "settings.recorder", "settings.voice"]);
  const card = host!.querySelector(".settings-card")!;
  for (const eid of ["settings.vault", "settings.recorder"]) expect(card.contains(find(eid))).toBe(true);
  expect(card.contains(find("settings.voice"))).toBe(false);
  expect(find("settings.voice")!.querySelector(".settings-card")).not.toBeNull();
  expect(sections.map((eid) => find(eid!)!.querySelector("h2")!.textContent)).toEqual(["Vault", "Recorder", "Voice mode"]);
  // A one-row section's name shows once: its row's name is the h2, which names the section.
  for (const eid of ["vault", "recorder"]) {
    const section = find(`settings.${eid}`)!;
    expect(section.querySelectorAll("h2").length).toBe(1);
    expect(find(`${eid}.row`)!.contains(section.querySelector("h2"))).toBe(true);
    expect(document.getElementById(section.getAttribute("aria-labelledby")!)).toBe(section.querySelector("h2"));
  }
  expect(find("settings.voice")!.querySelector("h2")!.className).toBe("settings-sec-title");
  expect(find("settings.vault")!.querySelector('[data-eid="vault.row"]')).not.toBeNull();
  expect(find("vault.settings")!.textContent).toBe("Manage");
  expect(find("settings.recorder")!.querySelector('[data-eid="recorder.row"]')).not.toBeNull();
});

for (const eid of ["vault", "recorder"] as const) {
  test(`picking ${eid} shows its page in place of the sections; Back and Escape return focus to the row's own button`, async () => {
    await mount();
    await act(async () => find(`${eid}.row`)!.click());
    expect(find(`${eid}.page`)).not.toBeNull();
    expect(find("settings.vault")).toBeNull();
    await act(async () => find(`${eid}.page.back`)!.click());
    expect(find(`${eid}.page`)).toBeNull();
    expect(document.activeElement === find(`${eid}.row`)!.querySelector("button.row-go")).toBe(true);

    await act(async () => find(`${eid}.row`)!.click());
    const escape = new KeyboardEvent("keydown", { key: "Escape", cancelable: true });
    await act(async () => window.dispatchEvent(escape));
    expect(escape.defaultPrevented).toBe(true);
    expect(find(`${eid}.page`)).toBeNull();
    expect(document.activeElement === find(`${eid}.row`)!.querySelector("button.row-go")).toBe(true);
  });
}

test("the recorder's row list is no scroll region, however its box measures", async () => {
  const wide = Object.getOwnPropertyDescriptor(Element.prototype, "scrollWidth");
  Object.defineProperty(HTMLElement.prototype, "scrollWidth", { configurable: true, get: () => 600 });
  Object.defineProperty(HTMLElement.prototype, "clientWidth", { configurable: true, get: () => 400 });
  try {
    await mount();
    expect(host!.querySelector('[data-eid="recorder.list"] .tbl')).not.toBeNull();
    expect(host!.querySelector('[data-eid="recorder.list"] .tbl')!.hasAttribute("tabindex")).toBe(false);
  } finally {
    delete (HTMLElement.prototype as unknown as Record<string, unknown>).scrollWidth;
    delete (HTMLElement.prototype as unknown as Record<string, unknown>).clientWidth;
    if (wide) Object.defineProperty(Element.prototype, "scrollWidth", wide);
  }
});

test("the tape's Add takes the app's symbol search, its pick kept as the item, none dismissed or twice; a chip's remove drops one, each sending the whole list; days clamp at 1, an emptied field sends none", async () => {
  const { RecorderPage } = await import("./Recorder");
  const { hold } = await import("@taji/plugin/state/settings");
  const { bindShell } = await import("@taji/plugin/host");
  let picks: string | null = null;
  const unbind = bindShell({ openLink: () => {}, unlockAgain: () => {}, pickSymbol: async () => picks, say: () => {} });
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
    const add = async (item: string | null) => {
      picks = item;
      await act(async () => find("recorder.tape.add").click());
    };

    await add("equity:QQQ");
    expect(sent).toEqual([{ key: "recorder_tape", value: ["equity:SPY", "SPY?", "equity:QQQ"] }]);
    expect([...host.querySelectorAll(".rec-chip-name")].map((one) => one.textContent)).toEqual(["equity:SPY", "SPY?", "equity:QQQ"]);

    await add(null);
    await add("equity:SPY");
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
    unbind?.();
    await act(async () => {
      hold("recorder_tape", null);
      hold("recorder_tape_days", null);
    });
  }
});
