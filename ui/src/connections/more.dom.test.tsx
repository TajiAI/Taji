import { expect, test } from "bun:test";
import { answered, press, registerDom } from "@taji/kit/test/dom";
import linked from "../../../engine/crates/taji/tests/fixtures/wire/link-linked.json";
import forms from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import equity from "../../../engine/crates/taji/tests/fixtures/wire/data-coverage-equity.json";
import { massiveLinked, massiveTiers, pageProps } from "./testPage";

registerDom();
globalThis.fetch = (async () => Response.json({})) as unknown as typeof fetch;

const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { mountIn } = await import("@taji/kit/test/dom");
const { default: ProviderPage } = await import("./Provider");

const find = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);

test("a linked provider's disclosure opens to what it gives and its Coverage, and folds them again", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", "data/coverage/equity"], equity);
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  await mountIn(
    <QueryClientProvider client={client}>
      <ProviderPage {...pageProps("alpaca", linked)} onBack={() => {}} />
    </QueryClientProvider>,
  );
  await answered(client);
  const show = find("prov.page.more.show")!;
  expect(show.getAttribute("aria-expanded")).toBe("false");
  expect(find("prov.page.classes")).toBeNull();
  await press(show);
  expect(show.getAttribute("aria-expanded")).toBe("true");
  expect(find("prov.page.coverage")!.querySelector("h3")).toBeNull();
  expect(find("prov.page.coverage")!.querySelector('[data-eid^="prov.page.covers."]')).not.toBeNull();
  expect(find("prov.page.classes")!.querySelector('[data-eid="prov.page.cov.equity"]')).not.toBeNull();
  await press(show);
  expect(find("prov.page.coverage")).toBeNull();
  expect(find("prov.page.classes")).toBeNull();
});

test("a data provider's per-class plan table opens inside the disclosure, one row per class", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", "data/coverage/equity"], equity);
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  await mountIn(
    <QueryClientProvider client={client}>
      <ProviderPage {...pageProps("massive", massiveTiers, massiveLinked)} onBack={() => {}} />
    </QueryClientProvider>,
  );
  await answered(client);
  expect(find("prov.page.plan")).toBeNull();
  await press(find("prov.page.more.show")!);
  const plan = find("prov.page.more")!.querySelector<HTMLElement>('[data-eid="prov.page.plan"]')!;
  expect([...plan.querySelectorAll("tbody tr")].map((row) => row.textContent)).toEqual(["equityrealtime", "optionrefused", "indexunknown"]);
});
