// A pane's pick over its body: the body's reads name it, and one it cannot serve says so once, under the head, with the way back to Auto.
import { mountIn, press, registerDom, until } from "@taji/kit/test/dom";
import { setProviders } from "@taji/kit/link/forms";
import { afterEach, beforeEach, expect, test } from "bun:test";
import { globSync } from "node:fs";
import { fileURLToPath } from "node:url";
import type { LayoutNode } from "@taji/kit/shell/layout";
import type { Plugin } from "@taji/plugin";
import { fixture } from "@taji/plugin/test";

registerDom("http://localhost/app/");
const DESK = "desk/d/layout";
const reads: Record<string, unknown> = {};
const posts: { path: string; body: unknown }[] = [];
globalThis.fetch = ((url: string, init?: RequestInit) => {
  const path = String(url).replace(/^.*?\/(read|verb)\//, "");
  if (init?.method === "POST") posts.push({ path, body: JSON.parse(String(init.body)) });
  return init?.method === "POST" ? Promise.resolve(Response.json({})) : reads[path] === undefined ? new Promise<Response>(() => {}) : Promise.resolve(Response.json(reads[path]));
}) as unknown as typeof fetch;

const { act } = await import("react");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { useNode, useProduct } = await import("@taji/plugin");
const { bindShell, install, live, queryClient, sent } = await import("@taji/plugin/test");
const { register } = await import("@taji/plugin/host");
const { PaneUnder, propsOf } = await import("./PaneState");

/** Two reads of its product and one of another. */
function Body() {
  const answers = [useProduct("filings", "symbols=equity:A"), useProduct("filings", "symbols=equity:A&forms=10-K"), useProduct("details", "symbols=equity:A")];
  return <i data-eid="body">{answers.map((one) => (one.pending ? "asking" : one.error ? "refused" : "served")).join(" ")}</i>;
}
register([{ id: "source-stub", panes: [{ kind: "about", label: "About", Icon: () => <i />, source: "filings", Body }] }]);

const opened: string[] = [];
let unbind = () => {};
beforeEach(() => {
  install();
  for (const list of [posts, opened, sent]) list.length = 0;
  Object.assign(reads, { link: { accounts: [], data: {}, prefer: { data: {} } }, "link/forms": { forms: [{ plugin: "far", form: "far-key" }] } });
  setProviders([{ id: "far", name: "Far Data" }]);
  unbind = bindShell({ openLink: (form: string) => void opened.push(form), openView: (view: string) => void opened.push(view) } as never);
});
afterEach(() => {
  unbind();
  setProviders([]);
  queryClient.clear();
});

const layout = (provider?: string) => ({ layout: { kind: "tree", value: { root: { stack: { panes: [4], active: 4 } }, focused: 4 } }, popup: null, chart_pane_id: null, sync: { symbol: false, interval: false, crosshair: false }, panes: [{ paneId: 4, kind: "about", provider }] }) as unknown as LayoutNode;
function Pane() {
  const node = useNode<LayoutNode>(DESK).data!;
  return (
    <section className="pane">
      <PaneUnder node={node} props={propsOf("d", node, 4, { active: true, maximized: false, onMaximize: null, watched: false })} />
    </section>
  );
}
const $ = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);

/** The pane mounted on a pin of `far`, whose pinned reads answer `error`; the rest are served. */
async function refused(status: number, error: object) {
  reads[DESK] = layout("far");
  queryClient.setQueryData(["read", DESK], reads[DESK]);
  await mountIn(
    <QueryClientProvider client={queryClient}>
      <Pane />
    </QueryClientProvider>,
  );
  await until(() => sent.length >= 3);
  await until(() => {
    for (const { id, query } of sent.splice(0)) live().frame(query!.includes("provider=far") ? { type: "error", id, status, error } : { type: "json", id, body: { rows: [] } });
    return !$("body")!.textContent!.includes("asking");
  });
}

test("a pin that cannot serve is said once over the body, which draws its own refusal under it, and Use Auto posts null", async () => {
  await refused(501, { error: "not_served", reason: "far serves no filings" });
  expect($("body")!.textContent).toBe("refused refused served");
  const lines = document.querySelectorAll('[data-eid="pane.source.refused"]');
  expect([...lines].map((one) => one.textContent)).toEqual(["Pinned to Far DataUse Auto"]);
  expect(lines[0]!.nextElementSibling!.className).toBe("pane-body");
  const body = $("body");
  await press($("pane.source.auto")!);
  await until(() => posts.length > 0);
  expect(posts).toEqual([{ path: "desk/d/chart/4/set_provider", body: { pane_id: 4, provider: null } }]);
  await until(() => $("pane.source.refused") === null);
  expect($("body")).toBe(body);
});

test("a pin unlinked since says so, with its link sheet beside Use Auto", async () => {
  await refused(422, { error: "not_linked", reason: "far is not linked; run taji-link" });
  await until(() => $("pane.source.link")?.textContent === "Link Far Data");
  expect($("pane.source.refused")!.textContent).toBe("Far Data is not linkedLink Far DataUse Auto");
  await until(() => queryClient.isFetching() === 0);
  await press($("pane.source.link")!);
  expect(opened).toEqual(["far-key"]);
});

test("a pin linked with its data off says off and opens Connections", async () => {
  reads.link = { accounts: [], data: { far: { enabled: false } }, prefer: { data: {} } };
  await refused(422, { error: "not_linked", reason: "far data is off: turn it on in Connections" });
  await until(() => $("pane.source.refused")!.textContent === "Far Data is offTurn on Far DataUse Auto");
  await press($("pane.source.link")!);
  expect(opened).toEqual(["connections"]);
});

test("a bad ask is the body's alone, since Auto refuses it too; and with no pin nothing is said", async () => {
  await refused(400, { error: "bad_ask", reason: "no such form" });
  expect($("pane.source.refused")).toBeNull();
  reads[DESK] = layout();
  await act(async () => void queryClient.setQueryData(["read", DESK], reads[DESK]));
  await until(() => sent.length >= 2);
  expect(sent.map((one) => one.query)).toEqual(["symbols=equity:A", "symbols=equity:A&forms=10-K"]);
  await until(() => {
    for (const { id } of sent.splice(0)) live().frame({ type: "error", id, status: 501, error: { error: "not_served", reason: "no provider" } });
    return $("body")!.textContent === "refused refused served";
  });
  expect($("pane.source.refused")).toBeNull();
});

test("each pane kind about one product declares one its catalog row reads", async () => {
  const files = globSync("plugins/*/ui/plugin.tsx", { cwd: fileURLToPath(new URL("../../..", import.meta.url)) });
  const plugins: Plugin[] = await Promise.all(files.map(async (file) => (await import(new URL(`../../../${file}`, import.meta.url).href)).default));
  const sourced = plugins.flatMap((one) => one.panes ?? []).filter((pane) => pane.source);
  expect(Object.fromEntries(sourced.map((pane) => [pane.kind, pane.source!])) as Record<string, string>).toEqual({ calendar: "economic", chain: "chains", filings: "filings", financials: "fundamentals", ladder: "depth", news: "news", screener: "screener" });
  const { rows } = fixture<{ rows: { id: string; kind: string; needs: { product: string }[]; uses: { product: string }[] }[] }>("wire/catalog.json");
  for (const { kind, source } of sourced) {
    const row = rows.find((one) => one.kind === "pane" && one.id === kind)!;
    expect([...row.needs, ...row.uses].map((one) => one.product)).toContain(source!);
  }
});
