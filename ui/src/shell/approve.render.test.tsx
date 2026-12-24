// The approval's deep link (`Approvals.tsx`): on the phone a page opened at `?approve=<id>` shows that approval's card in
// the sheet once `boot()` has dropped the query; its primary says the act and posts once, and none while the link is down; an act that was
// approved and then refused says it was not sent; an id no longer listed says so; at window width nothing opens.
import { answered, registerDom, until } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, setSystemTime, spyOn, test } from "bun:test";

const ID = "01a1d1b3-aa55-76d7-a9a4-0000000000a1";
registerDom(`http://localhost/app/?view=desk&approve=${ID}`);
// The card's clock, moved by hand.
let clock = 0;
spyOn(performance, "now").mockImplementation(() => clock);
let compact = true;
window.matchMedia = ((media: string) => ({ media, matches: compact && media.includes("max-width"), addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;
// happy-dom has no visual viewport, which the open sheet follows.
Object.defineProperty(globalThis, "visualViewport", { value: Object.assign(new EventTarget(), { height: 844, offsetTop: 0 }), configurable: true });

const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { default: Approvals } = await import("./Approvals");
const { LinkNow } = await import("@taji/kit/state/link");
const { boot } = await import("@taji/plugin/host");
const { readOpening } = await import("./asked");
readOpening();
await boot();

// The clock stands at a whole second: the row's age and minutes left are the test's to set.
const NOW = 1_800_000_000;
const LIVE = "acme_live_0000";
const ROW = {
  id: ID,
  route: "orders/equity/place",
  body: { account: LIVE, symbol: "AAPL", side: "buy", qty: "10" },
  account: LIVE,
  act: "AAPL · BUY · LIMIT 185.00 · 10 shares · DAY",
  summary: `AAPL · BUY · LIMIT 185.00 · 10 shares · DAY on ${LIVE}`,
  preview: null,
  state: "pending",
  parked_at: NOW - 2 * 60,
  expires_at: NOW + 58 * 60,
  missed: "Regular hours ended before this was approved; nothing was sent",
  editable: false,
  by: null,
  result: null,
  agent: { session: "s1", agent: "claude", name: "Claude Code" },
  client: null,
  item: null,
  why: "Approvals are on for this live account.",
  origin: [],
  pane: null,
  stakes: {
    verb: "Place order",
    sentence: "Buy 10 AAPL at 185.00 limit · $1,850.00 · 1.8% of buying power · no stop",
    side: "live",
    standing: false,
    notional: "1850.00",
    buying_power_pct: "1.80",
    stops: [],
    risk: null,
    fee: null,
    rationale: null,
    details: [],
  },
};
const LINK = { accounts: [{ id: LIVE, brokerage: "acme", alias: "Acme live", tail: "0000", live: true, approvals: true }], venues: {} };

let rows: unknown[] = [];
let posts: string[] = [];
/** The kernel's answer to a verb, sent when the test calls `land`. */
let answer = () => Response.json({ status: 200 });
let land = () => {};
let root: ReturnType<typeof createRoot> | null = null;
beforeEach(() => {
  setSystemTime(new Date(NOW * 1000));
  posts = [];
  compact = true;
  rows = [ROW];
  answer = () => Response.json({ status: 200 });
  queryClient.clear();
  document.body.innerHTML = "";
  globalThis.fetch = (async (input: RequestInfo | URL) => {
    const path = String(input);
    if (path === "/read/approvals") return Response.json(rows);
    if (path === "/read/link") return Response.json(LINK);
    if (path === "/read/ui") return Response.json({ stage: "live" });
    if (path === `/read/trading/${LIVE}/draft`) return Response.json(null);
    posts.push(path);
    return new Promise((done) => (land = () => done(answer())));
  }) as typeof fetch;
});
afterEach(async () => {
  await act(async () => root?.unmount());
  root = null;
  setSystemTime();
});

async function open(state: "on" | "off" = "on") {
  root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root!.render(
      <QueryClientProvider client={queryClient}>
        <LinkNow.Provider value={{ state, heard: "2:41 PM", stale: false }}>
          <Approvals />
        </LinkNow.Provider>
      </QueryClientProvider>,
    ),
  );
  await answered(queryClient);
  clock += 500;
}
const sheet = () => document.querySelector<HTMLDialogElement>('[data-eid="ph.sheet"]');
const press = (eid: string) => act(async () => sheet()!.querySelector<HTMLElement>(`[data-eid="${eid}"]`)!.click());

test("?approve=<id> opens that approval in the sheet, the query already gone", async () => {
  expect(location.search).toBe("");
  await open();
  expect(sheet()?.open).toBe(true);
  expect(sheet()!.querySelector('[data-eid="approvals.sheet"]')!.getAttribute("data-id")).toBe(ID);
  expect(sheet()!.textContent).toContain("Claude Code");
  expect(sheet()!.textContent).toContain("Approvals are on for this live account.");
  expect(sheet()!.querySelector('[data-eid="approvals.approve"]')!.textContent).toBe("Place order");
  expect(sheet()!.textContent).toContain("58 min left");
});

test("Approve posts once: a second tap while it waits posts nothing", async () => {
  await open();
  clock += 500;
  await press("approvals.approve");
  await press("approvals.approve");
  expect(posts).toEqual([`/verb/approvals/${ID}/approve`]);
  expect(sheet()!.querySelector('[data-eid="approvals.decline"]')!.hasAttribute("disabled")).toBe(true);
  await act(async () => land());
});

test("an editable order's sheet draws Edit in ticket between its primary and Decline, then Open in ticket once it ended; taken, the sheet closes", async () => {
  rows = [{ ...ROW, editable: true }];
  await open();
  const names = () => [...sheet()!.querySelectorAll(".ask-foot button")].map((one) => one.textContent);
  expect(names()).toEqual(["Place order", "Edit in ticket", "Decline"]);
  rows = [{ ...ROW, editable: true, state: "declined" }];
  await act(async () => void (await queryClient.invalidateQueries()));
  await answered(queryClient);
  expect(names()).toEqual(["Open in ticket", "Done"]);
  clock += 500;
  await press("approvals.edit");
  await act(async () => land());
  await until(() => !sheet()!.open);
  expect(posts[0]).toBe(`/verb/approvals/${ID}/edit`);
});

test("with the link down Approve is refused over the link's line, and a tap posts nothing", async () => {
  await open("off");
  const approve = sheet()!.querySelector<HTMLButtonElement>('[data-eid="approvals.approve"]')!;
  expect(approve.disabled).toBe(true);
  expect(document.getElementById(approve.getAttribute("aria-describedby")!)?.textContent).toBe(
    "Can't reach your device · last heard 2:41 PM. Orders at your broker keep working. Alerts and your agent need your device. Approvals are refused, not queued.",
  );
  clock += 500;
  await press("approvals.approve");
  expect(posts).toEqual([]);
});

test("an id read/approvals no longer lists says so, and Done closes the sheet", async () => {
  rows = [{ ...ROW, id: "01a1d1b3-aa55-76d7-a9a4-0000000000ff" }];
  await open();
  expect(sheet()!.querySelector('[data-eid="approvals.ended"]')!.textContent).toBe("This approval is no longer waiting.");
  await press("approvals.done");
  expect(sheet()!.open).toBe(false);
});

test("an approval that ended shows how and Done, no Approve", async () => {
  for (const [over, said] of [
    [{ state: "done" }, "Approved on your device"],
    [{ state: "expired", expires_at: NOW - 1 }, ROW.missed],
    [{ expires_at: NOW - 1 }, ROW.missed],
  ] as const) {
    rows = [{ ...ROW, ...over }];
    queryClient.clear();
    await open();
    expect(sheet()!.querySelector('[data-eid="approvals.ended"]')!.textContent).toBe(said);
    expect(sheet()!.querySelector('[data-eid="approvals.approve"]')).toBeNull();
    await act(async () => root?.unmount());
    document.body.innerHTML = "";
  }
});

test("an approved act Taji refuses ends the sheet not sent, its reason said once, no Approve", async () => {
  await open();
  clock += 500;
  await press("approvals.approve");
  const stale = { error: "stale_draft", reason: "the draft changed since it was read; nothing placed" };
  answer = () => Response.json(stale, { status: 409 });
  rows = [{ ...ROW, state: "done", result: { status: 409, body: stale } }];
  await act(async () => land());
  await act(async () => void (await queryClient.invalidateQueries()));
  await answered(queryClient);
  expect(sheet()!.querySelector('[data-eid="approvals.ended"]')!.textContent).toBe("Not sent: The draft changed since it was read; nothing placed");
  expect(sheet()!.textContent!.match(/the draft changed/gi)).toHaveLength(1);
  expect(sheet()!.querySelector('[data-eid="approvals.approve"]')).toBeNull();
});

test("at window width nothing opens", async () => {
  compact = false;
  await open();
  expect(sheet()).toBeNull();
});
