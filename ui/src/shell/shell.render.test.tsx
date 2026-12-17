import { expect, mock, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { readFileSync } from "node:fs";
import { keep, Refused, type LinkNode, type View } from "@taji/plugin";
import { WELCOMED } from "./first";
import { answerSettings } from "@taji/kit/test/dom";
import { mockModule } from "@taji/kit/test/mockModule";
import { register } from "@taji/plugin/host";
import type { DeskRow } from "@taji/kit/shell/layout";

answerSettings();

// Shell reads the open's query at import; the page's globals stand in for the window's.
const page = globalThis as unknown as Record<string, unknown>;
page.window ??= globalThis;
page.location ??= new URL("http://taji/app/");
// A server render asks every store for its server snapshot; the window's stores have one value, the client's.
await mockModule<typeof import("react")>("react", (react) => ({
  useSyncExternalStore: <T,>(subscribe: (wake: () => void) => () => void, snapshot: () => T, server?: () => T) => react.useSyncExternalStore(subscribe, snapshot, server ?? snapshot),
}));
// A portal (the toolbar's notes on the body) has no place in a server render.
await mockModule("react-dom", () => ({ createPortal: () => null }));
// The welcome's art draws on a canvas 2D context, which no test DOM has.
mock.module(Bun.resolveSync("../art/exchange", import.meta.dir), () => ({ mountExchange: () => ({ dispose() {} }) }));
// The dock's glass reads its radius from computed style, which a string render has none of; `dock.dom.test.tsx` holds it.
mock.module(Bun.resolveSync("./Dock", import.meta.dir), () => ({ default: () => null, askDock: () => {} }));
// The window's composer's glass the same; `prompt.render.test.tsx` holds it.
mock.module(Bun.resolveSync("./Prompt", import.meta.dir), () => ({ default: () => null }));
// The link sheet's dialog is a portal too: a marker says whether the shell mounted it, and with what `first`.
await mockModule(Bun.resolveSync("../link/Sheet", import.meta.dir), () => ({
  default: ({ first }: { first: boolean | null }) => <i data-eid="test.sheet" data-first={String(first)} />,
}));
// Stubs for what the plugins contribute: a fill in each toolbar slot (the center's two out of order).
const stub = (eid: string) => () => <i data-eid={eid} />;
register([
  {
    id: "stub",
    fills: [
      { slot: "toolbar.trade@1", order: 10, Body: stub("stub.trade") },
      { slot: "toolbar.right@1", order: 10, Body: stub("stub.right") },
      { slot: "toolbar.center@1", order: 20, Body: stub("stub.center.second") },
      { slot: "toolbar.center@1", order: 10, Body: stub("stub.center") },
      { slot: "toolbar.left@1", order: 10, Body: stub("stub.left") },
    ],
  },
]);
const { default: Frame, leavePage } = await import("./Frame");
const { default: Shell } = await import("./Shell");
const { LinkNow } = await import("@taji/kit/state/link");
// Read in render alone (the portals' target), after the modules that test for a DOM at import.
page.document ??= { body: null };

const DESKS: DeskRow[] = [{ id: "d", name: "Desk", active: true } as DeskRow];
const LINK = { accounts: [{ id: "taji_sim", brokerage: "sim", state: "bound" }], venues: {} } as unknown as LinkNode;

/** The Shell over a kernel whose `desks` and `link` answered these (an Error: refused; absent: the read pending). */
function shown(reads: { desks?: DeskRow[] | Error; link?: LinkNode | Error; ui?: { stage: string } }) {
  // A server render runs no effect, so an unseeded key is never fetched and stays pending; a refusal stays refused
  // only where a mount does not read it again.
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  for (const [path, answer] of Object.entries(reads)) {
    if (answer instanceof Error) client.getQueryCache().build(client, { queryKey: ["read", path] }).setState({ status: "error", error: answer });
    else if (answer !== undefined) client.setQueryData(["read", path], answer);
  }
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Shell />
    </QueryClientProvider>,
  );
}

test("while desks and link are yet to answer, the frame's chrome draws over an empty chart card, never the bare ground", () => {
  const markup = shown({});
  expect(markup).not.toContain('style="background:var(--ground)"');
  expect(markup).toContain('data-eid="side"');
  expect(markup).toContain('class="fr-top"');
  expect(markup).toMatch(/<div class="fr-chart" data-eid="frame.pending"><\/div>/);
  // No dead end and no welcome while the view is undecided.
  expect(markup).not.toContain("state.nodesk");
  expect(markup).not.toContain("No desk");
  expect(markup).not.toContain('data-eid="first"');
  // A pending cell is empty, never a dash: no symbol and no interval yet.
  expect(markup).not.toContain("—");
});

test("the logo credit shows once, wherever the bar leaves room: its foot while it shows, else the top bar's end", () => {
  const credits = (markup: string) => markup.match(/data-eid="prov.logos"/g)?.length ?? 0;
  const open = shown({});
  expect(credits(open)).toBe(1);
  expect(open).toContain('class="sd-logos"');
  keep("taji.bar", "closed");
  const closed = shown({});
  keep("taji.bar", "open");
  expect(credits(closed)).toBe(1);
  expect(closed).toContain('class="tb-logos"');
});

test("the toolbar draws each slot's fills in the order of the chrome, a slot's own by its order", () => {
  const markup = shown({ desks: [...DESKS, { id: "e", name: "Second", active: false } as DeskRow], link: LINK });
  const at = (mark: string) => markup.indexOf(mark);
  const marks = ['"stub.left"', 'class="tb-sp"', '"stub.center"', '"stub.center.second"', '"stub.right"', '"toolbar.fullscreen"', '"toolbar.trade"', '"stub.trade"'];
  const found = marks.map(at);
  expect(found.every((n) => n >= 0)).toBe(true);
  expect(found).toEqual([...found].sort((a, b) => a - b));
});

test("one read answered, the other still pending, the view stays undecided: the chrome, no desk yet", () => {
  for (const markup of [shown({ desks: DESKS }), shown({ link: LINK })]) {
    expect(markup).toContain('data-eid="frame.pending"');
    expect(markup).not.toContain('data-eid="grid"');
  }
});

test("both answered on a first run open the welcome", () => {
  const markup = shown({ desks: DESKS, link: LINK });
  expect(markup).toContain('data-eid="first"');
  expect(markup).not.toContain('class="frame"');
});

test("a relaunch after the welcome's Continue opens the desk, though the kernel still holds one desk and no venue", async () => {
  const real = globalThis.fetch;
  globalThis.fetch = (async () => Response.json({})) as unknown as typeof fetch;
  try {
    keep(WELCOMED, true);
    const markup = shown({ desks: DESKS, link: LINK });
    expect(markup).toContain('data-eid="grid"');
    expect(markup).not.toContain('data-eid="first"');
    keep(WELCOMED, null);
    await Bun.sleep(0);
  } finally {
    globalThis.fetch = real;
  }
});

test("both answered on a used kernel open the desk", () => {
  const markup = shown({ desks: [...DESKS, { id: "e", name: "Second", active: false } as DeskRow], link: LINK });
  expect(markup).toContain('data-eid="grid"');
  expect(markup).not.toContain('data-eid="frame.pending"');
});

test("a refused desks read says so in the chart card, never the chrome over an empty card forever", () => {
  const markup = shown({ desks: new Refused("desks", 500, { error: "io", reason: "the state file is unreadable" }), link: LINK });
  expect(markup).toContain('data-eid="state.desks.refused"');
  expect(markup).toContain("Taji could not read your desks.");
  expect(markup).not.toContain('data-eid="frame.pending"');
  expect(markup).not.toContain("state.nodesk");
  expect(markup).not.toContain("No desk");
});

test("a later refusal of desks already in hand keeps the desk", () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  const used = [...DESKS, { id: "e", name: "Second", active: false } as DeskRow];
  client.getQueryCache().build(client, { queryKey: ["read", "desks"] }).setState({ status: "error", data: used, dataUpdatedAt: 1, error: new Refused("desks", 403, null) });
  client.setQueryData(["read", "link"], LINK);
  const markup = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Shell />
    </QueryClientProvider>,
  );
  expect(markup).toContain('data-eid="grid"');
  expect(markup).not.toContain("state.desks.refused");
});

test("a refused link read decides the view: the desk, not the undecided frame", () => {
  const markup = shown({ desks: [...DESKS, { id: "e", name: "Second", active: false } as DeskRow], link: new Refused("link", 500, null) });
  expect(markup).toContain('data-eid="grid"');
  expect(markup).not.toContain('data-eid="frame.pending"');
});

test("no link sheet mounts while the view is undecided: a vault form asked then never shows over the frame to be pulled away", () => {
  expect(shown({})).not.toContain('data-eid="test.sheet"');
  expect(shown({ desks: DESKS })).not.toContain('data-eid="test.sheet"');
  // Decided, the desk's sheet is there, told it is no first run.
  expect(shown({ desks: [...DESKS, { id: "e", name: "Second", active: false } as DeskRow], link: LINK })).toContain('data-eid="test.sheet" data-first="false"');
});

test("a refetch after the view is decided (a hello's reread) keeps the desk: never the pending frame again", () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "desks"], [...DESKS, { id: "e", name: "Second", active: false } as DeskRow]);
  client.setQueryData(["read", "link"], LINK);
  const tree = (
    <QueryClientProvider client={client}>
      <Shell />
    </QueryClientProvider>
  );
  expect(renderToStaticMarkup(tree)).toContain('data-eid="grid"');
  // Both reads invalidated and in flight again, their answers still in hand.
  for (const path of ["desks", "link"]) client.getQueryCache().find({ queryKey: ["read", path] })!.setState({ isInvalidated: true, fetchStatus: "fetching" });
  const markup = renderToStaticMarkup(tree);
  expect(markup).toContain('data-eid="grid"');
  expect(markup).not.toContain('data-eid="frame.pending"');
});

test("on a page that is not a chart, chart-only chrome is not shown and the rest of the toolbar keeps its place", () => {
  const renderView = (view: View) => {
    const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
    client.setQueryData(["read", "desks"], DESKS);
    client.setQueryData(["read", "link"], LINK);
    return renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <Frame desks={DESKS} link={LINK} linkRefused={null} view={view} onView={() => {}} undecided={false} refused={null} />
      </QueryClientProvider>,
    );
  };
  const onDesk = renderView("desk");
  for (const eid of ["stub.left", "stub.center", "stub.right"]) {
    expect(onDesk).toContain(`data-eid="${eid}"`);
  }
  expect(onDesk).not.toContain('data-eid="toolbar.close"');

  for (const view of ["connections", "accounts"] as const) {
    const onPage = renderView(view);
    for (const eid of ["stub.left", "stub.center", "stub.center.second", "stub.right", "toolbar.layouts"]) {
      expect(onPage).not.toContain(`data-eid="${eid}"`);
    }
    expect(onPage).toContain('data-eid="toolbar.close"');
    const marks = ['class="tb-sp"', 'data-eid="toolbar.fullscreen"', 'data-eid="toolbar.trade"', 'data-eid="stub.trade"'];
    const found = marks.map((mark) => onPage.indexOf(mark));
    expect(found.every((n) => n >= 0)).toBe(true);
    expect(found).toEqual([...found].sort((a, b) => a - b));
  }
});

test("Escape with no overlay open leaves a page for the desk, and on the desk does nothing", () => {
  const went: string[] = [];
  const onView = (view: View) => void went.push(view);
  expect(leavePage({ view: "accounts", onView })).toBe(true);
  expect(leavePage({ view: "desk", onView })).toBe(false);
  expect(went).toEqual(["desk"]);
});

test("the window says in words, in a status line, that Taji is not answering, and greys the figures, while its link is down or stale", () => {
  const renderLink = (link: { state: "on" | "off"; heard: string | null; stale: boolean }) => {
    const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
    client.setQueryData(["read", "desks"], DESKS);
    client.setQueryData(["read", "link"], LINK);
    return renderToStaticMarkup(
      <LinkNow.Provider value={{ ...link, window: true }}>
        <QueryClientProvider client={client}>
          <Frame desks={DESKS} link={LINK} linkRefused={null} view="desk" onView={() => {}} undecided={false} refused={null} />
        </QueryClientProvider>
      </LinkNow.Provider>,
    );
  };
  const down = renderLink({ state: "off", heard: "2:41 PM", stale: false });
  expect(down).toMatch(/<p class="fr-reach" role="status" data-eid="frame.reach">Taji isn&#x27;t answering · last heard 2:41 PM\. Orders at your broker keep working\. Figures may be old\.<\/p>/);
  expect(down).toContain('data-stale="true"');
  const stale = renderLink({ state: "on", heard: "2:41 PM", stale: true });
  expect(stale).toContain("Taji has not answered since 2:41 PM. Figures may be old.");
  expect(stale).toContain('data-stale="true"');
  const up = renderLink({ state: "on", heard: "2:41 PM", stale: false });
  expect(up).not.toContain("frame.reach");
  expect(up).not.toContain("data-stale");
});

test("Shell holds what it decided in state: no ref is written while it renders", () => {
  const body = readFileSync(new URL("./Shell.tsx", import.meta.url), "utf8").split("\n");
  // The component's own statements sit at two spaces; effects, handlers and JSX are deeper.
  const writes = body.filter((line) => /^ {2}\S.*\.current\s*(\|\||&&|\?\?)?=(?!=)/.test(line) || /(firstSeen|desksRefused|linkRefused|decided)\s*=\s*useRef/.test(line));
  expect(writes).toEqual([]);
});
