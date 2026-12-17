import { mountIn, press, registerDom } from "@taji/kit/test/dom";
import { beforeEach, expect, test } from "bun:test";
import type { LinkNode } from "@taji/plugin";
import served from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";
import linked from "../../../engine/crates/taji/tests/fixtures/wire/link-linked.json";

registerDom("http://localhost/app/");
globalThis.fetch = (() => new Promise<Response>(() => {})) as unknown as typeof fetch;

const { act, createElement } = await import("react");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { default: Link } = await import("../sheet/Link");
const { default: LinkSheet, openLink, closeLink } = await import("./Sheet");

beforeEach(() => {
  queryClient.clear();
  document.body.innerHTML = "";
  closeLink();
});

const mount = (element: React.ReactElement) => mountIn(createElement(QueryClientProvider, { client: queryClient }, element));
const find = <T extends Element = HTMLElement>(eid: string) => document.querySelector<T>(`[data-eid="${eid}"]`);
/** A field typed into as a person does: React hears the input event. */
const typeInto = (input: HTMLElement, value: string) =>
  act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });

test("Link provider form uses type=url, name, required, autoCapitalize=none, autoCorrect=off, noValidate, aria-describedby on refusal, and <label> for Pasted", async () => {
  queryClient.setQueryData(["read", "link"], linked);
  queryClient.setQueryData(["read", "link/forms"], served);
  await mount(createElement(Link, { asked: { form: "schwab", again: false } }));
  await press(find("link.sheet.brief.go")!);

  const form = find("link.sheet")!.querySelector("form")!;
  expect(form.noValidate).toBe(true);

  const key = find<HTMLInputElement>("link.sheet.key")!;
  const secret = find<HTMLInputElement>("link.sheet.secret")!;
  const callback = find<HTMLInputElement>("link.sheet.callback")!;
  expect(key.name).toBe("key");
  expect(key.required).toBe(true);
  expect(key.getAttribute("autocapitalize")).toBe("none");
  expect(key.getAttribute("autocorrect")).toBe("off");
  expect(secret.name).toBe("secret");
  expect(secret.required).toBe(true);
  expect(callback.type).toBe("url");
  expect(callback.name).toBe("callback");
  expect(callback.required).toBe(true);
  expect(callback.getAttribute("autocapitalize")).toBe("none");
  expect(callback.getAttribute("autocorrect")).toBe("off");
  expect(key.getAttribute("aria-describedby")).toBeNull();

  // Trigger a paste posting state to verify Pasted's <label htmlFor> and absence of mismatched aria-label.
  const pasteForms = {
    forms: served.forms.map((f) => (f.form === "schwab" ? { ...f, paste: true, handoff: true } : f)),
  };
  queryClient.setQueryData(["read", "link/forms"], pasteForms);
  // Schwab is live: its press waits for the fields and the tick.
  await typeInto(key, "k");
  await typeInto(secret, "s");
  await press(find("link.sheet.live.ack")!);
  await press(find("link.sheet.live")!);
  const redirectWrap = find("link.sheet.redirect")!;
  const redirectInput = redirectWrap.querySelector("input")!;
  const redirectLabel = redirectWrap.querySelector("label");
  expect(redirectLabel?.textContent).toBe("Browser warned or page never loaded? Paste its address");
  expect(redirectLabel?.htmlFor).toBe(redirectInput.id);
  expect(redirectInput.id).toBeTruthy();
  expect(redirectInput.getAttribute("aria-label")).toBeNull();
});

test("the pane under the window's view is a named dialog: the view's title lives in its own document", async () => {
  const sheet = { open: async () => {}, place: async () => {}, close: async () => {}, on: () => () => {} };
  Object.assign(window, { taji: { sheet } });
  try {
    await mount(createElement(LinkSheet, { link: linked as unknown as LinkNode, first: false }));
    await act(async () => openLink("schwab"));
    const dialog = document.querySelector('[role="dialog"]')!;
    expect(dialog.getAttribute("data-slot")).toBe("true");
    expect(dialog.getAttribute("aria-labelledby")).toBeNull();
    expect(dialog.getAttribute("aria-label")).toBe("Link sheet");
  } finally {
    Reflect.deleteProperty(window, "taji");
  }
});
