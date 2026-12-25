import { afterEach, expect, test } from "bun:test";
import { useState } from "react";
import { answered, press, registerDom, until } from "@taji/kit/test/dom";
import linked from "../../../engine/crates/taji/tests/fixtures/wire/link-linked.json";
import forms from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import equity from "../../../engine/crates/taji/tests/fixtures/wire/data-coverage-equity.json";
import type { LinkNode } from "@taji/plugin";
import { pageProps } from "./testPage";

registerDom();
const posts: [string, unknown][] = [];
globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
  if (init?.body) posts.push([String(input), JSON.parse(String(init.body))]);
  return Response.json({});
}) as typeof fetch;

const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { act } = await import("react");
const { mountIn } = await import("@taji/kit/test/dom");
const { default: ProviderPage } = await import("./Provider");

const find = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
const ACCOUNT = linked.accounts.find((row) => row.brokerage === "alpaca")!.id;
const ROUTED = ["equity", "option", "crypto"];
const SERVED = ["equity", "option", "crypto"];

/** Alpaca's prefer with `orders` and `data` patched. */
const preferring = (orders: Record<string, string> = {}, data: Record<string, string[]> = {}) =>
  ({ ...linked, prefer: { ...linked.prefer, orders: { ...linked.prefer.orders, ...orders }, data: { ...linked.prefer.data, ...data } } }) as unknown as LinkNode;

let relink: (link: LinkNode) => void = () => {};
function Host({ first }: { first: LinkNode }) {
  const [link, setLink] = useState(first);
  relink = setLink;
  return <ProviderPage {...pageProps("alpaca", link)} onBack={() => {}} />;
}

async function mount(link: LinkNode) {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", "data/coverage/equity"], equity);
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  await mountIn(
    <QueryClientProvider client={client}>
      <Host first={link} />
    </QueryClientProvider>,
  );
  await answered(client);
}

afterEach(() => void (posts.length = 0));

for (const [eid, row, classes] of [["routing", "route", ROUTED], ["data", "data", SERVED]] as const) {
  test(`${eid}: one line while every class agrees, By class opening a row per class and the caption, Hide folding them`, async () => {
    await mount(preferring());
    expect(find(`prov.page.${eid}.all`)!.textContent).toBe("All classes: Intelligent");
    expect(find(`prov.page.${row}.equity`)).toBeNull();
    const show = find(`prov.page.${eid}.show`)!;
    expect(show.textContent).toBe("By class");
    expect(show.getAttribute("aria-expanded")).toBe("false");
    await press(show);
    for (const cls of classes) expect(find(`prov.page.${row}.${cls}`)).not.toBeNull();
    expect(find(`prov.page.${row}.equity`)!.parentElement!.querySelector(".psec-cap")!.textContent).toBe(
      eid === "routing" ? "Which account an order with no account named goes to." : "Which provider a chart reads this class from.",
    );
    expect(find(`prov.page.${eid}.show`)!.textContent).toBe("Hide");
    expect(find(`prov.page.${eid}.show`)!.getAttribute("aria-expanded")).toBe("true");
    await press(find(`prov.page.${eid}.show`)!);
    expect(find(`prov.page.${row}.equity`)).toBeNull();
  });
}

test("classes that differ draw their rows with no By class, the line reading By class; a pick posts today's body; agreeing keeps them open", async () => {
  await mount(preferring({ equity: ACCOUNT }, { equity: ["alpaca"] }));
  for (const eid of ["routing", "data"]) {
    expect(find(`prov.page.${eid}.all`)!.textContent).toBe("By class");
    expect(find(`prov.page.${eid}.show`)).toBeNull();
  }
  for (const cls of ROUTED) expect(find(`prov.page.route.${cls}`)).not.toBeNull();
  for (const cls of SERVED) expect(find(`prov.page.data.${cls}`)).not.toBeNull();

  await press(find("prov.page.route.option.pick")!);
  await press(find(`prov.page.route.option.pick.${ACCOUNT}`)!);
  await press(find("prov.page.data.option.pick")!);
  await press(find("prov.page.data.option.pick.alpaca")!);
  await until(() => posts.length >= 2);
  expect(posts.filter(([url]) => url.endsWith("/link/prefer")).map(([, body]) => body)).toEqual([
    { kind: "orders", class: "option", value: ACCOUNT },
    { kind: "data", class: "option", value: ["alpaca"] },
  ]);

  // The kernel's answer brings the classes into agreement: the rows under the pointer stay.
  await act(async () => relink(preferring(Object.fromEntries(ROUTED.map((cls) => [cls, ACCOUNT])), Object.fromEntries(SERVED.map((cls) => [cls, ["alpaca"]])))));
  for (const eid of ["routing", "data"]) expect(find(`prov.page.${eid}.all`)!.textContent).toMatch(/^All classes: /);
  for (const cls of ROUTED) expect(find(`prov.page.route.${cls}`)).not.toBeNull();
  for (const cls of SERVED) expect(find(`prov.page.data.${cls}`)).not.toBeNull();
  expect(find("prov.page.routing.show")!.textContent).toBe("Hide");
});
