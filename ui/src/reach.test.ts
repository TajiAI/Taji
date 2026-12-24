import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";

// What a keyboard, an IME, a contrast theme and a stray link must find in the pages and sheets as written.
const read = (path: string) => readFileSync(join(import.meta.dir, "../..", path), "utf8");

test("a link with no target of its own opens outside the page, never over it: an agent answer's markdown link", () => {
  for (const page of ["ui/index.html", "ui/sheet/index.html"]) expect(read(page)).toContain('<base target="_blank" />');
});

test("what Taji says and a table's cells can be selected and copied; the chrome cannot", () => {
  const css = read("packages/kit/base.css");
  expect(css).toContain("html{background:var(--surface-1);-webkit-user-select:none;user-select:none}");
  expect(css).toContain(":is(input,textarea,[contenteditable],p,td,.t-body,[role=status],[role=alert],[aria-live]){-webkit-user-select:text;user-select:text}");
  expect(read("ui/src/shell/notices.css")).toContain(".nt-stack .toast-body{-webkit-user-select:text;user-select:text}");
  // An answer's lists, headings and code, not only its paragraphs, so a reply can quote any of it.
  expect(read("ui/src/agent/agent.css")).toContain('.agent :is([data-slot="aui_assistant-message-content"],[data-slot="aui_user-message-root"]){-webkit-user-select:text;user-select:text}');
});

test("base.css keeps the keyboard focus ring on checkboxes, radios and range sliders", () => {
  expect(read("packages/kit/base.css")).toContain(
    ":is(input:not([type=checkbox],[type=radio],[type=range]),textarea,select,[contenteditable]):focus-visible{outline:none}"
  );
});

test("options.css names no undefined --ring-focus token", () => {
  const css = read("plugins/options/ui/options.css");
  expect(css).not.toContain("--ring-focus");
  expect(css).toContain(".oxt-field:focus-within{box-shadow:var(--rim-focus)}");
});

test("options.css .ox-item draws keyboard focus", () => {
  expect(read("plugins/options/ui/options.css")).toContain(".ox-item:focus-visible{background:var(--surface-2)}");
});

test("a chart's plot is a tab stop ringed inside on a keyboard's focus alone", () => {
  const css = read("plugins/chart/ui/chart.css");
  expect(css).toContain('html:not([data-input="pointer"]) .chart:focus-visible::after{content:"";position:absolute;inset:0;z-index:6;pointer-events:none;outline:1.5px solid var(--focus-ring);outline-offset:-3.5px}');
  expect(css).not.toContain(".chart:focus{outline:none}");
});

test("strategy.css shows row size controls on keyboard focus and when hover is absent", () => {
  const css = read("plugins/options/ui/strategy.css");
  expect(css).not.toContain("visibility:hidden");
  expect(css).toContain(".ob-add-row:is(:hover,:focus-within) .ob-add-size:not(.held)>*{opacity:1}");
  expect(css).toContain("@media (hover:none)");
});

test("ladder.css expands stacked order chips on keyboard focus as well as hover", () => {
  const css = read("plugins/ladder/ui/ladder.css");
  expect(css).not.toContain(".dm-side:hover .dm-chip");
  expect(css).toContain(".dm-side:is(:hover,:focus-within) .dm-chip{width:auto}");
});

test("a sorted head is styled by aria-sort's presence: only the sorted head carries it", () => {
  for (const sheet of ["plugins/options/ui/finder.css", "plugins/watchlist/ui/desk.css"]) {
    const text = read(sheet);
    expect(text).not.toContain('aria-sort="none"');
    expect(text).toContain("[aria-sort]");
  }
});

test("trade.css styles the ticket field box when its input is aria-invalid, not the box itself", () => {
  const css = read("ui/src/trade/trade.css");
  expect(css).not.toContain('.tk-box[aria-invalid="true"]');
  expect(css).toContain('.tk-box:has(input[aria-invalid="true"]){border-color:var(--down)}');
});

test("a fact is --ink-2, never --ink-3; a context menu's key hint --ink-2", () => {
  for (const [path, rule] of [
    ["packages/kit/base.css", ".unserved{display:flex;flex-direction:column;gap:var(--sp-4);padding:var(--sp-24) var(--sp-16);text-align:center;color:var(--ink-2);"],
    ["ui/src/shell/frame.css", ".go-date .said{font-size:var(--fs-micro);color:var(--ink-2)}"],
    ["plugins/book/ui/trading.css", ".tp-ro-note{flex-basis:100%;font-size:var(--fs-table-3);color:var(--ink-2)}"],
    ["plugins/calendar/ui/calendar.css", ".cal-foot{margin:0;padding:var(--sp-16) 14px;font-size:var(--fs-table-3);line-height:var(--lh-dense);color:var(--ink-2)}"],
    ["ui/src/shell/approval-card.css", ".ask-left{margin-right:auto;font-size:var(--fs-dense);color:var(--ink-2);white-space:nowrap}"],
    ["ui/src/shell/approval-card.css", ".ask-rows dt{color:var(--ink-2)}"],
    ["ui/src/link/sheet.css", ".ls-src{margin-top:var(--sp-8);font-size:var(--fs-dense);color:var(--ink-2)}"],
    ["plugins/chart/ui/gesture.css", ".ctxmenu .kb{margin-left:10px;padding-top:2px;font-size:var(--fs-dense);color:var(--ink-2)}"],
    ["ui/src/trade/trade.css", ".tk-term{display:inline-flex;align-items:center;min-width:var(--row);min-height:var(--row);padding:0;color:var(--ink-2);"],
    ["ui/src/trade/trade.css", ".tk-by{grid-column:1/-1;color:var(--ink-2)}"],
    ["packages/kit/table/table.css", "font-size:var(--fs-caption);color:var(--ink-2)}"],
  ])
    expect(read(path)).toContain(rule);
});

test("the link sheet's words hold the overlay floor, on Taji glass's body and no colour of its own", () => {
  for (const path of ["ui/src/link/sheet.css", "ui/src/link/steps.css", "ui/src/link/vault.css", "ui/src/link/wipe.css", "ui/src/sheet/install.css"])
    expect(read(path)).not.toMatch(/ink-3|fs-micro|fs-body|#[0-9a-f]{6}/);
  expect(read("ui/src/link/sheet.css")).toContain("html.sheet-view .lsheet{inset:0;border-radius:var(--r-glass-dialog);background:var(--glass-tint)}");
  expect(read("packages/kit/base.css")).toContain('.glass-ui-button[data-variant="prominent"] .glass-ui-button__label{color:var(--on-accent);font-weight:500}');
});

test("the other glass surfaces hold the overlay floor; --ink-3 stays on a disabled word, a focus border, a glyph ring, a row's chevron and a dot, --fs-micro on a chip", () => {
  const kept = [
    ".al-num:focus-within{border-color:var(--ink-3)}",
    ".al-field:focus-within{border-color:var(--ink-3)}",
    ".al-row[data-disabled]{color:var(--ink-3)}",
    ".connections .glyph.ring{border:1px solid var(--ink-3)}",
    ".connections .glyph.unmeasured{border:1px dotted var(--ink-3)}",
    ":is(.connections,.first-accounts,.brokerage-pick) .cx-chev{color:var(--ink-3)}",
    ".acc-chip{display:inline-flex;align-items:center;min-height:19px;padding:0 6px;border-radius:var(--r-chip);background:var(--tag);color:var(--ink-2);font-size:var(--fs-micro);font-weight:500}",
    ".app-mono{display:grid;place-items:center;width:100%;height:100%;border-radius:var(--r-chip);background:var(--tag);color:var(--ink-2);font:600 var(--fs-micro)/1 var(--sans)}",
    ".tk-box:focus-within{border-color:var(--ink-3)}",
    ".tk-box[data-disabled]{color:var(--ink-3)}",
    ".nt-head .dot{background:var(--ink-3)}",
  ];
  const said: string[] = [];
  for (const path of ["ui/src/connections/page.css", "ui/src/agent/agent.css", "plugins/chart/ui/alert.css", "ui/src/accounts/page.css", "ui/src/trade/trade.css", "ui/src/shell/notices.css", "ui/src/shell/approval-card.css"])
    for (const line of read(path).split("\n")) if (/ink-3|fs-micro|fs-body/.test(line)) said.push(line);
  expect(said.toSorted()).toEqual(kept.toSorted());
});

test("every drawn scrollbar's thumb is --scrollbar-thumb: WebKit's geometry in Chromium, scrollbar-color elsewhere", () => {
  const base = read("packages/kit/base.css");
  expect(base).toContain("background:var(--scrollbar-thumb) content-box}");
  expect(base).toMatch(/@supports not selector\(::-webkit-scrollbar\)\{\s*\.tb-scroll,\.sh-body,\.ix-list,\.search \.list\{scrollbar-width:thin;scrollbar-color:var\(--scrollbar-thumb\) transparent\}/);
  for (const path of ["packages/kit/table/table.css", "ui/src/accounts/page.css"]) {
    expect(read(path)).toContain("scrollbar-color:var(--scrollbar-thumb) transparent");
    expect(read(path)).not.toContain("scrollbar-color:var(--line-strong)");
  }
});

test("the book pane's tabs fold in `bookTabs`, never by CSS", () => {
  const css = read("plugins/book/ui/trading.css");
  expect(css).not.toMatch(/\.tp-tab\[data-tab="\w+"\]\{display:none\}/);
});

test("a sideways scroll with its bar hidden fades at its end while more lies there: the ticket's order kinds, as a table", () => {
  const fade = "mask-image:linear-gradient(to left,transparent,black var(--scroll-fade));animation:scroll-fade linear both;animation-timeline:scroll(self inline)";
  expect(read("ui/src/trade/trade.css")).toMatch(new RegExp(`\\.tk-tabs\\{[^}]*scrollbar-width:none;[^}]*${fade.replace(/[\\^$.*+?()[\]{}|]/g, "\\$&")}`));
  expect(read("packages/kit/table/table.css")).toContain(fade);
  expect(read("packages/kit/tokens.css")).toContain("@keyframes scroll-fade{from,85%{--scroll-fade:48px}to{--scroll-fade:0px}}");
});

test("under reduced transparency a frosted strip is solid: its fill over what lies beneath, no backdrop", () => {
  const solid = (path: string, rules: string[]) => {
    const block = read(path).match(/@media \(prefers-reduced-transparency:reduce\)\{([\s\S]*?)\n\}/)?.[1] ?? "";
    for (const rule of rules) expect(block).toContain(rule);
  };
  solid("plugins/options/ui/chain.css", [".ox-exp{background:linear-gradient(var(--ox-fill) 0 0) var(--agent);backdrop-filter:none}"]);
  solid("plugins/options/ui/options.css", [".oxt{background:linear-gradient(var(--ox-ticket) 0 0) var(--agent);backdrop-filter:none}"]);
  solid("packages/kit/table/table.css", [".tbl.fit th:first-child,.tbl.fit td:first-child{background:var(--glass-pane-tint,var(--ground));backdrop-filter:none}"]);
  // Every liquikit glass: glass.tsx sets its frost's backdrop-filter and its body's opacity inline, each frame.
  solid("packages/kit/base.css", [
    ":is(.glass__frost,.glass__backdrop){-webkit-backdrop-filter:none!important;backdrop-filter:none!important}",
    ".glass__tint{opacity:1!important}",
  ]);
  solid("ui/src/first/first.css", [".first.warm .first-top{background:linear-gradient(var(--glass-hud-fill) 0 0) var(--ground);-webkit-backdrop-filter:none;backdrop-filter:none}"]);
});

test("under reduced motion the Agent kit's enters and exits land at their end state, after the utilities they override", () => {
  const css = read("ui/src/agent/kit.css");
  const rule = '@media (prefers-reduced-motion: reduce) {\n  :is([class*=":animate-in"], [class*=":animate-out"]) { animation: none; }\n}';
  expect(css).toContain(rule);
  expect(css.indexOf('@import "tailwindcss/utilities.css"')).toBeLessThan(css.indexOf(rule));
});

test("a small act's hit area is 24px by a transparent ::after; its drawn box keeps its size", () => {
  for (const [path, act, inset] of [
    ["plugins/chart/ui/alert.css", ".al-rm", "-2px"],
    ["plugins/options/ui/options.css", ".oxt-x", "-2px"],
    ["plugins/watchlist/ui/desk.css", ".sn-act", "-3px"],
  ]) {
    const css = read(path!);
    expect(css).toMatch(new RegExp(`\\${act}\\{[^}]*position:relative`));
    expect(css).toContain(`${act}::after{content:"";position:absolute;inset:${inset}}`);
  }
});

test("a switch's thumb slides by translate and an order line's ring grows by scale, each from its identity at rest", () => {
  const trade = read("ui/src/trade/trade.css");
  expect(trade).toContain("translate:0;transition:translate var(--dur-1) var(--ease-out)}");
  expect(trade).toContain('.tk-switch[aria-checked="true"] i{translate:18px;background:var(--ink-white)}');
  const frame = read("ui/src/shell/frame.css");
  expect(frame).toContain("translate:0;transition:translate var(--dur-switch) ease-out}");
  expect(frame).toContain('[data-on="true"] .lo-thumb{translate:18px}');
  const chart = read("plugins/chart/ui/chart.css");
  expect(chart).toContain("scale:1;transition:scale var(--dur-1) var(--ease-out),box-shadow var(--dur-1) var(--ease-out)}");
  expect(chart).toContain(".orders .ring:hover,.orders .dragging .ring{scale:1.25;box-shadow:var(--lit)}");
  for (const css of [trade, frame, chart]) expect(css).not.toMatch(/transform:(translateX\(18px\)|scale\(1\.25\))/);
});

test("the market card's weekday is sized by a token", () => {
  expect(read("plugins/chart/ui/chart.css")).toContain(".st-row .wd{flex:none;width:30px;padding-top:3px;font-size:var(--fs-weekday);");
  expect(read("packages/kit/tokens.css")).toMatch(/--fs-weekday: 10px;/);
});

test("a menu row's resting clear fill leaves a highlighted, checked or inverted row its own", () => {
  const css = read("packages/kit/base.css");
  expect(css).toContain('.float .tb-item:not([data-highlighted],[data-checked],[data-on="true"]){background:none}');
});

test("a page's glass bleed is clipped on both axes, so overflow-clip-margin applies; the matrix's edge fades once, in the table's own mask", () => {
  for (const [path, rule] of [["ui/src/connections/page.css", ".connections-page{"], ["ui/src/accounts/page.css", ".ac-page{"]] as const) {
    const css = read(path);
    const line = css.split("\n").find((one) => one.includes(rule))!;
    expect(line).toContain("overflow:clip;overflow-clip-margin:var(--sp-16)");
    expect(line).not.toContain("overflow-x");
  }
  expect(read("ui/src/connections/page.css")).not.toContain(".wide[data-more]::after");
});

test("the Connections page's breakpoints are its own width's container queries, not a measured data-w", () => {
  const css = read("ui/src/connections/page.css");
  expect(css).toContain("container:connections-w/inline-size");
  expect(css).toContain("@container connections-w (width < 840px)");
  expect(css).not.toContain("data-w");
  expect(read("ui/src/connections/Page.tsx")).not.toContain("data-w");
});

test("each scroller with a sticky head sets scroll-padding-top to that head's height", () => {
  for (const [path, scroller, px] of [
    ["plugins/book/ui/trading.css", ".tp-scroll", "36px"],
    ["plugins/options/ui/finder.css", ".fx-table", "50px"],
    ["plugins/options/ui/chain.css", ".ox-table", "113px"],
    ["plugins/screener/ui/screener.css", ".scr-scroll", "50px"],
    ["plugins/calendar/ui/calendar.css", ".cal-list", "36px"],
  ] as const) {
    const line = read(path).split("\n").find((one) => one.startsWith(`${scroller}{`))!;
    expect(line).toContain(`scroll-padding-top:${px}`);
  }
});

test("the mention popover's CSS anchors sit behind @supports, with a box at the viewport's bottom otherwise", () => {
  const css = read("ui/src/agent/agent.css");
  const base = css.split("\n").find((l) => l.startsWith(".cp-mentions.float{"))!;
  expect(base).not.toMatch(/anchor/);
  expect(css).toMatch(/@supports \(anchor-name:--x\)\{\s*\.cp-mentions\.float\{position-anchor:--composer;[^}]*anchor\(top\)[^}]*anchor\(left\)[^}]*anchor\(right\)/);
});

test("the approvals column stands left of a floating ticket: both fixed, else the ticket is no anchor of the column's", () => {
  const css = read("ui/src/shell/notices.css");
  expect(css).toMatch(/\.notices,\.apv\{[^}]*position:fixed/);
  expect(css).toContain("right:anchor(--ticket left,anchor(right))");
  expect(read("ui/src/trade/trade.css")).toMatch(/\.ticket\.float\{position:fixed;[^}]*anchor-name:--ticket;/);
});

test("no window screen's source names a TAJI_ env variable", () => {
  const files = [...new Bun.Glob("{ui/src,plugins/*/ui}/**/*.tsx").scanSync({ cwd: join(import.meta.dir, "../..") })].filter((f) => !/\.test\.|node_modules/.test(f));
  expect(files.filter((f) => /TAJI_[A-Z]/.test(read(f)))).toEqual([]);
});

test("a heading focus is moved to (tabindex=-1, a page's or a provider's title) draws no ring; a control's keyboard focus keeps it", () => {
  const base = read("packages/kit/base.css");
  expect(base).toContain(':is(h1,h2,h3)[tabindex="-1"]:focus-visible{outline:none}');
  expect(base).toContain(":focus-visible{outline:3px solid var(--focus-ring);outline-offset:1px}");
});
