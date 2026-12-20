import { afterEach, expect, test } from "bun:test";
import { act } from "react";
import { answered, press, registerDom, until } from "@taji/kit/test/dom";
import linked from "../../../engine/crates/taji/tests/fixtures/wire/link-linked.json";
import forms from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import type { LinkNode } from "@taji/plugin";
import { pageProps } from "./testPage";

registerDom();
const posts: [string, unknown][] = [];
globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
  posts.push([String(input), JSON.parse(String(init?.body))]);
  return Response.json({});
}) as typeof fetch;

const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { mountIn } = await import("@taji/kit/test/dom");
const { default: ProviderPage } = await import("./Provider");

const find = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
const OPTION = { key: "legend", label: "Robinhood Legend", caption: "Live bars from your Robinhood window.\nOpens its own Chrome.", on: true, state: null };

async function mount(option: object, enabled = true) {
  const link = { ...linked, data: { ...linked.data, edgar: { tier: null, expired: false, enabled, options: [{ ...OPTION, ...option }] } } } as unknown as LinkNode;
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  await mountIn(
    <QueryClientProvider client={client}>
      <ProviderPage {...pageProps("edgar", link)} onBack={() => {}} />
    </QueryClientProvider>,
  );
  // The page's reads answer at once; their renders land inside act, not in a later test.
  await answered(client);
}

afterEach(() => void (posts.length = 0));

test("an option is a switch with its label and two-line caption, and posts its key", async () => {
  await mount({ on: false });
  const row = find("prov.page.opt.legend")!;
  expect(row.textContent).toContain("Robinhood Legend");
  expect(row.textContent).toContain("Live bars from your Robinhood window.\nOpens its own Chrome.");
  await press(find("prov.page.opt.legend.switch")!);
  expect(posts.map(([, body]) => body)).toContainEqual({ key: "data.edgar.legend", value: true });
});

test("while the provider's data is off the option is disabled, saying Data off", async () => {
  await mount({}, false);
  const sw = find("prov.page.opt.legend.switch")!;
  expect(sw.getAttribute("aria-disabled")).toBe("true");
  expect(sw.dataset.tip).toBe("Data off");
});

test("a down option shows its reason and Reopen, which posts link/data/reopen", async () => {
  await mount({ state: { provider: "edgar", reason: "Sign in to Robinhood in its window", reopen: true, state: "sign_in" } });
  expect(find("prov.page.opt.legend.state")!.textContent).toBe("Sign in to Robinhood in its window");
  await press(find("prov.page.opt.legend.reopen")!);
  await until(() => posts.length > 0);
  expect(posts.filter(([url]) => url.endsWith("/link/data/reopen")).map(([, body]) => body)).toEqual([{ provider: "edgar" }]);
});

test("a note state shows as is, with no Reopen", async () => {
  await mount({ state: "Chrome is open" });
  expect(find("prov.page.opt.legend.state")!.textContent).toBe("Chrome is open");
  expect(find("prov.page.opt.legend.reopen")).toBeNull();
});

test("a signed-in option shows Sign out and posts link/data/sign_out", async () => {
  await mount({ signed_in: true });
  const button = find("prov.page.opt.legend.sign_out")!;
  expect(button.textContent).toBe("Sign out of Robinhood Legend");
  await press(button);
  await until(() => posts.length > 0);
  expect(posts.filter(([url]) => url.endsWith("/link/data/sign_out")).map(([, body]) => body)).toEqual([{ provider: "edgar", option: "legend" }]);
});

test("Sign out is busy and unpressable while the call runs, and posts once", async () => {
  await mount({ signed_in: true });
  let finish = () => {};
  const real = globalThis.fetch;
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    posts.push([String(input), JSON.parse(String(init?.body))]);
    await new Promise<void>((done) => (finish = done));
    return Response.json({});
  }) as typeof fetch;
  const button = find("prov.page.opt.legend.sign_out") as HTMLButtonElement;
  await press(button);
  await press(button);
  expect(button.disabled).toBe(true);
  expect(button.textContent).toBe("Signing out…");
  expect(posts.filter(([url]) => url.endsWith("/link/data/sign_out"))).toHaveLength(1);
  await act(async () => finish());
  globalThis.fetch = real;
  await until(() => !button.disabled);
  expect(button.textContent).toBe("Sign out of Robinhood Legend");
});

test("an option not signed in shows no Sign out", async () => {
  await mount({ signed_in: false });
  expect(find("prov.page.opt.legend.sign_out")).toBeNull();
});
