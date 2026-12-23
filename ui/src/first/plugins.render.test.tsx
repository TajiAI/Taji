import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { registerDom } from "@taji/kit/test/dom";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import rows from "../../../engine/crates/taji/tests/fixtures/wire/plugin-rows.json";
import Plugins from "./Plugins";

registerDom();

const parsed = rows as unknown as Record<string, { name: string; card: { value: string } | null }>;
const row = (id: string) => ({ id, name: parsed[id]!.name, card: parsed[id]!.card });

/** The step over `/read/plugins` holding `plugins` and `/read/agent` holding `platforms`, as a DOM. */
function shown(plugins: unknown[], platforms: unknown[] = []) {
  const client = new QueryClient();
  client.setQueryData(["read", "plugins"], plugins);
  client.setQueryData(["read", "agent"], { platforms });
  const html = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Plugins onContinue={() => {}} />
    </QueryClientProvider>,
  );
  return new DOMParser().parseFromString(html, "text/html");
}

test("the four built in, in order, each with its art, name, Built in and its manifest's card line; one not served is left out", () => {
  const page = shown([row("taji-sectors"), row("yahoo"), row("taji-orderflow"), row("taji-gex")]);
  expect(page.querySelector("h1")!.textContent).toBe("Plugins make Taji yours");
  expect(page.querySelector(".first-lede")!.textContent).toBe("A plugin adds a pane, an indicator or a data source. These four come built in.");
  const cards = [...page.querySelectorAll<HTMLElement>("li.first-plug")];
  expect(cards.map((one) => one.dataset.eid)).toEqual(["first.plugin.taji-orderflow", "first.plugin.taji-gex", "first.plugin.taji-sectors"]);
  expect(cards.map((one) => [one.querySelector("b")!.textContent, one.querySelector("p")!.textContent])).toEqual([
    ["Order flowBuilt in", "Book heatmap, footprint and delta."],
    ["GEXBuilt in", "Dealer gamma levels by strike."],
    ["Sector heatmapBuilt in", "Today's moves, sector by sector."],
  ]);
  for (const one of cards) expect(one.querySelector(".first-plug-art")!.children).toHaveLength(1);
  expect(page.querySelector('[data-eid="first.continue"]')!.textContent).toBe("Open my desk");
  expect(page.querySelector(".first-status")!.textContent).toBe("Find more in Plugins, any time.");
});

test("the agent app connected writes new ones by name, the ask typed toward the pane it makes; with none, connect one first", () => {
  const agents = [
    { id: "codex", name: "Codex", config: "~", registered: false, command: null, current: false },
    { id: "claude-code", name: "Claude Code", config: "~", registered: true, command: null, current: true },
  ];
  const write = (page: Document) => page.querySelector('[data-eid="first.plugins.write"]')!;
  const named = write(shown([row("taji-gex")], agents));
  expect(named.querySelector("b")!.textContent).toBe("Claude Code writes new ones");
  expect(named.querySelector(".first-plug-sub")!.textContent).toBe("Describe a pane, an indicator or a data source.");
  expect(named.querySelector('[data-eid="first.plugins.made"]')!.textContent).toBe("Unusual volume · new pane");
  const none = write(shown([row("taji-gex")], agents.map((one) => ({ ...one, current: false }))));
  expect(none.querySelector("b")!.textContent).toBe("Your agent writes new ones");
  expect(none.querySelector(".first-plug-sub")!.textContent).toBe("Connect an agent, then describe what you want.");
});

test("in a narrow window the writing card's demo goes under its words, across the card, its ask whole and its pane one under the other", () => {
  const css = readFileSync(new URL("./first.css", import.meta.url), "utf8");
  const narrow = /@media \(max-width:700px\)\{\n([\s\S]*?)\n\}/.exec(css)?.[1];
  expect(narrow).toContain(".first-plug-write{grid-template-columns:auto minmax(0,1fr)}");
  expect(narrow).toContain(".first-plug-run{grid-column:1/-1;flex-direction:column;align-items:stretch}");
  expect(narrow).toContain(".first-plug-demo{flex:none;display:block;align-content:center;height:52px;white-space:normal}");
});
