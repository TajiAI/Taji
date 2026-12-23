import { afterAll, beforeAll, expect, setSystemTime, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import coverage from "../../../engine/crates/taji/tests/fixtures/wire/data-coverage.json";
import equity from "../../../engine/crates/taji/tests/fixtures/wire/data-coverage-equity.json";
import linked from "../../../engine/crates/taji/tests/fixtures/wire/link-linked.json";
import forms from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import panels from "../../../engine/crates/taji/tests/fixtures/wire/data-panels.json";
import type { LinkNode } from "@taji/plugin";
import type { ChannelRow } from "./Channels";
import type { RemoteNode } from "./Remote";
import { massiveLinked, massiveTiers, pageProps } from "./testPage";
import type { CoverageNode } from "./model";
import type { Flow, FlowsNode, Hand } from "../link/flows";
import { named } from "@taji/kit/link/forms";

// The page reads its address at import; a server render has none.
const held = globalThis.location;
let Connections: typeof import("./Page").default;
let pick: typeof import("./Page").pick;
let ProviderPage: typeof import("./Provider").default;
let caption: typeof import("./Channels").caption;
beforeAll(async () => {
  Object.assign(globalThis, { location: { search: "", hash: "" } });
  ({ default: Connections, pick } = await import("./Page"));
  ProviderPage = (await import("./Provider")).default;
  caption = (await import("./Channels")).caption;
});
afterAll(() => void Object.assign(globalThis, { location: held }));

/** A read's state: answered, refused, or answered and then refused on a refetch (`data` held beside the `error`), or
 * answered and asked again (`fetching`: the `hello` refetch). */
type Read = { data: unknown; error?: Error; fetching?: true } | { error: Error };

/**
 * The page over a kernel whose reads hold `reads` (a path absent: still on its way), its plugin rows and, while `served`,
 * its link forms; Compare open unless `compare` is false.
 */
function shown(reads: Record<string, Read>, served = true, compare = true) {
  // A server render runs no effect, so an unseeded key is never fetched and stays pending; a refused one stays refused
  // (`retryOnMount` off: the page mounting is not a new ask).
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  const all: Record<string, Read> = { ...(served && { "link/forms": { data: forms } }), plugins: { data: root.plugins }, ...reads };
  for (const [path, read] of Object.entries(all)) {
    if ("data" in read) client.setQueryData(["read", path], read.data);
    if ("fetching" in read) client.getQueryCache().find({ queryKey: ["read", path] })!.setState({ fetchStatus: "fetching" });
    if (read.error) client.getQueryCache().build(client, { queryKey: ["read", path] }).setState({ status: "error", error: read.error, fetchStatus: "idle" });
  }
  pick(compare ? { kind: "compare" } : null);
  try {
    return renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <Connections link={linked as unknown as LinkNode} onAgent={() => {}} />
      </QueryClientProvider>,
    );
  } finally {
    pick(null);
  }
}

test("with nothing picked the page is the headline and the cards, Market data's act Compare coverage, no matrix", () => {
  const markup = shown({ "data/coverage": { data: coverage }, "data/coverage/equity": { data: equity } }, true, false);
  expect(markup).toContain('data-eid="prov.compare"');
  expect(markup).toContain(">Compare coverage<");
  for (const eid of ["page.title", "cx.brokerages", "cx.data"]) expect(markup).toContain(`data-eid="${eid}"`);
  expect(markup.indexOf('data-eid="cx.data"')).toBeLessThan(markup.indexOf('data-eid="prov.compare"'));
  for (const eid of ["compare", "tabs", "view.flip", "data.equity"]) expect(markup).not.toContain(`data-eid="${eid}"`);
});

test("Compare names each column under its mark and leads with Back", () => {
  const markup = shown({ "data/coverage": { data: coverage }, "data/coverage/equity": { data: equity } });
  expect(markup.indexOf('data-eid="compare.back"')).toBeLessThan(markup.indexOf('data-eid="tabs"'));
  const head = markup.slice(markup.indexOf('data-eid="head.alpaca"'));
  expect(head.slice(0, head.indexOf("</th>"))).toContain(`<span class="prov-head-name">${named("alpaca")}</span>`);
});

test("while what the providers offer is on its way Compare's class bar and Orders | Data draw, each class panel an empty frame", () => {
  const markup = shown({});
  for (const eid of ["compare", "tabs", "view.flip", "cap.equity.frame", "cap.option.frame"]) expect(markup).toContain(`data-eid="${eid}"`);
  expect(markup).not.toContain('data-eid="data.equity"');
  expect(markup).not.toContain("no provider here");
});

test("while what the providers offer is on its way the headline and both cards draw, each card's rows an empty frame, and no count", () => {
  const markup = shown({}, true, false);
  for (const eid of ["connections.head", "page.title", "cx.brokerages", "cx.data"]) expect(markup).toContain(`data-eid="${eid}"`);
  expect(markup.match(/class="cx-rows" data-pending=""/g)).toHaveLength(2);
  expect(markup).not.toMatch(/data-eid="prov\.(?!compare")/);
  expect(markup).not.toContain("free source");
});

test("with the offer in hand but the class's sheet on its way the panel stays its frame", () => {
  const markup = shown({ "data/coverage": { data: coverage } });
  expect(markup).toContain('data-eid="cap.equity.frame"');
  expect(markup).not.toContain('data-eid="data.equity"');
});

test("once both land the class's data sheet draws and the frames are gone", () => {
  const markup = shown({ "data/coverage": { data: coverage }, "data/coverage/equity": { data: equity } });
  expect(markup).toContain('data-eid="data.equity"');
  expect(markup).not.toContain('.frame"');
  expect(markup).not.toContain('data-eid="data.equity.refused"');
});

test("with the offer and the class's sheet in hand but the link forms on their way the panel stays its frame", () => {
  const markup = shown({ "data/coverage": { data: coverage }, "data/coverage/equity": { data: equity } }, false);
  expect(markup).toContain('data-eid="cap.equity.frame"');
  expect(markup).not.toContain('data-eid="data.equity"');
});

test("the hello's refetch of both reads keeps the sheet; no frame returns", () => {
  const markup = shown({ "data/coverage": { data: coverage, fetching: true }, "data/coverage/equity": { data: equity, fetching: true } });
  expect(markup).toContain('data-eid="data.equity"');
  expect(markup).not.toContain('.frame"');
});

test("a refused class sheet draws the sheet without its dates and says why", () => {
  const markup = shown({ "data/coverage": { data: coverage }, "data/coverage/equity": { error: new Error("busy") } });
  expect(markup).toContain('data-eid="data.equity"');
  expect(markup).toContain('data-eid="data.equity.refused"');
  expect(markup).toContain("busy");
});

test("a refetch refused while the class's dates are held keeps the sheet and says nothing of it", () => {
  const markup = shown({ "data/coverage": { data: coverage }, "data/coverage/equity": { data: equity, error: new Error("busy") } });
  expect(markup).toContain('data-eid="data.equity"');
  expect(markup).not.toContain('data-eid="data.equity.refused"');
});

test("a refused offer says Taji could not read it, never a frame forever", () => {
  const markup = shown({ "data/coverage": { error: new Error("kernel busy") } });
  expect(markup).toContain("Taji could not read what your providers offer.");
  expect(markup).toContain("kernel busy");
  expect(markup).not.toContain('.frame"');
});

test("a refused link/forms read says why in each class panel, never an empty frame", () => {
  const markup = shown({ "data/coverage": { data: coverage }, "data/coverage/equity": { data: equity }, "link/forms": { error: new Error("kernel busy") } }, false);
  expect(markup).toContain('data-eid="cap.equity.refused"');
  expect(markup).toContain("Taji could not read its link forms: kernel busy");
  expect(markup).not.toContain('.frame"');
});

/** A provider's page over `link`, whose `forms` and plugin rows are the fixtures'. */
function pageOf(provider: string, link: object, node?: CoverageNode) {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <ProviderPage {...pageProps(provider, link, node)} onBack={() => {}} />
    </QueryClientProvider>,
  );
}

test("an unlinked provider's page: Not linked, a Link in its form's words, what linking adds and its Coverage; no switch, accounts or Unlink", () => {
  const markup = pageOf("schwab", linked);
  expect(markup).toContain('data-eid="prov.page.status">Not linked<');
  const door = forms.forms.find((one) => one.plugin === "schwab")!;
  expect(markup).toMatch(new RegExp(`data-eid="prov.page.link.schwab"[^>]*>[\\s\\S]*?${door.act}`));
  expect(markup).toContain('data-eid="prov.page.adds"');
  expect(markup).toContain('data-eid="prov.page.classes"');
  expect(markup).toContain('data-eid="prov.page.tab.equity"');
  for (const gone of ["prov.page.use", "prov.page.accounts", "prov.page.unlink", "prov.page.matrix"]) expect(markup).not.toContain(`data-eid="${gone}"`);
});

test("a provider's Coverage opens on the address's class where the provider has it, else on its first", () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  const on = (key: string, cls: string) =>
    renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <ProviderPage {...pageProps(key, linked)} cls={cls} onBack={() => {}} />
      </QueryClientProvider>,
    );
  expect(on("schwab", "option")).toContain('data-eid="prov.page.cov.option"');
  expect(on("schwab", "nonesuch")).toContain('data-eid="prov.page.cov.equity"');
});

test("the Allocated column draws only while some account has capital allocated", () => {
  const base = linked.accounts.find((row) => row.brokerage === "alpaca")!;
  const withUsd = (usd: string) => ({ ...linked, accounts: [{ ...base, allocated_usd: usd }] });
  expect(pageOf("alpaca", withUsd("0"))).not.toContain("Allocated");
  expect(pageOf("alpaca", withUsd("10000"))).toContain("Allocated");
});

/** `markup`'s element whose `data-eid` is `eid`, from its tag to the end of the markup. */
const from = (markup: string, eid: string) => markup.slice(markup.lastIndexOf("<", markup.indexOf(`data-eid="${eid}"`)));

test("a string tier is the summary's plan word; a Plan row with Check again on a venue only", () => {
  const venue = pageOf("alpaca", linked);
  expect(venue).toMatch(/data-eid="prov.page.summary.plan">Basic</);
  expect(venue).toContain('data-eid="prov.page.plan"');
  expect(venue).toContain("Check again");
  const data = pageOf("databento", linked);
  expect(data).toMatch(/data-eid="prov.page.summary.plan">Monthly plan</);
  expect(data).not.toContain('data-eid="prov.page.plan"');
  expect(data).not.toContain("Check again");
});

test("a venue whose plan was never detected says Not detected with Check again; a venue with no plan, or a data provider with no tier, draws no plan", () => {
  const undetected = { ...linked, venues: { alpaca: { ...linked.venues.alpaca, tier: null, plans: true } } };
  const venue = pageOf("alpaca", undetected);
  expect(from(venue, "prov.page.plan")).toMatch(/^<div[^>]*>.*Not detected.*Check again/);
  expect(venue).not.toContain('data-eid="prov.page.summary.plan"');
  expect(venue).not.toContain("Unknown");
  const planless = { ...linked, venues: { alpaca: { ...linked.venues.alpaca, tier: null, plans: false } } };
  const none = pageOf("alpaca", planless);
  for (const gone of ["prov.page.plan", "prov.page.summary.plan"]) expect(none).not.toContain(`data-eid="${gone}"`);
  expect(pageOf("fred", linked)).not.toContain('data-eid="prov.page.plan"');
});

/** Robinhood linked by sign-in, its one live margin account patched by `over`, as the `connections-robinhood` scenes hold it. */
function robinhood(over: object = {}) {
  const link = {
    ...linked,
    venues: { ...linked.venues, "robinhood-agentic": { provider: "robinhood-agentic", method: "oauth", source: "vault", sealed: { paper: false, live: true }, tier: null, plans: false } },
    accounts: [
      ...linked.accounts,
      { ...linked.accounts[1]!, id: "robinhood_live_00002", brokerage: "robinhood-agentic", alias: "Robinhood ····00002", live: true, tail: "00002", record: "robinhood-agentic", kind: "margin", state: "bound", bound: true, reason: null, ...over },
    ],
  };
  const props = pageProps("robinhood-agentic", link);
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <ProviderPage {...props} row={{ ...props.row, linked: true }} onBack={() => {}} />
    </QueryClientProvider>,
  );
}

test("Robinhood's page: the summary's Live chip and 1 account, a Sign-in row under Connection, Unlink that group's last", () => {
  const markup = robinhood();
  expect(markup).toContain('data-eid="prov.page.summary.stage.live"');
  expect(markup).not.toContain('data-eid="prov.page.summary.stage.paper"');
  expect(markup).toMatch(/data-eid="prov.page.summary.accounts">1 account</);
  const connection = from(markup, "prov.page.connection");
  expect(connection.indexOf('data-eid="prov.page.signin"')).toBeGreaterThan(-1);
  expect(from(markup, "prov.page.signin")).toMatch(/^<div[^>]*><span class="ls-label">Sign-in<\/span>/);
  expect(connection.indexOf('data-eid="prov.page.unlink"')).toBeGreaterThan(connection.indexOf('data-eid="prov.page.signin"'));
  expect(connection.indexOf('data-eid="prov.page.unlink"')).toBeLessThan(markup.length);
  expect(markup.indexOf('data-eid="prov.page.settings"')).toBeLessThan(markup.indexOf('data-eid="prov.page.connection"'));
});

test("a linked provider's page ends at Connection: what it gives and its Coverage sit behind one closed disclosure", () => {
  const markup = robinhood();
  expect(markup.indexOf('data-eid="prov.page.more"')).toBeGreaterThan(markup.indexOf('data-eid="prov.page.unlink"'));
  expect(from(markup, "prov.page.more.show")).toMatch(new RegExp(`^<button[^>]*aria-expanded="false"[^>]*><svg[\\s\\S]*?</svg>What ${named("robinhood-agentic")} gives you</button>`));
  for (const gone of ["prov.page.coverage", "prov.page.classes"]) expect(markup).not.toContain(`data-eid="${gone}"`);
  const unlinked = pageOf("schwab", linked);
  expect(unlinked).not.toContain('data-eid="prov.page.more"');
  expect(unlinked).toContain(`>What ${named("schwab")} gives you<`);
});

test("a failed account's summary reads 1 account and Failed", () => {
  const markup = robinhood({ state: "failed", bound: false, kind: "", approvals: true, reason: "bind: the venue listed no accounts; retries after 2026-09-30T17:05:25Z" });
  const summary = from(markup, "prov.page.summary.accounts");
  expect(summary.slice(0, summary.indexOf("</span></span>"))).toMatch(/1 account[\s\S]*Failed/);
});

/** The accounts table's head cells' words, and the row `id`'s first cell. */
const table = (markup: string, id: string) => {
  const section = from(markup, "prov.page.accounts");
  const head = section.slice(section.indexOf("<thead"), section.indexOf("</thead>"));
  const row = from(markup, `prov.page.account.${id}`);
  return { heads: [...head.matchAll(/<th[^>]*>([\s\S]*?)<\/th>/g)].map((one) => one[1]!.replace(/<[^>]+>/g, " ").replace(/\s+/g, " ").trim()), first: row.slice(0, row.indexOf("</td>")), section };
};

test("the accounts table: Account, Status, Auto-route, Agent approvals; the stage a tag by the alias, the kind before the handle, no dash", () => {
  const margin = robinhood();
  const { heads, first, section } = table(margin, "robinhood_live_00002");
  expect(heads).toEqual(["Account", "Status", "Auto-route", "Agent approvals"]);
  expect(first).toContain('class="acct-stage live">Live<');
  expect(first).toMatch(/margin · <span class="handle">robinhood_live_00002<\/span>/);
  expect(section.slice(0, section.indexOf("</table>"))).not.toMatch(/>\s*—\s*</);
  expect(table(robinhood({ kind: "" }), "robinhood_live_00002").first).toMatch(/<span class="t3"><span class="handle">robinhood_live_00002<\/span>/);
});

test("a failed row's why and when it retries sit in its account cell; an unbound row's why too; no detail row", () => {
  const failed = robinhood({ state: "failed", bound: false, kind: "", approvals: true, reason: "bind: the venue listed no accounts; retries after 2026-09-30T17:05:25Z" });
  const cell = table(failed, "robinhood_live_00002").first;
  const reason = from(cell, "prov.page.reason");
  expect(reason).toContain("bind: the venue listed no accounts");
  expect(reason).not.toContain("retries after");
  expect(reason).toContain("Retries at");
  expect(failed).not.toContain('data-eid="prov.page.failed"');
  const unbound = robinhood({ state: "unbound", bound: false, reason: "bind: 401 unauthorized" });
  expect(from(table(unbound, "robinhood_live_00002").first, "prov.page.reason")).toMatch(/^<span[^>]*>bind: 401 unauthorized<\/span>/);
  expect(unbound).not.toContain("Retries at");
});

test("a keyless provider's page has its data switch under Settings and no Connection", () => {
  const markup = pageOf("yahoo", linked);
  expect(from(markup, "prov.page.settings")).toContain('data-eid="prov.page.use"');
  expect(markup).not.toContain('data-eid="prov.page.connection"');
  expect(markup).not.toContain('data-eid="prov.page.unlink"');
});

test("Unlink is inside Connection", () => {
  const own = { ...linked, venues: { alpaca: { ...linked.venues.alpaca, source: "vault" } } };
  const markup = pageOf("alpaca", own);
  const connection = from(markup, "prov.page.connection");
  expect(connection.slice(0, connection.indexOf("</section>"))).toContain('data-eid="prov.page.unlink"');
});

test("an object tier's per-class table sits behind the linked page's closed disclosure, after the Connection group", () => {
  const markup = pageOf("massive", massiveTiers, massiveLinked);
  expect(markup).toContain('data-eid="prov.page.more"');
  expect(markup).not.toContain('data-eid="prov.page.plan"');
  expect(markup).not.toContain("Check again");
});

test("a re-link button reads the form's redo; a sign-in due shows from refresh_by_utc, whichever the plugin", () => {
  const own = (over: object) => ({ ...linked, venues: { alpaca: { ...linked.venues.alpaca, source: "vault", ...over } } });
  expect(pageOf("alpaca", own({}))).toContain("Replace key");
  expect(pageOf("alpaca", own({ method: "oauth", refresh_by_utc: 1788000000, relink: true }))).toMatch(/data-eid="prov.page.summary.signin">[^<]* due [^<]*: sign in again</);
});

/** The cards over `link/forms` narrowed to `keep`, nothing linked, and `flows` and `agent/adapters` when given. */
function board(keep: (form: (typeof forms.forms)[number]) => boolean = () => true, flows?: FlowsNode, agents?: object[], cov: unknown = JSON.parse(JSON.stringify(coverage), (name, value) => (name === "linked" ? false : value))) {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "link/forms"], { forms: forms.forms.filter(keep) });
  client.setQueryData(["read", "plugins"], root.plugins);
  client.setQueryData(["read", "data/coverage"], cov);
  if (flows) client.setQueryData(["read", "flows"], flows);
  if (agents) client.setQueryData(["read", "agent/adapters"], agents);
  const none = { ...(root.link as unknown as LinkNode), accounts: [], venues: {} } as LinkNode;
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Connections link={none} onAgent={() => {}} />
    </QueryClientProvider>,
  );
}

/** `key`'s row of a card: from its root to the next row, or its card's end. */
function rowOf(markup: string, key: string) {
  const at = markup.indexOf(`data-eid="prov.${key}"`);
  const next = markup.indexOf('class="cx-row"', at);
  return markup.slice(at, next === -1 ? markup.indexOf("</section>", at) : next);
}

test("with nothing linked every brokerage and data row with a form says Link, on its paper form where it has one, and opens its page; a keyless one has no Link", () => {
  const all = board();
  for (const [key, form] of [
    ["alpaca", "alpaca-paper"],
    ["ibkr", "ibkr-paper"],
    ["tradovate", "tradovate-demo"],
    ["schwab", "schwab"],
    ["robinhood-agentic", "robinhood-agentic"],
  ] as const) {
    expect(rowOf(all, key)).toContain(`data-eid="prov.${key}.link"`);
    expect(rowOf(all, key)).toContain(`data-form="${form}"`);
    expect(rowOf(all, key)).toContain(`aria-label="Link ${named(key)}"`);
    expect(rowOf(all, key)).toContain(`data-eid="prov.${key}.open"`);
  }
  const brokerages = all.slice(all.indexOf('data-eid="cx.brokerages"'), all.indexOf('data-eid="cx.data"'));
  expect(brokerages).toContain('data-eid="prov.alpaca"');
  expect(brokerages).not.toContain('data-eid="prov.databento"');
  expect(all.slice(all.indexOf('data-eid="cx.data"'))).toContain('data-eid="prov.databento.link"');
  for (const form of ["alpaca-live", "ibkr-live", "tradovate-live"]) expect(all).not.toContain(`data-form="${form}"`);
  // no switch on any row
  expect(all).not.toContain('role="switch"');
  expect([...all.matchAll(/<button[^>]*data-form="[^"]*"[^>]*>/g)].length).toBe(11);

  // Keyless providers linked (as a fresh kernel answers) are the free line's, with no Link.
  const freshCov = JSON.parse(JSON.stringify(coverage));
  for (const row of freshCov.execution) row.linked = false;
  for (const row of freshCov.data) row.linked = row.provider === "edgar" || row.provider === "yahoo";
  const fresh = board(undefined, undefined, undefined, freshCov);
  expect(fresh).toContain(`2 free sources on: ${named("edgar")}, ${named("yahoo")}`);
  expect(fresh).toContain('data-eid="cx.data.free.show"');
  expect(fresh).not.toContain(`aria-label="Link ${named("edgar")}"`);
  expect(fresh).not.toContain(`aria-label="Link ${named("yahoo")}"`);
});

test("an unlinked provider row is one line: its cost the one chip, what linking needs and the feed in the sub line, all of it the row's tip while cut", () => {
  const row = rowOf(board(), "ibkr");
  expect([...row.matchAll(/class="acc-chip">([^<]*)</g)].map((one) => one[1])).toEqual(["Funded IBKR Pro account"]);
  expect(row).toMatch(/class="cx-sub"[^>]*>Global stocks, options, futures · IB Gateway · Your data plan</);
  expect(row).toContain('data-tip="Funded IBKR Pro account · Global stocks, options, futures · IB Gateway · Your data plan"');
  // The tip shows only while the row's words are cut: the open names them.
  const what = row.match(/class="cx-what" id="([^"]+)"/)![1];
  expect(row).toContain(`data-tip-cut="${what}"`);
  const css = readFileSync(join(import.meta.dir, "page.css"), "utf8");
  expect(css).toContain(".connections .cx-line{flex-wrap:nowrap}");
  expect(css).toContain(".connections .cx-chips{flex-wrap:nowrap;");
});

test("a linked brokerage row says Linked with its sealed stages, opens its page, and a refused link/forms read says why in each card", () => {
  const markup = shown({ "data/coverage": { data: coverage }, "data/coverage/equity": { data: equity } }, true, false);
  const alpaca = rowOf(markup, "alpaca");
  expect(alpaca).toContain('data-eid="prov.alpaca.open"');
  expect(alpaca).toContain("Linked");
  expect(alpaca).toContain('<span class="acc-chip">Paper</span>');
  expect(alpaca).not.toContain(">Live<");
  expect(alpaca).not.toContain('data-eid="prov.alpaca.link"');
  expect(alpaca).not.toContain("data-tip=");
  const refused = shown({ "data/coverage": { data: coverage }, "link/forms": { error: new Error("403 forbidden") } }, false, false);
  expect(refused.match(/Taji could not read its link forms: 403 forbidden/g)).toHaveLength(2);
  expect(refused).not.toMatch(/data-eid="prov\.(?!compare")/);
});

test("the foot says the simulator is always yours, one link opens the data terms, and no terms text draws on the page", () => {
  const markup = shown({ "data/coverage": { data: coverage }, "data/coverage/equity": { data: equity } }, true, false);
  expect(markup).toContain("Taji&#x27;s own simulator is always yours.");
  expect(markup).toContain('data-eid="connections.terms"');
  for (const row of root.plugins as { terms?: string }[]) if (row.terms) expect(markup.replaceAll("&#x27;", "'")).not.toContain(row.terms);
});

test("no empty state tells a user to run `taji-link`", () => {
  expect(shown({ "data/coverage": { data: coverage } })).not.toContain("taji-link");
});

/** The Agent approvals switches' values of a venue's page over a paper row then a live one. */
function approvalSwitches(paper: boolean, live: boolean) {
  const base = linked.accounts.find((row) => row.brokerage !== "sim")!;
  const rows = [
    { ...base, approvals: paper },
    { ...base, id: `${base.brokerage}_live_0000`, live: true, approvals: live },
  ];
  const markup = pageOf(base.brokerage, { ...linked, accounts: rows });
  return [...markup.matchAll(/aria-checked="(true|false)" data-eid="prov\.page\.approvals"/g)].map((one) => one[1]);
}

test("Agent approvals draws a switch on a paper and a live row, each at the row's value", () => {
  expect(approvalSwitches(false, true)).toEqual(["false", "true"]);
  expect(approvalSwitches(true, false)).toEqual(["true", "false"]);
});

test("a coverage row carrying unseated draws Not running with its reason as the row's sub and no Link", () => {
  const unseated = "databento is not running: no Python: empty";
  const withUnseated = {
    ...coverage,
    data: coverage.data.map((row) => (row.provider === "databento" ? { ...row, linked: false, unseated } : row)),
  };
  const row = rowOf(shown({ "data/coverage": { data: withUnseated }, "data/coverage/equity": { data: equity } }, true, false), "databento");
  expect(row).toContain("Not running");
  expect(row).toContain("mark failed");
  expect(row).toContain(unseated);
  expect(row).not.toContain('data-eid="prov.databento.link"');
});

test("a provider whose plugin is turned off draws Off, no failure, the kernel's words its sub and no Link", () => {
  const unseated = "databento is not running: disabled";
  const data = coverage.data.map((row) => (row.provider === "databento" ? { ...row, linked: false, unseated } : row));
  const plugins = (root.plugins as { id: string }[]).map((row) => (row.id === "databento" ? { ...row, enabled: false, reason: "disabled" } : row));
  const row = rowOf(shown({ plugins: { data: plugins }, "data/coverage": { data: { ...coverage, data } }, "data/coverage/equity": { data: equity } }, true, false), "databento");
  expect(row).toContain("Off");
  expect(row).not.toContain("Not running");
  expect(row).not.toContain("mark failed");
  expect(row).toContain(unseated);
  expect(row).not.toContain('data-eid="prov.databento.link"');
});

const DOWN = { state: "live", last_tick_utc: null, upstreams: [], down: [{ provider: "edgar", reason: "Sign in to EDGAR in its window", reopen: true }] };
test("a keyless row on and down says the kernel's reason as a status, with Reopen where it reopens; Yahoo's row is unchanged", () => {
  const reads = { "data/coverage": { data: coverage }, "data/coverage/equity": { data: equity } };
  const markup = shown({ ...reads, "data/liveness": { data: DOWN } }, true, false);
  const edgar = rowOf(markup, "edgar");
  expect(edgar).toMatch(/role="status"[^>]*>Sign in to EDGAR in its window/);
  expect(edgar).toContain('data-eid="prov.edgar.reopen"');
  expect(rowOf(markup, "yahoo")).toBe(rowOf(shown(reads, true, false), "yahoo"));
  const noReopen = shown({ ...reads, "data/liveness": { data: { ...DOWN, down: [{ ...DOWN.down[0]!, reopen: false }] } } }, true, false);
  expect(rowOf(noReopen, "edgar")).toContain("Sign in to EDGAR in its window");
  expect(rowOf(noReopen, "edgar")).not.toContain('data-eid="prov.edgar.reopen"');
});

test("the same row off says neither its reason nor Reopen", () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  for (const [path, data] of Object.entries({ "link/forms": forms, plugins: root.plugins, "data/coverage": coverage, "data/coverage/equity": equity, "data/liveness": DOWN })) client.setQueryData(["read", path], data);
  const off = { ...linked, data: { ...linked.data, edgar: { tier: null, expired: false, enabled: false } } } as unknown as LinkNode;
  const edgar = rowOf(
    renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <Connections link={off} onAgent={() => {}} />
      </QueryClientProvider>,
    ),
    "edgar",
  );
  expect(edgar).not.toContain("Sign in to EDGAR");
  expect(edgar).not.toContain("reopen");
});

test("a keyless provider that is off is a Market data row with Turn on, not one of the free sources on", () => {
  const freshCov = JSON.parse(JSON.stringify(coverage));
  for (const row of freshCov.execution) row.linked = false;
  for (const row of freshCov.data) row.linked = row.provider === "edgar" || row.provider === "yahoo";
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  client.setQueryData(["read", "data/coverage"], freshCov);
  const none = { ...(root.link as unknown as LinkNode), accounts: [], venues: {}, data: { edgar: { tier: null, expired: false, enabled: false } } } as LinkNode;
  const board = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Connections link={none} onAgent={() => {}} />
    </QueryClientProvider>,
  );
  const data = board.slice(board.indexOf('data-eid="cx.data"'), board.indexOf("</section>", board.indexOf('data-eid="cx.data"')));
  expect(rowOf(data, "edgar")).toContain('data-eid="prov.edgar.on"');
  expect(rowOf(data, "edgar")).toContain(">Turn on<");
  expect(data).toContain(`1 free source on: ${named("yahoo")}`);
});

test("a keyless provider's page says its down reason as its status line while down", () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  for (const [path, data] of Object.entries({ "link/forms": forms, plugins: root.plugins, "data/coverage": coverage, "data/panels": panels, "data/liveness": DOWN })) client.setQueryData(["read", path], data);
  const page = (key: string) => {
    pick({ kind: "provider", key });
    try {
      return renderToStaticMarkup(
        <QueryClientProvider client={client}>
          <Connections link={linked as unknown as LinkNode} onAgent={() => {}} />
        </QueryClientProvider>,
      );
    } finally {
      pick(null);
    }
  };
  expect(page("edgar")).toMatch(/data-eid="prov.page.status"[^>]*>Sign in to EDGAR in its window</);
  expect(page("yahoo")).toMatch(/data-eid="prov.page.status"[^>]*>On · no key needed</);
});

test("a keyless provider switched off says Off on its page", () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  for (const [path, data] of Object.entries({ "link/forms": forms, plugins: root.plugins, "data/coverage": coverage, "data/panels": panels })) client.setQueryData(["read", path], data);
  const off = { ...linked, data: { ...linked.data, yahoo: { tier: null, expired: false, enabled: false } } };
  pick({ kind: "provider", key: "yahoo" });
  try {
    const page = renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <Connections link={off as unknown as LinkNode} onAgent={() => {}} />
      </QueryClientProvider>,
    );
    expect(page).toMatch(/data-eid="prov.page.status"[^>]*>Off · no key needed</);
  } finally {
    pick(null);
  }
});

const arm = (patch: Partial<ChannelRow>): ChannelRow => ({ id: "discord", name: "Discord", fields: ["token"], inbound: true, state: "unlinked", error: null, qr: null, code: null, pair: null, owner: null, last_sent_utc: null, ...patch });
const ET = "America/New_York";

test("an unlinked channel's caption says what it gives", () => {
  expect(caption(arm({}), ET)).toBe("Alerts, and your agent from your phone");
  expect(caption(arm({ id: "webhook", inbound: false }), ET)).toBe("Alerts only");
});

test("a pairing, locked or failed channel's caption says so", () => {
  expect(caption(arm({ state: "pairing" }), ET)).toBe("Not paired: Pair for a new code");
  expect(caption(arm({ state: "locked" }), ET)).toBe("Unlock your vault to send");
  expect(caption(arm({ state: "linked", error: "the URL answered 404 Not Found", last_sent_utc: 1 }), ET)).toBe("the URL answered 404 Not Found");
});

test("a linked channel's caption is its last send in the display zone, the time today and the date before", () => {
  expect(caption(arm({ state: "linked" }), ET)).toBe("Nothing sent yet");
  const now = Date.UTC(2026, 9, 1, 17, 7) / 1000;
  setSystemTime(new Date(now * 1000));
  try {
    const time = new Date(now * 1000).toLocaleTimeString("en-US", { timeZone: ET, hour12: false, hour: "2-digit", minute: "2-digit" });
    expect(caption(arm({ state: "linked", last_sent_utc: now }), ET)).toBe(`Last sent ${time}`);
    expect(caption(arm({ state: "linked", last_sent_utc: Date.UTC(2026, 8, 29, 18, 2) / 1000 }), ET)).toBe("Last sent Sep 29");
  } finally {
    setSystemTime();
  }
});

test("a linked channel row draws its bound owner and omits it when unbound or not linked", async () => {
  const Channels = (await import("./Channels")).default;
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "channels"], [
    arm({ id: "discord", name: "Discord", state: "linked", owner: "alice#1234" }),
    arm({ id: "slack", name: "Slack", state: "linked", error: "token revoked", owner: "U01ABC" }),
    arm({ id: "webhook", name: "Webhook", inbound: false, state: "linked", owner: null }),
    arm({ id: "imessage", name: "iMessage", state: "locked", owner: "+15550001111" }),
  ]);
  const markup = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Channels />
    </QueryClientProvider>,
  );
  expect(markup).toContain('data-eid="chan.discord.owner"');
  expect(markup).toContain("Bound to alice#1234");
  expect(markup).toContain('data-eid="chan.slack.owner"');
  expect(markup).toContain("Bound to U01ABC");
  expect(markup).not.toContain('data-eid="chan.webhook.owner"');
  expect(markup).not.toContain('data-eid="chan.imessage.owner"');
});

test("the page's heading takes focus when the window opens the page", () => {
  expect(shown({}, true, false)).toContain('<h1 tabindex="-1" data-eid="page.title">Trade with your agent, everywhere you work</h1>');
});

const handed = (plugin: string, form: string, state: Hand["state"], name = "Claude"): Flow => ({
  title: plugin,
  plugin,
  form,
  prompt: null,
  steps: [{ id: "key", kind: "do", title: "Key", say: "", open: null, fails: [], done: false, yours: false }],
  carried: [],
  done: false,
  at: null,
  after: null,
  after_open: null,
  can: null,
  hand: { session: "s1", agent: "claude", name, state, why: null, last: null, flow: form },
});

test("a handed flow wears HandStrip's row on its provider's row and the Economic row, and leaves rows unchanged with no flows", () => {
  const flows: FlowsNode = {
    "ibkr-paper": handed("ibkr", "ibkr-paper", "working", "Claude"),
    "schwab": handed("schwab", "schwab", "asking", "Claude"),
    "fred": handed("fred", "fred", "needs_you", "Claude"),
  };
  const page = shown({ "data/coverage": { data: coverage }, "data/coverage/equity": { data: equity }, flows: { data: flows } }, true, false);
  const ibkrRow = rowOf(page, "ibkr");
  expect(ibkrRow).toContain('data-eid="hand.ibkr-paper"');
  expect(ibkrRow).toContain('class="hand hand-row" data-state="working"');
  expect(ibkrRow).toContain("Claude · Working");
  expect(ibkrRow).not.toContain('data-eid="prov.ibkr.link"');

  const schwabRow = rowOf(page, "schwab");
  expect(schwabRow).toContain('data-eid="hand.schwab"');
  expect(schwabRow).toContain('data-state="asking"');
  expect(schwabRow).toContain("Claude · Needs approval");

  const compare = shown({ "data/coverage": { data: coverage }, "data/coverage/equity": { data: equity }, flows: { data: flows } });
  const econ = compare.slice(compare.indexOf('data-eid="data.economic"'));
  expect(econ).toContain('data-eid="hand.fred"');
  expect(econ).toContain('data-state="needs_you"');
  expect(econ).toContain("Claude · Waiting on you");

  // With no flows read, every row is as before.
  expect(shown({ "data/coverage": { data: coverage } }, true, false)).not.toContain('data-eid="hand.');

  // Nothing linked: a handed provider's row draws the hand's row instead of its Link.
  const ibkr = rowOf(board(undefined, flows), "ibkr");
  expect(ibkr).toContain('data-eid="hand.ibkr-paper"');
  expect(ibkr).toContain("Claude · Working");
  expect(ibkr).not.toContain('data-eid="prov.ibkr.link"');
});

test("the Brokerages card's title row ends in the agent's face and Ask on the first flow, its pill once handed, and nothing while a row is handed", () => {
  const prompted: Flow = { ...handed("first", "first", "working"), plugin: null as unknown as string, steps: [], prompt: "Link my first provider.", hand: null };
  const agents = [
    { id: "claude", name: "Claude Code", installed: true, last: true },
    { id: "codex", name: "Codex", installed: false, last: false },
  ];
  const head = (markup: string) => markup.slice(markup.indexOf('data-eid="cx.brokerages"'), markup.indexOf('class="said-live show-say'));

  const asking = board(undefined, { first: prompted }, agents);
  expect(head(asking)).toContain('data-eid="first.agent.one"');
  expect(head(asking)).toContain("Claude Code");
  expect(head(asking)).toContain('data-eid="first.agent.ask"');
  expect(head(asking)).not.toContain('data-eid="hand.first"');

  const asked = board(undefined, { first: { ...prompted, hand: { session: "s1", agent: "claude", name: "Claude Code", state: "asking", why: null, last: null, flow: "first" } } }, agents);
  expect(head(asked)).toContain('data-eid="hand.first"');
  expect(head(asked)).toContain('data-state="asking"');
  expect(head(asked)).toContain("Claude Code · Needs approval");
  expect(head(asked)).not.toContain('data-eid="first.agent.ask"');

  // Passed: the pill stands on the picked row and the card's head draws nothing.
  const passed = board(undefined, { first: prompted, "alpaca-paper": handed("alpaca", "alpaca-paper", "working", "Claude Code") }, agents);
  expect(head(passed)).not.toContain('data-eid="first.agent');
  expect(head(passed)).not.toContain('data-eid="hand.');
  expect(rowOf(passed, "alpaca")).toContain('data-eid="hand.alpaca-paper"');

  // No agent installed, or no prompt (something is linked): no act.
  expect(head(board(undefined, { first: prompted }, agents.map((one) => ({ ...one, installed: false }))))).not.toContain("first.agent");
  expect(head(board(undefined, { first: { ...prompted, prompt: null } }, agents))).not.toContain("first.agent");
});

test("a handed flow wears HandStrip's row on its channel row and provider-page stage row", async () => {
  const Channels = (await import("./Channels")).default;
  const flows: FlowsNode = {
    "discord": handed("discord", "discord", "working", "Claude"),
    "alpaca-paper": handed("alpaca", "alpaca-paper", "stopped", "Claude"),
  };
  const chanClient = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  chanClient.setQueryData(["read", "link/forms"], forms);
  chanClient.setQueryData(["read", "channels"], [arm({ id: "discord", name: "Discord" })]);
  chanClient.setQueryData(["read", "flows"], flows);
  const chanMarkup = renderToStaticMarkup(
    <QueryClientProvider client={chanClient}>
      <Channels />
    </QueryClientProvider>,
  );
  expect(chanMarkup).toContain('data-eid="hand.discord"');
  expect(chanMarkup).toContain("Claude · Working");
  expect(chanMarkup).not.toContain('data-eid="chan.discord.link"');

  const provClient = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  provClient.setQueryData(["read", "link/forms"], forms);
  provClient.setQueryData(["read", "plugins"], root.plugins);
  provClient.setQueryData(["read", "flows"], flows);
  const provMarkup = renderToStaticMarkup(
    <QueryClientProvider client={provClient}>
      <ProviderPage {...pageProps("alpaca", { ...(root.link as unknown as LinkNode), accounts: [], venues: {} })} onBack={() => {}} />
    </QueryClientProvider>,
  );
  const paperStage = provMarkup.slice(provMarkup.indexOf('data-eid="prov.page.stage.paper"'), provMarkup.indexOf('data-eid="prov.page.stage.live"'));
  expect(paperStage).toContain('data-eid="hand.alpaca-paper"');
  expect(paperStage).toContain('data-state="stopped"');
  expect(paperStage).toContain("Claude · Stopped");
  expect(paperStage).not.toContain(">Link<");
});

test("the Vault's, Remote Control's and the Recorder's rows draw no box on hover or once picked; the open one an accent edge", () => {
  const css = readFileSync(join(import.meta.dir, "page.css"), "utf8");
  expect(css).toContain(':is(.connections,.settings) :is([data-eid="vault.list"],[data-eid="remote.list"],[data-eid="recorder.list"]) .tbl tbody tr:is(:hover,[aria-current="true"]){background:none}');
  expect(css).toContain(':is(.connections,.settings) :is([data-eid="vault.list"],[data-eid="recorder.list"]) .tbl tbody tr[aria-current="true"] td:first-child::before{content:"";position:absolute;left:calc(-1 * var(--sp-12));top:var(--sp-12);bottom:var(--sp-12);width:2px;border-radius:var(--r-pill);background:var(--accent)}');
});

test("an unlinked brokerage's two doors say which is paper and which live, whatever their forms call the act", () => {
  const doors = (key: string) => [...pageOf(key, linked).matchAll(/data-eid="prov\.page\.link\.([^"]+)"[\s\S]*?glass-ui-button__label">([^<]*)</g)].map(([, form, words]) => [form, words]);
  expect(doors("tradestation")).toEqual([["tradestation-sim", "Sign in to paper"], ["tradestation-live", "Sign in to live"]]);
  expect(doors("ibkr")).toEqual([["ibkr-paper", "Connect to paper"], ["ibkr-live", "Connect to live"]]);
  expect(doors("tradovate")).toEqual([["tradovate-demo", "Link demo"], ["tradovate-live", "Link live"]]);
});

test("the cards fall to one column by the room an open link sheet leaves them, the box that sheet pads, not the page's own width", () => {
  const css = readFileSync(join(import.meta.dir, "page.css"), "utf8");
  expect(css).toContain(".connections-main{flex:1;min-height:0;overflow:auto;container:connections/size;");
  const narrow = /@container connections \(width < \d+px\)\{\n([\s\S]*?)\n\}/.exec(css)?.[1];
  expect(narrow).toContain(".connections .bento{grid-template-columns:minmax(0,1fr)}");
  expect(narrow).toContain(".connections .show.beside .show-in{grid-template-columns:minmax(0,1fr)}");
});

test("a channel row's one act is Link, Pair while its pairing waits, or Unlink once linked; never a switch", async () => {
  const Channels = (await import("./Channels")).default;
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "channels"], [
    arm({ id: "discord", name: "Discord", state: "linked" }),
    arm({ id: "slack", name: "Slack", state: "pairing" }),
    arm({ id: "webhook", name: "Webhook", inbound: false }),
  ]);
  const markup = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Channels />
    </QueryClientProvider>,
  );
  expect(markup).not.toContain('role="switch"');
  expect(markup).toContain('data-eid="channel.discord.unlink"');
  expect(markup).not.toContain('data-eid="chan.discord.link"');
  expect(markup).toContain('aria-label="Pair Slack"');
  expect(markup).toContain('aria-label="Link Webhook"');
});

test("the hero holds your agent apps beside the sample desk; with no platform list it is not drawn and Brokerages takes its row", () => {
  const reads = { "data/coverage": { data: coverage }, "data/coverage/equity": { data: equity } };
  const hero = shown({ ...reads, agent: { data: root.agent } }, true, false);
  const card = hero.slice(hero.indexOf('data-eid="cx.agent"'), hero.indexOf('data-eid="cx.brokerages"'));
  expect(card).toContain('data-eid="agentapps.list"');
  expect(card).toContain('data-eid="first.agents.preview"');
  expect(hero.indexOf('data-eid="cx.agent"')).toBeLessThan(hero.indexOf('data-eid="cx.brokerages"'));
  expect(hero).toContain('<section class="show" data-eid="cx.brokerages">');
  const none = shown({ ...reads, agent: { data: { ...root.agent, platforms: null } } }, true, false);
  expect(none).not.toContain('data-eid="cx.agent"');
  expect(none).toContain('<section class="show wide" data-eid="cx.brokerages">');
});

test("each provider card ends in its picture marked Sample, drawn hidden from assistive tech", () => {
  const markup = shown({ "data/coverage": { data: coverage }, "data/coverage/equity": { data: equity } }, true, false);
  for (const eid of ["cx.brokerages.picture", "cx.data.picture"]) {
    const pic = markup.slice(markup.indexOf(`data-eid="${eid}"`), markup.indexOf("</figure>", markup.indexOf(`data-eid="${eid}"`)));
    expect(pic).toContain('<span class="fa-chip">Sample</span>');
    expect(pic).toContain('aria-hidden="true"');
  }
});

test("Your phone's picture is the QR of its host's door while Remote Control is on, else the phone glyph and where the QR will be", async () => {
  const { PhonePicture } = await import("./Pictures");
  const node: RemoteNode = { state: "on", via: "Tailscale", error: null, host: "taji.tail-test.ts.net", owner: null, expires_utc: null, open: null, devices: [] };
  const on = renderToStaticMarkup(<PhonePicture node={node} />);
  expect(on).toContain('data-eid="link.sheet.qr"');
  expect(on).toContain('aria-label="QR code to open your desk on your phone at taji.tail-test.ts.net"');
  expect(on).toContain("<figcaption>Scan with your phone&#x27;s camera</figcaption>");
  const off = renderToStaticMarkup(<PhonePicture node={{ ...node, state: "off" }} />);
  expect(off).not.toContain("link.sheet.qr");
  expect(off).toContain("Scan here once Remote Control is on.");
});

test("a row's open is described by its chips, sub line and trailing state, which sit above it; a tipped chip takes the pointer", async () => {
  const { default: Row } = await import("./Row");
  const markup = renderToStaticMarkup(<Row eid="prov.x" logo={null} name="X" chips={["Paper"]} sub="Free paper trading" trailing={<span>Linked</span>} onOpen={() => {}} />);
  const ids = /data-eid="prov\.x\.open"[^>]*aria-describedby="([^"]+)"|aria-describedby="([^"]+)"[^>]*data-eid="prov\.x\.open"/.exec(markup);
  const described = (ids?.[1] ?? ids?.[2] ?? "").split(" ");
  expect(described).toHaveLength(3);
  for (const [id, words] of described.map((id, i) => [id, ["Paper", "Free paper trading", "Linked"][i]] as const)) expect(markup).toMatch(new RegExp(`id="${id}"[^>]*>(<[^>]+>)*${words}`));
  const css = readFileSync(join(import.meta.dir, "page.css"), "utf8");
  expect(css).toContain(":is(.connections,.first-accounts,.brokerage-pick) .cx-chips{position:relative;z-index:1;display:inline-flex;flex-wrap:wrap;gap:var(--sp-4);pointer-events:none}");
  expect(css).toContain(":is(.connections,.first-accounts,.brokerage-pick) .cx-chips [data-tip]{pointer-events:auto}");
});
