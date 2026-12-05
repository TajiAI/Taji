import { expect, test } from "bun:test";
import { press, registerDom } from "@taji/kit/test/dom";
import coverage from "../../../engine/crates/taji/tests/fixtures/wire/data-coverage.json";
import linked from "../../../engine/crates/taji/tests/fixtures/wire/link-linked.json";
import forms from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";
import panels from "../../../engine/crates/taji/tests/fixtures/wire/data-panels.json";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import type { LinkNode } from "@taji/plugin";

registerDom();
const posts: [string, unknown][] = [];
globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
  posts.push([String(input), JSON.parse(String(init?.body))]);
  return Response.json({});
}) as typeof fetch;

const { act } = await import("react");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { mountIn } = await import("@taji/kit/test/dom");
const { default: ProviderPage } = await import("./Provider");

const find = (eid: string, at = 0) => document.querySelectorAll<HTMLElement>(`[data-eid="${eid}"]`)[at]!;

test("Agent approvals posts on at once; off asks first and posts only on Turn off", async () => {
  const base = linked.accounts.find((row) => row.brokerage !== "sim")!;
  const paper = `${base.brokerage}_paper_0000`;
  const live = `${base.brokerage}_live_0000`;
  const rows = [
    { ...base, id: paper, approvals: false },
    { ...base, id: live, live: true, approvals: true },
  ];
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  await mountIn(
    <QueryClientProvider client={client}>
      <ProviderPage provider={base.brokerage} kind="venue" link={{ ...linked, accounts: rows } as unknown as LinkNode} node={coverage as never} panels={panels as never} onBack={() => {}} onMatrix={() => {}} />
    </QueryClientProvider>,
  );

  await press(find("prov.page.approvals", 0));
  expect(posts).toEqual([[`/verb/link/accounts/${paper}/approvals`, { on: true }]]);

  await press(find("prov.page.approvals", 1));
  await act(() => new Promise<void>((wake) => setTimeout(wake, 20)));
  expect(posts).toHaveLength(1);
  expect(find("prov.page.approvals.off.confirm").textContent).toContain("sent at once, without waiting for approval here");

  await press(find("prov.page.approvals.off.go"));
  expect(posts[1]).toEqual([`/verb/link/accounts/${live}/approvals`, { on: false }]);
});
