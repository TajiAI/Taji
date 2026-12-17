import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { sources } from "./sources";

// A role promises its keys: a listbox, tree or grid that no arrow key moves through is a list of buttons or a plain table,
// and a menu item outside a menu is a button. These are the roles whose keys a component carries itself.
const ARROWED = /role="(listbox|option|tree|treeitem|grid|gridcell|menuitem|menuitemradio|menuitemcheckbox)"/g;
const KEYED = [
  { file: "chart/ui/Catalog.tsx", role: "grid", why: "the search is its combobox: ↑↓ move the lit row" },
  { file: "chart/ui/Catalog.tsx", role: "gridcell", why: "the search's lit row, its aria-activedescendant, and its Link" },
  { file: "watchlist/ui/Watchlist.tsx", role: "grid", why: "↑↓, Space and ⇧↑↓ step and widen the picked row" },
  { file: "watchlist/ui/Watchlist.tsx", role: "gridcell", why: "the grid's cells" },
  { file: "chart/ui/TableView.tsx", role: "grid", why: "the lit cell: arrows, Home and End; Enter and ⌘C copy it" },
  { file: "chart/ui/Tools.tsx", role: "menuitemcheckbox", why: "a Base UI Menu's item, a toggle: the menu's arrows" },
];
const SWITCHERS = [
  "shell/LayoutTabs.tsx",
  "book/ui/Trading.tsx",
  "reference/ui/Financials.tsx",
  "chart/ui/Catalog.tsx",
  "chart/ui/BottomBar.tsx",
  "chart/ui/LeftStrip.tsx",
  "options/ui/Volume.tsx",
  "options/ui/BuilderDialogs.tsx",
  "chart/ui/IndicatorMenus.tsx",
  "watchlist/ui/advanced/Advanced.tsx",
  "chart/Sheet.tsx",
  "trade/Ticket.tsx",
  "options/ui/Options.tsx",
  "chart/ui/alerts/AlertsPanel.tsx",
];
// aria-current is valid only where at most one item is current at a time (never multi-selection).
const SINGLE_CURRENT = new Set([
  "shell/Answers.tsx",
  "shell/LeftBar.tsx",
  "shell/Phone.tsx",
  "options/ui/Volume.tsx",
  "options/ui/Filters.tsx",
  "calendar/ui/Calendar.tsx",
  "reference/ui/filings/Viewer.tsx",
  "watchlist/ui/Watchlist.tsx",
  "watchlist/ui/Watchlists.tsx",
  "table/Table.tsx",
  "link/Steps.tsx",
  "first/Progress.tsx",
  "agent/takeaway/Proposal.tsx",
]);

// One-of-N radios that stand on `ui/Segmented.tsx` (Base UI's RadioGroup, whose arrow keys move and pick): a hand-rolled role="radio" has none.
const ON_SEGMENTED = ["chart/Sheet.tsx", "ui/SymbolSearch.tsx"];

const own = () =>
  sources()
    .filter(([, file]) => file.endsWith(".tsx") && !file.startsWith("liquikit/") && !file.startsWith("components/") && !/\.test\.tsx$/.test(file))
    .map(([root, file]) => ({ file, text: readFileSync(join(root, file), "utf8") }));

const hits = () => own().flatMap(({ file, text }) => [...text.matchAll(ARROWED)].map((m) => ({ file, role: m[1]! })));

test("listbox, tree, grid and menu item roles stand only where keys move through them", () => {
  const keyed = (hit: { file: string; role: string }) => KEYED.some((one) => one.file === hit.file && one.role === hit.role);
  expect(hits().filter((hit) => !keyed(hit)).map((hit) => `${hit.file}: ${hit.role}`)).toEqual([]);
});

test("the radio groups of the settings dialog's picker and the symbol search are Segmented, not hand-rolled", () => {
  const radios = own().filter(({ file, text }) => ON_SEGMENTED.includes(file) && /role="radio"/.test(text));
  expect(radios.map(({ file }) => file)).toEqual([]);
});

test("every keyed role still stands", () => {
  const all = hits();
  expect(KEYED.filter((one) => !all.some((hit) => hit.file === one.file && hit.role === one.role)).map((one) => `${one.file}: ${one.role}`)).toEqual([]);
});

test("every role=grid carries keyboard handling", () => {
  const grids = own().filter(({ text }) => text.includes('role="grid"'));
  expect(grids.filter(({ text }) => !text.includes("onKeyDown")).map(({ file }) => file)).toEqual([]);
});

test("one-of-N view switchers use Base UI Tabs instead of raw tablist/tab roles", () => {
  const byFile = new Map(own().map(({ file, text }) => [file, text]));
  for (const file of SWITCHERS) {
    const text = byFile.get(file);
    expect(text).toBeDefined();
    expect(text).toMatch(/"@base-ui\/react\/tabs"|\bTabs\b[^;]*from "@taji\/plugin\/kit"/);
    expect(text).toContain("<Tabs.Root");
    expect(text).toContain("<Tabs.List");
    expect(text).toContain("<Tabs.Tab");
    expect(text).not.toMatch(/role="tablist"|role="tab"/);
  }
});

// A pick that swaps content is Base UI Tabs, a filter of one list pressed buttons.
test("no raw tablist stands", () => {
  expect(own().filter(({ text }) => /role="tablist"/.test(text)).map(({ file }) => file)).toEqual([]);
});

test("aria-current stands only on singular current-item controls, never multi-selection", () => {
  const bad = own().flatMap(({ file, text }) => {
    const matches = [...text.matchAll(/aria-current=\{([^}]+)\}/g)];
    return matches
      .filter((m) => !SINGLE_CURRENT.has(file) || /\b(?:includes|has)\s*\(/.test(m[1]!))
      .map((m) => `${file}: ${m[0]}`);
  });
  expect(bad).toEqual([]);
});

test("Trading tabs are never hidden by CSS while remaining in the Tabs composite", () => {
  const css = readFileSync(new URL("../../plugins/book/ui/trading.css", import.meta.url), "utf8");
  expect(css).not.toMatch(/\.tp-tab\[data-tab="[^"]+"\]\s*\{\s*display\s*:\s*none/);
});
