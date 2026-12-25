import { expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import book from "../../../engine/crates/taji/tests/fixtures/wire/trading-book.json";
import trades from "../../../engine/crates/taji/tests/fixtures/wire/trading-book-trades.json";
import { TODAY_TIP } from "@taji/kit/book/rows";
import { bookPath, Refused, type BookNode } from "@taji/plugin";
import { hold } from "@taji/plugin/window";
import { PERIODS, tradesPath } from "./model";
import Page from "./Page";

const LIVE = book as unknown as BookNode;
const desks = [{ id: "01994f5c-8f00-7000-8000-00000000cafe", name: "Momentum", active: true, notes: 0 }];

/** The page over a kernel whose reads at the seeded paths answered (an `Error` refused it); every other read pending. */
function shown(answers: Record<string, unknown>, stage = "live") {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "ui"], { stage });
  client.setQueryData(["read", "desks"], desks);
  for (const [path, answer] of Object.entries(answers)) {
    if (answer instanceof Error) client.getQueryCache().build(client, { queryKey: ["read", path] }).setState({ status: "error", error: answer, fetchStatus: "idle" });
    else client.setQueryData(["read", path], answer);
  }
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Page chart={null} onView={() => {}} />
    </QueryClientProvider>,
  );
}

const live = (more: Record<string, unknown> = {}) => shown({ [bookPath("live")]: LIVE, [tradesPath("live", "7", LIVE.since_utc)]: trades, ...more });

test("the totals sum nothing themselves: each is the kernel's, and buying power reads per account, never a sum", () => {
  const markup = live();
  expect(markup).toContain("$260,000.00");
  expect(markup).toContain("+$981.90");
  expect(markup).toContain("$105,000.00");
  expect(markup).toContain("Per account");
  expect(markup).toContain("Not summed: no one account can spend the total");
  // The four accounts' buying powers, each on its own card; no figure adds them up.
  for (const bp of ["$200,000.00", "$5,000.00", "$100,000.00"]) expect(markup).toContain(bp);
  expect(markup).not.toContain("$345,000.00");
});

test("a total that leaves an account out names it", () => {
  const tradovate = LIVE.accounts.find((one) => one.brokerage === "tradovate")!;
  expect(live()).toContain(`Leaves out ${tradovate.alias}, which states none"`);
});

test("an account kept in yen draws its own figures in yen, and the totals it joins none of say so", () => {
  const ibkr = LIVE.accounts.find((one) => one.brokerage === "ibkr")!;
  const { totals } = LIVE;
  const yen: BookNode = {
    ...LIVE,
    accounts: LIVE.accounts.map((one) => (one === ibkr ? { ...one, currency: "JPY", equity: "15000000", cash: "9000000", buying_power: "30000000", share_pct: null } : one)),
    totals: { ...totals, equity: "160000", unstated: { ...totals.unstated, equity: [ibkr.id] } },
  };
  const markup = shown({ [bookPath("live")]: yen });
  const from = markup.indexOf(`data-eid="accounts.card.${ibkr.id}"`);
  const card = markup.slice(from, markup.indexOf('data-eid="accounts.card.', from + 1));
  for (const figure of ["¥15,000,000", "¥9,000,000", "¥30,000,000"]) expect(card).toContain(`>${figure}<`);
  expect(markup).not.toContain("$15,000,000");
  expect(markup).toContain(`Leaves out ${ibkr.alias}, which states none in dollars"`);
  const grid = matrix({ [bookPath("live")]: yen });
  expect(grid).toContain("¥15,000,000");
  expect(grid).toContain(`Excludes ${ibkr.alias}: no balance stated in dollars"`);
});

test("a card per account, its brokerage's mark, its kind and its share of the book; a futures row shows its margin", () => {
  const markup = live();
  for (const row of LIVE.accounts) expect(markup).toContain(`data-eid="accounts.card.${row.id}"`);
  for (const brokerage of ["schwab", "ibkr", "tradovate", "robinhood-agentic"]) expect(markup).toContain(`data-brokerage="${brokerage}"`);
  expect(markup).toContain("Live · margin · equities, options");
  expect(markup).toContain("Linked · delayed");
  expect(markup).toContain("38.46% of the live book");
  expect(markup).toContain("Auto-liquidate at");
  expect(markup).toContain("$25,000.00");
  expect(markup).not.toContain("Bound");
});

test("an account whose trading is halted says why on its card, beside the act that resumes it", () => {
  const { id } = LIVE.accounts[0]!;
  const lines = (markup: string) => [...markup.matchAll(/data-eid="accounts\.card\.(.*?)\.halted">(.*?)</g)].map((one) => [one[1], one[2]]);
  const markup = live({ [`trading/${id}/account`]: { halt: true, halt_reason: "the disk is full" } });
  expect(lines(markup)).toEqual([[id, "Trading is halted: the disk is full."]]);
  expect(markup).toContain(`data-eid="accounts.card.${id}.halted.resume"`);
  expect(live()).not.toContain(".halted");
});

test("a card's name keeps the first row to itself: the state chip sits under it, and the card's tip carries the full name", () => {
  const markup = live();
  const ibkr = LIVE.accounts.find((one) => one.brokerage === "ibkr")!;
  const card = markup.slice(markup.indexOf(`data-eid="accounts.card.${ibkr.id}"`));
  const head = card.slice(0, card.indexOf('class="ac-card-fig"'));
  expect(head).toContain(`data-tip="${ibkr.alias}\nShow its positions"`);
  const name = head.slice(head.indexOf('class="ac-card-nm"'));
  expect(name.indexOf('class="nm"')).toBeLessThan(name.indexOf('class="ac-state"'));
  expect(head.slice(0, head.indexOf('class="ac-card-nm"'))).not.toContain('class="ac-state"');
});

test("by symbol, a position held in two accounts is one row at the kernel's blended average, its legs marked", () => {
  const markup = live();
  const amd = markup.slice(markup.indexOf('data-eid="accounts.position.AMD"'), markup.indexOf('data-eid="accounts.position.MNQZ26"'));
  expect(amd).toContain("100.00");
  expect(amd).toContain("+$600.00");
  expect(amd).toContain("400 of 600");
  expect(amd).toContain("You (200) · Momentum · breakout (400)");
  expect(amd.match(/data-brokerage=/g)?.length).toBe(2);
  // AAPL's average is the kernel's 228.825 at an equity's two places.
  expect(markup).toContain("228.83");
});

test("a position off a mark that is not live carries its chip beside the price and the P&L; a live one, none", () => {
  const markup = live();
  const row = (symbol: string) => {
    const from = markup.indexOf(`data-eid="accounts.position.${symbol}"`);
    return markup.slice(from, markup.indexOf("</tr>", from));
  };
  const nvda = row("NVDA");
  expect(nvda).toContain('data-eid="mark.liveness"');
  expect(nvda).toContain('data-liveness="delayed"');
  expect(row("AAPL")).not.toContain('data-eid="mark.liveness"');
});

test("the matrix: an account per column by its short name, the book's net, equity and today to the dollar", () => {
  const markup = matrix();
  expect(markup).toContain('data-eid="accounts.matrix"');
  expect(markup).toContain(">Net<");
  expect(markup).toContain("+$600");
  expect(markup).toContain("$260,000");
  expect(markup).toContain('aria-label="Quotes delayed"');
  // Spending power and capital live on the cards, not the grid.
  expect(markup).not.toContain("Can still spend");
  // The first held cell is picked: AAPL at the first account holding it, and who placed it.
  expect(markup).toContain('data-eid="accounts.detail"');
  expect(markup).toContain("You and your agent");
  expect(markup).toContain("Outside Taji");
});

test("the page shows the window's stage and draws no switch of its own", () => {
  const markup = live();
  expect(markup).toContain('data-stage="live"');
  expect(markup).not.toContain('data-eid="accounts.stage"');
  expect(shown({}, "paper")).toContain('data-stage="paper"');
});

function matrix(more: Record<string, unknown> = {}) {
  hold("taji.accounts.positions", "matrix");
  try {
    return live(more);
  } finally {
    hold("taji.accounts.positions", null);
  }
}

test("trade history: every round trip with its account's mark and who placed it, newest first", () => {
  const markup = live();
  expect(markup).toContain('data-eid="accounts.trades"');
  expect(markup).toContain("Your agent");
  expect(markup).toContain(">10:05<");
  expect(markup).toContain("+0.89%");
  expect(markup).toContain("The newest 5 of 7");
  expect(PERIODS.map((one) => one.label)).toContain("Last 7 days");
});

test("trade history: the P&L is headed as the gross figure it is, beside the fees the kernel states", () => {
  const [paid, ...rest] = trades.rows;
  const markup = live({ [tradesPath("live", "7", LIVE.since_utc)]: { ...trades, rows: [{ ...paid, fees: "4.5" }, ...rest] } });
  const table = markup.slice(markup.indexOf('data-eid="accounts.trades"'));
  const heads = [...table.matchAll(/<th[^>]*>(.*?)<\/th>/g)].map((one) => one[1]!.replace(/<[^>]+>/g, ""));
  const pnl = heads.indexOf("P&amp;L");
  expect(heads.slice(pnl, pnl + 2)).toEqual(["P&amp;L", "Fees"]);
  const cells = (trip: { account: string; id: string }) => {
    const row = table.slice(table.indexOf(`data-eid="accounts.trade.${trip.account}.${trip.id}"`));
    return [...row.slice(0, row.indexOf("</tr>")).matchAll(/<td[^>]*>(.*?)<\/td>/g)].map((one) => one[1]!.replace(/<[^>]+>/g, "")).slice(pnl, pnl + 2);
  };
  expect(cells(paid!)).toEqual(["+$225.00", "$4.50"]);
  expect(cells(rest[1]!)).toEqual(["−$96.00", "—"]);
});

test("one account: no Held at, no share bar, and the totals show its own buying power", () => {
  const one: BookNode = { ...LIVE, accounts: LIVE.accounts.filter((row) => row.brokerage === "schwab") };
  const markup = shown({ [bookPath("live")]: one });
  expect(markup).not.toContain("Held at");
  expect(markup).not.toContain("of the live book");
  expect(markup).not.toContain("Per account");
  expect(markup).toContain("$100,000.00");
});

test("the sim row wears Taji's own mark", () => {
  const none = { equity: null, cash: null, buying_power: null, margin: null, margin_used_pct: null, day: null, open_risk: null, share_pct: null, liveness: null };
  const sim = { ...LIVE.accounts[0]!, ...none, id: "taji_sim", brokerage: "sim", alias: "sim", tail: "", live: false, kind: "" };
  const markup = shown({ [bookPath("paper")]: { ...LIVE, stage: "paper", accounts: [sim], positions: [], placed: [] } }, "paper");
  expect(markup).toContain('data-brokerage="sim"');
  expect(markup).toContain("tb-mark");
  expect(markup).toContain("Paper · Taji&#x27;s simulator");
});

test("a book stating no figure: one line in place of the five dashed tiles", () => {
  const none = { equity: null, cash: null, buying_power: null, margin: null, margin_used_pct: null, day: null, open_risk: null, share_pct: null, liveness: null };
  const sim = { ...LIVE.accounts[0]!, ...none, id: "taji_sim", brokerage: "sim", alias: "sim", tail: "", live: false, kind: "" };
  const totals = { ...LIVE.totals, equity: null, cash: null, day_pnl: null, day_pct: null, open_risk: null };
  const markup = shown({ [bookPath("paper")]: { ...LIVE, stage: "paper", accounts: [sim], positions: [], placed: [], totals } }, "paper");
  expect(markup).toContain("Your paper book is empty. Place a trade from the chart.");
  expect(markup).not.toContain("accounts.totals.equity");
});

test("no account in the stage: one line pointing at Connections; refused, the kernel's words; pending, no figure", () => {
  expect(shown({ [bookPath("live")]: { ...LIVE, accounts: [], positions: [], placed: [] } })).toContain("No live account yet");
  expect(shown({ [bookPath("live")]: new Refused("trading/book", 500, { error: "io", reason: "book unreadable" }) })).toContain("500 · io: book unreadable");
  const pending = shown({});
  expect(pending).toContain('data-eid="accounts.head"');
  expect(pending).not.toContain("accounts.totals");
});

test("the page's heading and the positions' title take focus: the window opens the page, a card's pick reaches the positions", () => {
  const markup = live();
  expect(markup).toContain('<h1 tabindex="-1" data-eid="page.title">Accounts</h1>');
  expect(markup).toContain('<h2 tabindex="-1" class="flip-title">');
});

test("Today says what it counts: the strip's cell, each card's figure and the matrix's row carry the one tip, reachable by keyboard", () => {
  const tip = TODAY_TIP.replaceAll("'", "&#x27;");
  // The opening tags that carry the tip, as the markup writes them.
  const tagged = (markup: string, marker: string) => (markup.match(/<[^<>]+>/g) ?? []).filter((tag) => tag.includes(marker) && tag.includes(`data-tip="${tip}`));
  const strip = tagged(live(), 'data-eid="accounts.totals.day"');
  expect(strip.length).toBe(1);
  expect(strip[0]).toContain('tabindex="0"');
  const cards = tagged(live(), 'class="day num');
  expect(cards.length).toBe(LIVE.accounts.length);
  for (const card of cards) expect(card).toContain('tabindex="0"');
  const rows = tagged(matrix(), 'class="ac-foot-k"');
  expect(rows.length).toBe(1);
  expect(rows[0]).toContain('tabindex="0"');
});

test("the Positions' Today headers carry the tip, reachable by keyboard, in every layout", () => {
  const tip = TODAY_TIP.replaceAll("'", "&#x27;");
  for (const layout of ["symbol", "account", "desk"]) {
    hold("taji.accounts.positions", layout);
    try {
      const heads = live().match(/<span[^<>]*>Today<\/span>/g) ?? [];
      expect(heads.length).toBe(1);
      expect(heads[0]).toBe(`<span tabindex="0" data-tip="${tip}">Today</span>`);
    } finally {
      hold("taji.accounts.positions", null);
    }
  }
});

test("spans whose data-tip carries facts not otherwise on screen take tabIndex=0", () => {
  const seeded: BookNode = {
    ...LIVE,
    accounts: LIVE.accounts.map((row, i) => (i === 0 ? { ...row, reason: "token expired" } : row)),
    positions: LIVE.positions.map((pos, i) => (i === 0 ? { ...pos, basis: null } : pos)),
  };
  const bySymbol = shown({ [bookPath("live")]: seeded });
  expect(bySymbol).toContain('<span class="ac-state" tabindex="0" data-tip="token expired">');
  expect(bySymbol).toContain('<span class="ac-leg" tabindex="0" data-tip="Schwab live ····0000">');
  expect(bySymbol).toContain('<span tabindex="0" data-tip="No one average: a leg has none, or the accounts hold opposite sides">—</span>');

  hold("taji.accounts.positions", "desk");
  const byDesk = (() => {
    try {
      return live();
    } finally {
      hold("taji.accounts.positions", null);
    }
  })();
  expect(byDesk).toContain('<span tabindex="0" data-tip="STP 98.50, held at venue">400 of 400</span>');
  expect(byDesk).toContain("<span>None</span>");
  expect(byDesk).not.toContain('data-tip="None"');
  expect(matrix()).toContain('<span class="ac-mhead" tabindex="0" data-tip="IBKR live ····000007 · quotes delayed">');
});
