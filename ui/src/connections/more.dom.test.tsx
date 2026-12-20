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

async function planOpened(link: unknown) {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", "data/coverage/equity"], equity);
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  await mountIn(
    <QueryClientProvider client={client}>
      <ProviderPage {...pageProps("massive", link, massiveLinked)} onBack={() => {}} />
    </QueryClientProvider>,
  );
  await answered(client);
  expect(find("prov.page.plan")).toBeNull();
  await press(find("prov.page.more.show")!);
  return find("prov.page.more")!.querySelector<HTMLElement>('[data-eid="prov.page.plan"]');
}

test("a data provider's plan opens inside the disclosure as Connections words it, a known class a row, as its Coverage sheet is drawn", async () => {
  const plan = (await planOpened(massiveTiers))!;
  const rows = [...plan.querySelectorAll("tbody tr")].map((row) => [...row.children].map((cell) => cell.textContent));
  expect(rows).toEqual([
    ["Equities", "Real-time"],
    ["Options", "Not on your plan"],
  ]);
  expect(plan.querySelector(".tbl")!.className).toBe("tbl fit sheet one");
  expect([...plan.querySelectorAll("td.c")].map((cell) => cell.getAttribute("data-state"))).toEqual(["covered", null]);
});

test("a plan with no class known draws no table", async () => {
  const none = { ...massiveTiers, data: { ...massiveTiers.data, massive: { tier: { equity: "unknown", option: null }, live: true } } };
  expect(await planOpened(none)).toBeNull();
});
