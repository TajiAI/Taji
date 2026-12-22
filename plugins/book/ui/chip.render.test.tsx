import { expect, test } from "bun:test";
import type { AccountRow, BookAccount, LinkNode } from "@taji/plugin";
import { registerDom, until } from "@taji/kit/test/dom";

registerDom();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { renderToStaticMarkup } = await import("react-dom/server");
const { Toolbar } = await import("@base-ui/react/toolbar");
const { fixture } = await import("@taji/plugin/test");
const { chooseBook } = await import("@taji/plugin/window");
const { AccountFace, AccountMark, AccountShort, fullName, short, stateWords } = await import("@taji/kit/book/AccountFace");
const { setProviders } = await import("@taji/kit/link/forms");
const { default: BookChip, spendWords } = await import("./BookChip");
const { default: SymbolScope } = await import("./SymbolScope");
const { TODAY_TIP } = await import("@taji/kit/book/rows");

setProviders([
  { id: "schwab", mark: { src: "schwab.svg", optical: null } },
  { id: "robinhood-agentic", mark: { src: "feather.svg", optical: 1.1 } },
]);

const book = fixture<{ accounts: (AccountRow & Pick<BookAccount, "buying_power" | "margin_used_pct">)[] }>("wire/trading-book.json");
const rows = book.accounts.map((row) => ({ ...row, record: row.brokerage, linked_at: "" })) as unknown as AccountRow[];
const SCHWAB = rows.find((row) => row.brokerage === "schwab")!;
const IBKR = rows.find((row) => row.brokerage === "ibkr")!;
const SIM = { id: "taji_sim", brokerage: "sim", live: false, alias: "Taji sim", tail: "", state: "bound", bound: true, approved: true, approvals: false, kind: "sim", reason: null, classes: ["equity"], record: "sim", linked_at: "", allocated_usd: "0" } as unknown as AccountRow;
const LINK = { vault: { state: "unlocked" }, accounts: rows, venues: {} } as unknown as LinkNode;
const PAPER_BOOK = {
  stage: "paper",
  since_utc: 0,
  accounts: [{ ...SIM, equity: "100000", day: { pnl: "50", realized: "0", unrealized: "50" }, buying_power: "100000", margin_used_pct: null, liveness: "live" }],
  positions: [],
  totals: { accounts: 1, positions: 0, equity: "100000", cash: "100000", day_pnl: "50", day_pct: "0.05", realized_today: "0", unrealized: "50", open_risk: null, capital_allocated_usd: "0", unstated: { equity: [], day_pnl: [], open_risk: [] } },
};

/** `node` over a kernel whose reads at the seeded paths answered; every other read pending. */
function shown(node: React.ReactNode, answers: Record<string, unknown>) {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  for (const [path, answer] of Object.entries({ link: LINK, ui: { stage: "live" }, ...answers })) client.setQueryData(["read", path], answer);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Toolbar.Root>{node}</Toolbar.Root>
    </QueryClientProvider>,
  );
}

test("an account wears the mark its brokerage's plugin declares, at its optical height; the sim Taji's mark; an unknown brokerage its initial, never another's", () => {
  const schwab = renderToStaticMarkup(<AccountMark brokerage="schwab" size={20} />);
  expect(schwab).toContain("<img");
  expect(schwab).toContain("height:20px");
  // The feather stands taller, `optical = 1.1`: 22 at 20, so 17.6 at 16.
  expect(renderToStaticMarkup(<AccountMark brokerage="robinhood-agentic" />)).toContain("height:17.6px");
  expect(renderToStaticMarkup(<AccountMark brokerage="sim" />)).toContain('class="tb-mark"');
  const unknown = renderToStaticMarkup(<AccountMark brokerage="acme" />);
  expect(unknown).not.toContain("<img");
  expect(unknown).toContain(">A<");
  // The kernel's alias already names the tail: it is not said twice.
  const face = renderToStaticMarkup(<AccountFace row={{ brokerage: "ibkr", alias: "IBKR live ····999000010", tail: "999000010" }} />);
  expect(face.match(/999000010/g)?.length).toBe(1);
  expect(renderToStaticMarkup(<AccountFace row={{ brokerage: "alpaca", alias: "Paper", tail: "0000107" }} />)).toContain("····0000107");
});

test("a row can still spend its buying power, a futures row its margin used; its state is the user's word", () => {
  const [ibkr, , , tradovate] = book.accounts;
  expect(spendWords(ibkr!)).toBe("$200,000.00");
  expect(spendWords(tradovate!)).toBe("margin 10%");
  expect(stateWords(ibkr! as never).word).toBe("Linked · delayed");
  expect(stateWords({ state: "connecting", liveness: null }).word).toBe("Connecting…");
  expect(stateWords({ state: "bound", liveness: "live" }).word).toBe("Linked");
});

test("the face leads with the stage tag: Paper on paper, Live with its lamp and data-stage='live' on live", () => {
  const paper = shown(<BookChip link={{ ...LINK, accounts: [SIM] }} refused={null} onView={() => {}} />, { ui: { stage: "paper" }, "trading/book?stage=paper": PAPER_BOOK });
  expect(paper).toContain('data-eid="toolbar.book.stage" data-stage="paper">Paper<');
  expect(paper).not.toContain("bk-lamp");

  const live = shown(<BookChip link={LINK} refused={null} onView={() => {}} />, { "trading/book?stage=live": book });
  expect(live).toContain('data-eid="toolbar.book.stage" data-stage="live"><span class="bk-lamp"');
  expect(live).toContain("Live</span>");
});

test("the chip is named Paper book, then the words it shows, each apart (WCAG 2.5.3)", () => {
  const host = document.createElement("div");
  host.innerHTML = shown(<BookChip link={{ ...LINK, accounts: [SIM] }} refused={null} onView={() => {}} />, { ui: { stage: "paper" }, "trading/book?stage=paper": PAPER_BOOK });
  document.body.appendChild(host);
  const chip = host.querySelector<HTMLElement>('[data-eid="toolbar.book"]')!;
  const name = chip.getAttribute("aria-labelledby")!.split(" ").map((id) => document.getElementById(id)!.textContent);
  const words = [...chip.children].filter((one) => !(one as HTMLElement).hidden).map((one) => one.textContent).join("");
  expect(name).toEqual(["Paper book", words]);
  // Its figures are words apart, so the name says "today", not "todayrisk".
  expect(words).toBe("Paper Taji $100,000 +$50 today");
  host.remove();
});

test("the chip's glance is the kernel's totals: the count, the equity to the dollar, today, the open risk; nothing before the book answers", () => {
  const chip = shown(<BookChip link={LINK} refused={null} onView={() => {}} />, { "trading/book?stage=live": book });
  expect(chip).toContain('data-eid="toolbar.book"');
  expect(chip).toContain("4 accounts");
  expect(chip).toContain("$260,000");
  expect(chip).toContain("+$982 today");
  expect(chip).toContain("risk $1,194");
  const pending = shown(<BookChip link={LINK} refused={null} onView={() => {}} />, {});
  expect(pending).toContain("4 accounts");
  expect(pending).not.toContain("$");
});

test("the chip's Today figure carries the tip, reachable by keyboard", () => {
  const chip = shown(<BookChip link={LINK} refused={null} onView={() => {}} />, { "trading/book?stage=live": book });
  expect(chip).toContain(`tabindex="0" data-tip="${TODAY_TIP.replaceAll("'", "&#x27;")}">`);
});

test("with no bound row on the stage the chip still renders its menu trigger with the stage tag and waiting words, and a refused link says so", () => {
  const none = { ...LINK, accounts: [] } as LinkNode;
  const liveNone = shown(<BookChip link={none} refused={null} onView={() => {}} />, {});
  expect(liveNone).toMatch(/<button[^>]*data-eid="toolbar\.book"/);
  expect(liveNone).toContain('data-stage="live"');
  expect(liveNone).toContain("No live account · link one");
  const locked = { ...LINK, accounts: rows.map((row) => ({ ...row, state: "locked", bound: false })) } as LinkNode;
  const liveLocked = shown(<BookChip link={locked} refused={null} onView={() => {}} />, {});
  expect(liveLocked).toMatch(/<button[^>]*data-eid="toolbar\.book"/);
  expect(liveLocked).toContain("Vault locked · unlock");
  expect(shown(<BookChip link={undefined} refused={new Error("io")} onView={() => {}} />, {})).toContain('data-eid="toolbar.book.refused"');
});

test("the live working count shows on Paper when live rows hold cancelable working orders, and never on Live", () => {
  const working = {
    rows: [
      { intent_id: "o1", line_state: "WORKING", state: "Acked", resting_qty: "10", intent: { kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Buy", qty: "10", entry: "Market", tif: "Day" } } } },
    ],
    rows_total: 1,
  };
  const both = { ...LINK, accounts: [SIM, SCHWAB] } as LinkNode;
  const onPaper = shown(<BookChip link={both} refused={null} onView={() => {}} />, {
    ui: { stage: "paper" },
    [`trading/${SCHWAB.id}/orders?working=1`]: working,
  });
  expect(onPaper).toContain('data-eid="toolbar.book.live"');
  expect(onPaper).toContain("1 live");

  const onLive = shown(<BookChip link={both} refused={null} onView={() => {}} />, {
    ui: { stage: "live" },
    [`trading/${SCHWAB.id}/orders?working=1`]: working,
  });
  expect(onLive).not.toContain('data-eid="toolbar.book.live"');
});

test("each rise of the live count replays its rim on a new element, never waiting on an animationend that reduced motion withholds", async () => {
  const order = (id: string) => ({ intent_id: id, line_state: "WORKING", state: "Acked", resting_qty: "1", intent: { kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Buy", qty: "1", entry: "Market", tif: "Day" } } } });
  const path = `trading/${SCHWAB.id}/orders?working=1`;
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  for (const [key, seeded] of Object.entries({ link: LINK, ui: { stage: "paper" }, [path]: { rows: [order("o1")], rows_total: 1 } })) client.setQueryData(["read", key], seeded);
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const both = { ...LINK, accounts: [SIM, SCHWAB] } as LinkNode;
  await act(async () => root.render(<QueryClientProvider client={client}><Toolbar.Root><BookChip link={both} refused={null} onView={() => {}} /></Toolbar.Root></QueryClientProvider>));
  const count = () => host.querySelector('[data-eid="toolbar.book.live"]')!;
  // The query's observers hear a write on a timer: wait for the count it draws.
  const answer = async (n: number) => {
    await act(async () => client.setQueryData(["read", path], { rows: ["o1", "o2", "o3"].slice(0, n).map(order), rows_total: n }));
    await until(() => count().textContent === `${n} live`);
  };
  const first = count();
  expect(first.className).toBe("bk-live");
  await answer(2);
  const second = count();
  expect(second.className).toBe("bk-live flash");
  expect(second).not.toBe(first);
  await answer(3);
  expect(count()).not.toBe(second);
  expect(count().textContent).toBe("3 live");
  await act(async () => root.unmount());
  host.remove();
});

test("the symbol scope's line is the kernel's merged row: net, blended, the stop's share; not held, nothing working or filled, its one line alone", () => {
  const amd = shown(<SymbolScope stage="live" item="equity:AMD" symbol="AMD" link={LINK} book={book as never} refused={null} zone="America/New_York" onAsk={() => {}} />, {});
  for (const words of ["+600", "100.00", "400 of 600", "Flatten AMD…", "Held, by account", "Working", "Today&#x27;s fills"]) expect([words, amd.includes(words)]).toEqual([words, true]);
  const tsla = shown(<SymbolScope stage="live" item="equity:TSLA" symbol="TSLA" link={LINK} book={book as never} refused={null} zone="America/New_York" onAsk={() => {}} />, {});
  expect(tsla).toContain("No TSLA position yet.");
  expect(tsla).not.toContain("Held, by account");
  expect(tsla).not.toContain("Flatten");
});

test("the symbol scope's columns are the book's lists, each row naming its account", () => {
  const fills = [{ account: "ibkr_live_999000010", id: "x", execution_id: "i-amd-1", item: "equity:AMD", instrument: { Equity: { symbol: "AMD" } }, side: "Buy", qty: "200", price: "101.00", at: 1793893320, realized: null, owner: "human" }];
  const html = shown(<SymbolScope stage="live" item="equity:AMD" symbol="AMD" link={LINK} book={book as never} refused={null} zone="America/New_York" onAsk={() => {}} />, {
    "trading/book/fills?stage=live&item=equity%3AAMD": fills,
  });
  expect(html).toContain("200 @ 101.00");
  expect(html).toContain('data-account="ibkr_live_999000010"');
  expect(html).toContain("10:42");
});

test("a short face is the mark and the name less its stage word and tail, the full name and tail on its tip", () => {
  expect(short({ brokerage: "ibkr", alias: "IBKR live ····999000010", tail: "999000010" })).toEqual({ name: "IBKR", tail: "····999000010" });
  expect(short({ brokerage: "alpaca", alias: "Paper", tail: "0000107" })).toEqual({ name: "Paper", tail: "····0000107" });
  expect(fullName({ brokerage: "alpaca", alias: "Paper", tail: "0000107" })).toBe("Paper ····0000107");
  const face = renderToStaticMarkup(<AccountShort row={{ brokerage: "schwab", alias: "Schwab live ····999000011", tail: "999000011" }} />);
  expect(face).toContain('data-tip="Schwab live ····999000011"');
  expect(face).toContain('<span class="acct-nm">Schwab</span>');
  expect(face).not.toContain(">Schwab live");
});

test("with one account the chip's face is its short name, the full name on the tip under it, never the whole name across the toolbar", () => {
  const one = { ...LINK, accounts: rows.filter((row) => row.id === SCHWAB.id) } as LinkNode;
  const only = { ...book, accounts: book.accounts.filter((row) => row.id === SCHWAB.id) };
  const chip = shown(<BookChip link={one} refused={null} onView={() => {}} />, { "trading/book?stage=live": only });
  const face = chip.match(/<span class="acct" data-eid="toolbar\.book\.account"[^>]*>.*?<\/span><\/span>/)?.[0] ?? "";
  expect(face).toContain(`data-tip="Schwab live ····${SCHWAB.tail}"`);
  expect(face).toContain('data-tip-side="bottom"');
  expect(face).toContain(">Schwab<");
  expect(chip).not.toContain(`Schwab live ····${SCHWAB.tail}<`);
});

test("a halted account's row says Trading halted in place of its state, the reason and what lifts it on its tip", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  const events = { seq: 1, rows: [{ seq: 1, kind: "trading_halted", account: { id: SIM.id }, words: "the disk is full" }] };
  for (const [path, node] of Object.entries({ link: LINK, ui: { stage: "paper" }, "trading/book?stage=paper": PAPER_BOOK, [`trading/${SIM.id}/account`]: { halt: true }, events })) client.setQueryData(["read", path], node);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () => root.render(<QueryClientProvider client={client}><Toolbar.Root><BookChip link={{ ...LINK, accounts: [SIM] }} refused={null} onView={() => {}} /></Toolbar.Root></QueryClientProvider>));
  await act(async () => host.querySelector<HTMLElement>('[data-eid="toolbar.book"]')!.click());
  const row = document.querySelector(`[data-eid="toolbar.book.popup"] [data-account="${SIM.id}"]`)!;
  const state = row.querySelector('[data-eid="toolbar.book.halted"]')!;
  expect(state.textContent).toBe("Trading halted");
  expect(state.getAttribute("data-tip")).toBe("Trading is halted: the disk is full. Restart Taji to trade again.");
  expect(row.textContent).not.toContain("Linked");
  await act(async () => root.unmount());
  host.remove();
});

test("the symbol scope's columns name each account short, the full name on its tip", () => {
  const html = shown(<SymbolScope stage="live" item="equity:AMD" symbol="AMD" link={LINK} book={book as never} refused={null} zone="America/New_York" onAsk={() => {}} />, {});
  const held = html.split('data-eid="trading.symbol.held"')[1]?.split("</section>")[0] ?? "";
  expect(held).toContain(`data-tip="IBKR live ····${IBKR.tail}"`);
  expect(held).toContain('<span class="acct-nm">IBKR</span>');
  expect(held).not.toContain(">IBKR live");
});

test("the chip is a pure read of the book: its face names no destination, routed or not; the pick stays in its menu", () => {
  const face = () => shown(<BookChip link={LINK} refused={null} onView={() => {}} />, { "trading/book?stage=live": book });
  try {
    for (const pick of ["all", SCHWAB.id]) {
      chooseBook(pick, "live");
      const chip = face();
      expect(chip).not.toContain("toolbar.book.to");
      expect(chip).not.toContain("Orders go to");
      expect(chip).toContain("4 accounts");
    }
  } finally {
    chooseBook(null, "live");
  }
});

async function openChip(link: LinkNode, answers: Record<string, unknown>, onView = (_v: unknown) => {}) {
  document.body.innerHTML = "";
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  for (const [path, answer] of Object.entries({ link, ui: { stage: "live" }, ...answers })) client.setQueryData(["read", path], answer);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <Toolbar.Root>
          <BookChip link={link} refused={null} onView={onView as never} />
        </Toolbar.Root>
      </QueryClientProvider>,
    ),
  );
  await act(async () => host.querySelector<HTMLButtonElement>('[data-eid="toolbar.book"]')!.click());
  const pop = document.body.querySelector<HTMLElement>('[data-eid="toolbar.book.popup"]')!;
  return { pop, cleanup: () => act(async () => root.unmount()) };
}

test("the popover lists Paper then Live under Accounts with each stage's own Total and Intelligent routing, and only the current stage checks a row", async () => {
  const both = { ...LINK, accounts: [SIM, ...rows] } as LinkNode;
  chooseBook(SCHWAB.id, "live");
  const { pop, cleanup } = await openChip(both, { "trading/book?stage=paper": PAPER_BOOK, "trading/book?stage=live": book });
  try {
    expect(pop.querySelector(".bk-title")?.textContent).toBe("Accounts");
    expect(pop.querySelector('[data-eid="toolbar.book.accounts"]')?.textContent).toBe("Open Accounts ›");
    expect(pop.querySelectorAll(".bk-cols").length).toBe(1);

    const groups = [...pop.querySelectorAll<HTMLElement>(".bk-group")];
    expect(groups.map((g) => g.getAttribute("data-stage"))).toEqual(["paper", "live"]);
    expect(groups[0]!.querySelector(".bk-group-head")?.textContent).toBe("Paper");
    expect(groups[1]!.querySelector(".bk-group-head")?.textContent).toBe("Live");
    expect(groups[1]!.querySelector(".bk-group-head .bk-lamp")).not.toBeNull();

    const totals = [...pop.querySelectorAll<HTMLElement>('[data-eid="toolbar.book.total"]')];
    expect(totals.map((t) => [t.getAttribute("data-stage"), t.textContent?.includes("$100,000.00"), t.textContent?.includes("$260,000.00")])).toEqual([
      ["paper", true, false],
      ["live", false, true],
    ]);

    expect(groups[0]!.querySelector('[data-eid="toolbar.book.routing"]')).toBeNull();
    expect(groups[1]!.querySelector('[data-eid="toolbar.book.routing"]')).not.toBeNull();
    expect(groups[0]!.querySelectorAll('[aria-checked="true"]').length).toBe(0);
    expect(groups[1]!.querySelector(`[data-account="${SCHWAB.id}"]`)?.getAttribute("aria-checked")).toBe("true");
  } finally {
    await cleanup();
    chooseBook(null, "live");
  }
});

test("the popover's menu owns only menu parts: a focusable figure sits inside a menu item, never bare in the menu or a group (axe aria-required-children)", async () => {
  const both = { ...LINK, accounts: [SIM, ...rows] } as LinkNode;
  const { pop, cleanup } = await openChip(both, { "trading/book?stage=paper": PAPER_BOOK, "trading/book?stage=live": book });
  try {
    expect(pop.getAttribute("role")).toBe("menu");
    const bare = [...pop.querySelectorAll<HTMLElement>("[tabindex]:not([data-base-ui-focus-guard])")].filter((el) => !el.closest('[role^="menuitem"]') && el !== pop);
    expect(bare.map((el) => el.className)).toEqual([]);
    expect(pop.querySelector('[data-eid="toolbar.book.total"]')?.getAttribute("role")).toBe("menuitem");
  } finally {
    await cleanup();
  }
});

test("with no live row at all the Live group offers Link a live account ›, and a locked stage offers Unlock the vault", async () => {
  const viewed: string[] = [];
  const paperOnly = { ...LINK, accounts: [SIM] } as LinkNode;
  const { pop, cleanup } = await openChip(paperOnly, { ui: { stage: "paper" }, "trading/book?stage=paper": PAPER_BOOK }, (v) => viewed.push(String(v)));
  try {
    const linkItem = pop.querySelector<HTMLElement>('[data-eid="toolbar.book.link"]')!;
    expect(linkItem.textContent).toBe("Link a live account ›");
    await act(async () => linkItem.click());
    expect(viewed).toEqual(["connections"]);
  } finally {
    await cleanup();
  }

  const lockedLive = { ...LINK, accounts: [SIM, { ...SCHWAB, state: "locked", bound: false }] } as LinkNode;
  const locked = await openChip(lockedLive, { ui: { stage: "live" }, "trading/book?stage=paper": PAPER_BOOK });
  try {
    const unlock = locked.pop.querySelector<HTMLElement>('[data-eid="toolbar.book.unlock.live"]')!;
    expect(unlock.textContent).toBe("Unlock the vault");
  } finally {
    await locked.cleanup();
  }
});
