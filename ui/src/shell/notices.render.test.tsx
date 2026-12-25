// The toast stack in a DOM over a fake kernel whose `read/events` answers a baseline, then the rows a `changed events`
// frame brings: an agent's act toasts its mark, name and words with Undo while no later undo frame is heard.
import { answered, quiet, registerDom, until } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, jest, setSystemTime, spyOn, test } from "bun:test";

registerDom("http://localhost/app/");
// The card's clock, moved by hand.
let clock = 0;
spyOn(performance, "now").mockImplementation(() => clock);
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { placeDraft, queryClient, sayNote } = await import("@taji/plugin/window");
const { bindShell } = await import("@taji/plugin/host");
const { say, sayRefused } = await import("@taji/plugin");
const { heard } = await import("@taji/plugin/test");
const { default: Notices } = await import("./Notices");
const { default: Approvals } = await import("./Approvals");
const { show } = await import("../agent/takeaway/working");

const CLAUDE = { session: "s1", agent: "claude", name: "Claude Code" };
const acted = (seq: number, title: string, agent: unknown, undo: unknown) => ({
  seq,
  at_utc: 1_800_000_000,
  kind: "acted",
  title,
  words: null,
  account: null,
  side: null,
  qty: null,
  price: null,
  stop: null,
  was: null,
  instrument: null,
  source: null,
  who: "agent",
  approval: null,
  agent,
  node: null,
  undo,
});

/** An approval of an agent's order on `paper` (`read/approvals`), waiting until `state` says how it ended. */
const NOW = 1_800_000_000;
const EXPIRED = "Regular hours ended before this was approved; nothing was sent";
const parked = (id: string, over: object = {}) => ({
  id,
  route: "trading/paper/draft/place",
  body: {},
  account: "paper",
  act: id,
  summary: id,
  preview: null,
  state: "pending",
  parked_at: NOW - 120,
  expires_at: NOW + 3600,
  missed: EXPIRED,
  editable: true,
  by: null,
  result: null,
  agent: null,
  client: null,
  pane: null,
  item: "equity:AAPL",
  stakes: { verb: "Place order", sentence: `Buy 10 AAPL · ${id}`, side: "paper", standing: false, notional: null, buying_power_pct: null, stops: [], risk: null, fee: null, rationale: null, details: [] },
  why: "",
  origin: [],
  ...over,
});
let approvals: unknown[] = [];
/** The draft `paper`'s ticket holds. */
let draft: unknown = null;

let rows: unknown[] = [];
let baselineDown = false;
let baselineRows: unknown[] = [];
let remote: unknown = null;
let plugins: unknown = null;
let exits: unknown = null;
/** What the kernel holds of each question's changes, the row an `agent/undo` leaves and answers, and its refusal of one. */
let requests: unknown[] = [];
let undone: unknown = null;
let undoRefused: unknown = null;
let undoBodies: unknown[] = [];
/** Each bound account's `halt_reason`, by id. */
let halts: Record<string, string | null> = {};
/** The kernel's answer to a `draft/place`. */
let placed: () => Response | Promise<Response> = () => Response.json({}, { status: 202 });
let posts: string[] = [];
/** The kernel's answer to `remote/sign_out`; one that throws is a dropped request. */
let signOut: () => Response | Promise<Response> = () => Response.json({});
let root: ReturnType<typeof createRoot> | null = null;
beforeEach(() => {
  setSystemTime(new Date(NOW * 1000));
  posts = [];
  approvals = [];
  draft = null;
  baselineDown = false;
  baselineRows = [];
  plugins = null;
  exits = null;
  requests = [];
  undone = null;
  undoRefused = null;
  undoBodies = [];
  signOut = () => Response.json({});
  halts = {};
  queryClient.clear();
  document.body.innerHTML = "";
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const path = String(input);
    if (path === "/read/events" && baselineDown) return new Response("down", { status: 503 });
    if (path === "/read/events") return Response.json({ seq: 1 + rows.length, rows: baselineRows });
    if (path.startsWith("/read/events?after=")) return Response.json({ seq: 1 + rows.length, rows });
    if (path === "/read/approvals") return Response.json(approvals);
    if (path === "/read/trading/paper/draft") return Response.json(draft);
    if (path === "/read/ui") return Response.json({ stage: "paper" });
    if (path === "/read/remote") return Response.json(remote);
    if (path === "/read/plugins") return Response.json(plugins);
    if (path === "/read/trading/exits") return Response.json(exits);
    if (path === "/read/agent/requests") return Response.json({ rows: requests });
    if (path === "/read/link") return Response.json({ accounts: Object.keys(halts).map((id) => ({ id, alias: id, brokerage: "schwab", bound: true })) });
    const account = /^\/read\/trading\/([^/]+)\/account$/.exec(path)?.[1];
    if (account) return Response.json({ halt: halts[account] !== null, halt_reason: halts[account] });
    if (path.startsWith("/read/")) return Response.json(null);
    posts.push(path);
    if (path.endsWith("/draft/place")) return placed();
    if (path === "/verb/agent/undo") undoBodies.push(JSON.parse(String(init?.body)));
    if (path === "/verb/agent/undo" && undoRefused) return Response.json(undoRefused, { status: 404 });
    if (path === "/verb/agent/undo") return Response.json((requests = [undone])[0]);
    if (path === "/verb/remote/sign_out") return signOut();
    return Response.json({ node: "desk/d1/chart", act: "add annotation" });
  }) as typeof fetch;
});
afterEach(async () => {
  await act(async () => root?.unmount());
  root = null;
  setSystemTime();
});

const settle = () => answered(queryClient);

/** The stack mounted past its baseline read, then `frame` heard (a `changed events` by default) with `rows` to read. */
async function toasted(fresh: unknown[], frame: () => void = () => heard("changed", { type: "changed", paths: [{ path: "events" }] })) {
  root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root!.render(<QueryClientProvider client={queryClient}><Notices><Approvals /></Notices></QueryClientProvider>));
  await settle();
  rows = fresh;
  baselineRows = fresh;
  baselineDown = false;
  await act(async () => frame());
  await settle();
  return [...document.querySelectorAll(".toast")];
}

const undoOf = (toast: Element) => [...toast.querySelectorAll("button")].find((one) => one.textContent === "Undo");

test("an agent's act toasts its mark, its name and the act, and Undo posts the desk's chart undo", async () => {
  const [toast, ...more] = await toasted([acted(2, "add annotation", CLAUDE, { desk: "d1", seq: 20 })]);
  expect(more).toHaveLength(0);
  expect(toast!.querySelector(".nt-head")!.textContent).toBe("Claude Code");
  expect(toast!.querySelector("img.nt-mark")).not.toBeNull();
  expect(toast!.querySelector(".nt-line")!.textContent).toBe("Add annotation");
  await act(async () => undoOf(toast!)!.click());
  await until(() => posts.length > 0);
  expect(posts).toEqual(["/verb/desk/d1/chart/undo"]);
});

test("what a pane says is a notice of its own, whatever has focus: a line plain, a refusal marked, the newest alone and on top", async () => {
  // As `Shell` binds it.
  const unbind = bindShell({ say: sayNote });
  await toasted([acted(2, "add annotation", CLAUDE, { desk: "d1", seq: 20 })]);
  const notes = () => [...document.querySelectorAll('.toast:not([data-ending-style]) .nt-head:is([data-kind="note"],[data-kind="refused"])')].map((one) => [one.textContent, one.getAttribute("data-kind")]);
  await act(async () => say("AAPL is in your ticket, not sent"));
  expect(notes()).toEqual([["AAPL is in your ticket, not sent", "note"]]);
  await act(async () => sayRefused({ error: "no_room", reason: "a pane there would be too small to use" }));
  expect(notes()).toEqual([["A pane there would be too small to use", "refused"]]);
  expect(document.querySelector(".toast .nt-head")!.textContent).toBe("A pane there would be too small to use");
  unbind();
});

test("a file boot could not read is said as not resumed, no exit's failure", async () => {
  exits = { rows: [], notices: ["the plan in plan.json was not resumed (expected value at line 1 column 1); kept as plan.json.unread-1"] };
  const [toast, ...more] = await toasted([]);
  expect(more).toHaveLength(0);
  expect(toast!.textContent).toContain("Not resumed");
  expect(toast!.textContent).not.toContain("Exit failed");
});

test("while the agent's working card is on screen, which says each act, its acts wait and toast, folded, once it goes", async () => {
  const gone = show();
  const shown = await toasted([acted(2, "add annotation", CLAUDE, { desk: "d1", seq: 20 }), acted(3, "add annotation", CLAUDE, { desk: "d1", seq: 21 })]);
  expect(shown).toHaveLength(0);
  await act(async () => gone());
  const [toast, ...more] = [...document.querySelectorAll(".toast")];
  expect(more).toHaveLength(0);
  expect(toast!.querySelector(".nt-line")!.textContent).toBe("Add annotation ×2");
});

test("a toast of acts told after one working card goes leaves when the next card comes, and its acts toast, folded, with that card's", async () => {
  const first = show();
  await toasted([acted(2, "add annotation", CLAUDE, { desk: "d1", seq: 20 })]);
  await act(async () => first());
  expect(document.querySelectorAll(".toast")).toHaveLength(1);
  let second!: () => void;
  await act(async () => void (second = show()));
  await quiet(() => String(document.querySelectorAll(".toast").length));
  expect(document.querySelectorAll(".toast")).toHaveLength(0);
  rows = [acted(3, "add annotation", CLAUDE, { desk: "d1", seq: 21 })];
  await act(async () => heard("changed", { type: "changed", paths: [{ path: "events" }] }));
  await settle();
  expect(document.querySelectorAll(".toast")).toHaveLength(0);
  await act(async () => second());
  const [toast, ...more] = [...document.querySelectorAll(".toast")];
  expect(more).toHaveLength(0);
  expect(toast!.querySelector(".nt-line")!.textContent).toBe("Add annotation ×2");
});

test("Undo stands through the act's own undo frame and leaves at a later one on its desk", async () => {
  const [toast] = await toasted([acted(2, "add annotation", CLAUDE, { desk: "d1", seq: 20 })]);
  await act(async () => heard("changed", { type: "changed", seq: 20, paths: [{ path: "desk/d1/undo" }] }));
  await act(async () => heard("changed", { type: "changed", seq: 30, paths: [{ path: "desk/d2/undo" }] }));
  expect(undoOf(toast!)).toBeDefined();
  await act(async () => heard("changed", { type: "changed", seq: 21, paths: [{ path: "desk/d1/undo" }] }));
  expect(undoOf(toast!)).toBeUndefined();
});

test("the same act again folds into its toast as ×N; a door with no chat reads Your agent and offers no Undo", async () => {
  const toasts = await toasted([acted(2, "add alert", null, null), acted(3, "add alert", null, null), acted(4, "add alert", null, null)]);
  expect(toasts).toHaveLength(1);
  expect(toasts[0]!.querySelector(".nt-head")!.textContent).toBe("Your agent");
  expect(toasts[0]!.querySelector("img.nt-mark")).toBeNull();
  expect(toasts[0]!.querySelector(".nt-line")!.textContent).toBe("Add alert ×3");
  expect(undoOf(toasts[0]!)).toBeUndefined();
});

const part = (text: string, state = "ours") => ({ text, state, desk: "d1" });
const REQUEST = { id: "r1", session: "s1", undo: 3, redo: 0, changed: [part("Level at 151.00"), part("Level at 138.50"), part("Chart to 5m")], stays: [{ text: "Alert at 142.30" }] };
const asked = (seq: number, title: string, request = "r1") => ({ ...acted(seq, title, CLAUDE, { desk: "d1", seq: seq + 20 }), request });
const undoButton = (toast: Element) => toast.querySelector<HTMLButtonElement>('[data-eid="notice.undo"]');

test("a write that changed expected answers toasts alone, a line a sentence, though its question's acts and a second write of the tool toast too, and sets no time to leave", async () => {
  const told = "two-prints (the trader said so): `short_interest` at 2026-01-30 was 1500, now 3000\nflat (worked by hand): case was dropped";
  const again = "two-prints (the trader said so): `short_interest` at 2026-01-30 was 3000, now 1500";
  const write = (seq: number, words: string) => ({ ...acted(seq, "mean write", CLAUDE, null), request: "r1", words });
  // The delays asked of the page's clock: a toast's own lifetime among them.
  const later = globalThis.setTimeout;
  const waits: unknown[] = [];
  globalThis.setTimeout = ((run: () => void, ms?: number) => (waits.push(ms), later(run, ms))) as typeof setTimeout;
  const shown = await toasted([write(2, told), write(3, again), { ...acted(4, "add alert", CLAUDE, null), request: "r1" }]).finally(() => (globalThis.setTimeout = later));
  expect(waits.filter((ms) => ms === 6000)).toHaveLength(1);
  expect(shown.map((one) => [one.querySelector(".nt-line")!.textContent, ...[...one.querySelectorAll(".nt-words")].map((line) => line.textContent)].filter(Boolean))).toEqual([
    ["Add alert"],
    ["Mean write · expected answers changed", again],
    ["Mean write · expected answers changed", ...told.split("\n")],
  ]);
  expect(shown.map((one) => one.querySelector(".nt-head")!.textContent)).toEqual(Array(3).fill("Claude Code"));
});

test("one question's acts are one toast of what they changed, its Undo with the count the kernel holds now", async () => {
  requests = [REQUEST, { ...REQUEST, id: "r2", undo: 1, changed: [part("Chart to 1h")], stays: [] }];
  const toasts = await toasted([asked(2, "add annotation"), asked(3, "add annotation"), asked(4, "add alert"), asked(5, "set timeframe", "r2")]);
  const said = () => [...document.querySelectorAll(".toast")].map((toast) => [toast.querySelector(".nt-head")!.textContent, toast.querySelector(".nt-line")!.textContent, undoButton(toast)?.textContent]);
  expect(toasts).toHaveLength(2);
  expect(said()).toContainEqual(["Claude Code", "Changed 4 things", "Undo 3"]);
  expect(said()).toContainEqual(["Claude Code", "Changed 1 thing", "Undo 1"]);
  requests = [{ ...REQUEST, undo: 2, changed: [{ ...part("Level at 151.00", "stays"), why: "changed", now: "151.60" }, ...REQUEST.changed.slice(1)] }, requests[1]];
  await act(async () => heard("changed", { type: "changed", paths: [{ path: "agent/requests" }] }));
  await settle();
  expect(said()).toContainEqual(["Claude Code", "Changed 4 things", "Undo 2"]);
});

test("a question's later act stands its own six seconds, Undo with it, in the toast its earlier act began", async () => {
  requests = [{ ...REQUEST, undo: 1, changed: [part("Level at 151.00")], stays: [] }];
  await toasted([]);
  jest.useFakeTimers();
  try {
    /** `row` acted, its frame heard and what it reads landed, in 30 ms. */
    const did = async (row: unknown) => {
      rows = [row];
      await act(async () => heard("changed", { type: "changed", paths: [{ path: "events" }, { path: "agent/requests" }] }));
      for (let n = 0; n < 30; n++) await act(async () => void jest.advanceTimersByTime(1));
    };
    const lines = () => [...document.querySelectorAll(".toast:not([data-ending-style])")].map((toast) => [toast.querySelector(".nt-line")!.textContent, undoButton(toast)?.textContent]);
    await did(asked(2, "add annotation"));
    expect(lines()).toEqual([["Changed 1 thing", "Undo 1"]]);
    await act(async () => void jest.advanceTimersByTime(5800));
    requests = [{ ...REQUEST, undo: 2, changed: [part("Level at 151.00"), part("Chart to 5m")], stays: [] }];
    await did(asked(3, "set timeframe"));
    expect(lines()).toEqual([["Changed 2 things", "Undo 2"]]);
    await act(async () => void jest.advanceTimersByTime(1000));
    expect(lines()).toEqual([["Changed 2 things", "Undo 2"]]);
  } finally {
    jest.useRealTimers();
  }
});

test("the toast's Undo posts its request, not the desk's chart undo, and the toast leaves", async () => {
  requests = [REQUEST];
  undone = { ...REQUEST, undo: 0, redo: 3, changed: REQUEST.changed.map((one) => ({ ...one, state: "back" })) };
  const [toast] = await toasted([asked(2, "add annotation")]);
  await act(async () => undoButton(toast!)!.click());
  await until(() => posts.length > 0);
  await quiet(() => String(document.querySelectorAll(".toast").length));
  expect(posts).toEqual(["/verb/agent/undo"]);
  expect(undoBodies).toEqual([{ request: "r1" }]);
  expect(document.querySelectorAll(".toast")).toHaveLength(0);
});

test("an Undo that leaves a change on another desk keeps its toast, with what is left and where", async () => {
  requests = [REQUEST];
  undone = { ...REQUEST, undo: 1, redo: 2, changed: [part("Level at 151.00", "back"), part("Level at 138.50", "back"), { ...part("Chart to 5m"), desk: "d2" }] };
  const [toast] = await toasted([asked(2, "add annotation")]);
  await act(async () => undoButton(toast!)!.click());
  await until(() => posts.length > 0);
  await quiet(() => String(document.querySelectorAll(".toast").length));
  expect(document.querySelectorAll(".toast")).toHaveLength(1);
  expect(toast!.querySelector(".nt-line")!.textContent).toBe("Took back 2");
  expect(toast!.querySelector('[data-eid="notice.said"]')!.textContent).toBe("The rest is on another desk or layout.");
  expect(undoButton(toast!)!.textContent).toBe("Undo 1");
});

test("a refused Undo keeps its toast and says the kernel's words on it", async () => {
  requests = [REQUEST];
  undoRefused = { error: "not_found", reason: "Taji no longer holds that request." };
  const [toast] = await toasted([asked(2, "add annotation")]);
  await act(async () => undoButton(toast!)!.click());
  await until(() => toast!.querySelector('[data-eid="notice.said"]')!.textContent !== "");
  expect(toast!.querySelector('[data-eid="notice.said"]')!.textContent).toBe("Taji no longer holds that request.");
  expect(undoButton(toast!)!.textContent).toBe("Undo 3");
});

test("a request the kernel holds nothing of toasts its act, with no Undo", async () => {
  const [toast] = await toasted([asked(2, "focus pane")]);
  expect(toast!.querySelector(".nt-line")!.textContent).toBe("Focus pane");
  expect(undoButton(toast!)).toBeNull();
});

const SAFARI = "Mozilla/5.0 (iPhone; CPU iPhone OS 26_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.1 Mobile/15E148 Safari/604.1";
const signedIn = (seq: number, session: string) => ({
  ...acted(seq, "Work phone signed in to Remote Control", null, null),
  kind: "signed_in",
  who: null,
  words: "From 203.0.113.24",
  session,
});
const phoneSession = (id: string) => ({ id, signed_in_utc: 1_800_000_000, seen_utc: 1_800_000_000, ip: "203.0.113.24", via: "internet", app: false, agent: SAFARI, current: false });

test("a phone's sign-in toasts when, its browser and where from, and Sign out signs that session out", async () => {
  remote = { state: "on", devices: [{ id: "dev_2", name: "Work phone", sessions: [phoneSession("s_new")] }] };
  const [toast, ...more] = await toasted([signedIn(2, "s_new")]);
  expect(more).toHaveLength(0);
  expect(toast!.querySelector(".nt-head")!.textContent).toBe("Work phone signed in to Remote Control");
  expect(toast!.querySelector(".nt-cap")!.textContent).toContain("Safari on iPhone");
  expect(toast!.querySelector(".nt-words")!.textContent).toBe("From 203.0.113.24");
  await act(async () => [...toast!.querySelectorAll("button")].find((one) => one.textContent === "Sign out")!.click());
  await until(() => posts.length > 0);
  expect(posts).toEqual(["/verb/remote/sign_out"]);
});

const signOutButton = (toast: Element) => toast.querySelector<HTMLButtonElement>('[data-eid="notice.sign_out"]')!;

test("a sign-in's toast stays until its Sign out is taken, which takes one press while on its way", async () => {
  remote = { state: "on", devices: [{ id: "dev_2", name: "Work phone", sessions: [phoneSession("s_new")] }] };
  const { promise, resolve } = Promise.withResolvers<Response>();
  signOut = () => promise;
  const [toast] = await toasted([signedIn(2, "s_new")]);
  for (const _ of [1, 2]) await act(async () => signOutButton(toast!).click());
  await quiet(() => String(document.querySelectorAll(".toast").length));
  expect(document.querySelectorAll(".toast")).toHaveLength(1);
  expect([signOutButton(toast!).textContent, signOutButton(toast!).getAttribute("aria-disabled")]).toEqual(["Signing out…", "true"]);
  await act(async () => resolve(Response.json({})));
  await quiet(() => String(document.querySelectorAll(".toast").length));
  expect(document.querySelectorAll(".toast")).toHaveLength(0);
  expect(posts).toEqual(["/verb/remote/sign_out"]);
});

test("a Sign out refused, then unanswered, keeps the toast and says so, the button free again", async () => {
  remote = { state: "on", devices: [{ id: "dev_2", name: "Work phone", sessions: [phoneSession("s_new")] }] };
  const [toast] = await toasted([signedIn(2, "s_new")]);
  const answers: (typeof signOut)[] = [
    () => Response.json({ error: "io", reason: "the sessions could not be written" }, { status: 500 }),
    () => Promise.reject(new TypeError("Failed to fetch")),
  ];
  const said: (string | null)[] = [];
  for (signOut of answers) {
    await act(async () => signOutButton(toast!).click());
    await quiet(() => document.body.textContent!);
    said.push(document.querySelector('[data-eid="notice.said"]')?.textContent ?? null);
  }
  expect(said).toEqual(["The sessions could not be written", "Taji did not answer"]);
  expect([signOutButton(toast!).textContent, signOutButton(toast!).getAttribute("aria-disabled")]).toEqual(["Sign out", "false"]);
  expect(posts).toHaveLength(2);
});

test("a sign-in folded in while another's Sign out is on its way keeps the toast that offers its own", async () => {
  remote = { state: "on", devices: [{ id: "dev_2", name: "Work phone", sessions: [phoneSession("s_1"), phoneSession("s_2")] }] };
  const { promise, resolve } = Promise.withResolvers<Response>();
  signOut = () => promise;
  const [toast] = await toasted([signedIn(2, "s_1")]);
  await act(async () => signOutButton(toast!).click());
  rows = [signedIn(3, "s_2")];
  await act(async () => heard("changed", { type: "changed", paths: [{ path: "events" }] }));
  await settle();
  await act(async () => resolve(Response.json({})));
  await quiet(() => String(document.querySelectorAll(".toast").length));
  expect(document.querySelector(".toast .nt-head")!.textContent).toBe("Work phone signed in to Remote Control ×2");
  expect(signOutButton(document.querySelector(".toast")!).textContent).toBe("Sign out");
});

test("a phone's repeated sign-ins fold into its one toast as ×N", async () => {
  remote = { state: "on", devices: [{ id: "dev_2", name: "Work phone", sessions: [phoneSession("s_1"), phoneSession("s_2")] }] };
  const toasts = await toasted([signedIn(2, "s_1"), signedIn(3, "s_2")]);
  expect(toasts).toHaveLength(1);
  expect(toasts[0]!.querySelector(".nt-head")!.textContent).toBe("Work phone signed in to Remote Control ×2");
});

const rejected = (seq: number) => ({ ...acted(seq, "Order rejected", null, null), kind: "rejected", who: null, words: "Insufficient buying power" });

test("a row read after a failed baseline read still toasts: the baseline is the page's own start", async () => {
  baselineDown = true;
  const toasts = await toasted([{ ...rejected(2), at_utc: 1 }, rejected(3)]);
  expect(toasts).toHaveLength(1);
  expect(toasts[0]!.querySelector(".nt-words")!.textContent).toBe("Insufficient buying power");
});

test("a place's refusal is its ticket's to say, however late it answers: no toast repeats it, and every other rejection toasts, the agent's of the same words too", async () => {
  const words = "refused: a bracket rides an entry on a flat AAPL";
  const account = (id: string) => ({ id, alias: id, brokerage: "sim" });
  const row = (seq: number, id: string, said: string, sent_by = "you") => ({ ...rejected(seq), order: null, account: account(id), words: said, who: sent_by, sent_by });
  let answer!: () => void;
  const out = new Promise<void>((land) => (answer = land));
  placed = () => out.then(() => Response.json({ error: "declined", reason: words }, { status: 409 }));
  const place = placeDraft("paper", { rev: "r1" });
  // The rows come before the place's own answer: the agent's order of the same words, its own, another account's, its account's of others.
  const toasts = toasted([row(1, "paper", words, "agent"), row(2, "paper", words), row(3, "live", words), row(4, "paper", "Insufficient buying power")], () => {
    heard("changed", { type: "changed", paths: [{ path: "events" }] });
    setTimeout(answer);
  });
  expect((await place).status).toBe(409);
  await toasts;
  await until(() => document.querySelectorAll(".toast").length >= 3);
  const told = [...document.querySelectorAll(".toast")].map((one) => [".nt-cap", ".nt-words"].map((part) => one.querySelector(part)!.textContent));
  expect(told.sort()).toEqual([["live · by you", words], ["paper · by agent", words], ["paper · by you", "Insufficient buying power"]]);
});

test("an order's rejection said without its reason, then with it, is one notice that says the reason", async () => {
  const bare = { ...rejected(2), order: "o1", words: null };
  const toasts = await toasted([bare, { ...rejected(3), order: "o1" }, { ...rejected(4), order: "o2" }]);
  expect(toasts).toHaveLength(2);
  expect(toasts.map((one) => one.querySelector(".nt-words")?.textContent)).toEqual(["Insufficient buying power", "Insufficient buying power"]);
});

test("an approved act Taji refused, which has no order, is a notice of the act and the reason, announced urgently", async () => {
  const words = "the draft changed since it was read; nothing placed";
  const [refused, ...more] = await toasted([{ ...rejected(2), kind: "refused", title: "AAPL · BUY · LIMIT 185.00 · 10 shares · DAY", words, order: null, approval: "a1" }]);
  expect(more).toHaveLength(0);
  expect([".nt-head", ".nt-words"].map((part) => refused!.querySelector(part)!.textContent)).toEqual(["AAPL · BUY · LIMIT 185.00 · 10 shares · DAY", words]);
  expect(refused!.getAttribute("role")).toBe("alertdialog");
});

const noticed = () => [...document.querySelectorAll(".toast")].map((one) => [".nt-head", ".nt-words", ".nt-do"].map((part) => [...one.querySelectorAll(part)].map((at) => at.textContent).filter(Boolean).join(" | ")));
const reread = async (next: unknown[]) => {
  approvals = next;
  await act(async () => void (await queryClient.invalidateQueries()));
  await settle();
};

test("an order's approval declined, withdrawn or expired is one short notice of its words; one still editable offers the ticket, which closes it", async () => {
  approvals = [parked("a"), parked("b"), parked("c"), parked("d"), parked("link", { item: null, editable: false })];
  await toasted([]);
  await reread([
    parked("a", { state: "expired" }),
    parked("b", { state: "declined", by: "agent" }),
    parked("c", { state: "expired", editable: false }),
    parked("d", { state: "declined", by: "page" }),
    parked("link", { item: null, editable: false, state: "declined", by: "page" }),
  ]);
  await reread(approvals);
  // The open card, `a`, says its own end in its place.
  expect(noticed()).toEqual([
    ["Declined", "Buy 10 AAPL · d", "Open in ticket"],
    ["Expired", `Buy 10 AAPL · c | ${EXPIRED}`, ""],
    ["Withdrawn", "Buy 10 AAPL · b", "Open in ticket"],
  ]);
  const into = () => document.querySelector<HTMLElement>('.toast [data-eid="notice.ticket"]')!;
  draft = { rev: "r2" };
  await reread(approvals);
  expect([into().getAttribute("aria-disabled"), into().getAttribute("data-tip")]).toEqual(["true", "The ticket holds a draft; send or clear it first"]);
  await act(async () => into().click());
  expect(document.querySelector('.toast [data-eid="notice.said"]')!.textContent).toBe("The ticket holds a draft; send or clear it first");
  draft = null;
  await reread(approvals);
  await act(async () => into().click());
  await until(() => document.querySelectorAll('.toast:not([data-ending-style])').length === 2);
  expect(posts[0]).toBe("/verb/approvals/d/edit");
});

test("an order put in the ticket from its card was not declined: no notice", async () => {
  approvals = [parked("e")];
  await toasted([]);
  clock += 500;
  await act(async () => document.querySelector<HTMLElement>('[data-eid="approvals.edit"]')!.click());
  await until(() => posts.length > 0);
  await reread([parked("e", { state: "declined", by: "page" })]);
  expect(noticed()).toEqual([]);
});

test("an Edit whose answer was lost, its order still waiting, says so when that order runs out folded", async () => {
  approvals = [parked("a"), parked("b")];
  await toasted([]);
  const real = globalThis.fetch;
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    if (String(input).endsWith("/edit")) throw new TypeError("Failed to fetch");
    return real(input, init);
  }) as typeof fetch;
  clock += 500;
  await act(async () => document.querySelector<HTMLElement>('[data-eid="approvals.edit"]')!.click());
  await until(() => !!document.querySelector('[data-eid="approvals.refused"]')?.textContent);
  clock += 500;
  await act(async () => document.querySelector<HTMLElement>('[data-eid="approvals.fold"][data-id="b"]')!.click());
  await reread([parked("a", { state: "expired" }), parked("b")]);
  expect(noticed()).toEqual([["Expired", `Buy 10 AAPL · a | ${EXPIRED}`, "Open in ticket"]]);
});

test("a refused approval's one notice, its own row's or its order's in the book, offers its order to the ticket; the user's own of the same words does not", async () => {
  const words = "insufficient buying power";
  const answered = (status: number) => ({ status, body: { error: "declined", reason: `refused: ${words}` } });
  approvals = [parked("f", { state: "done", result: answered(409) }), parked("g", { state: "done", result: answered(409), account: "live" })];
  const book = (seq: number, sent_by: string) => ({ ...rejected(seq), words, sent_by, order: `o${seq}`, account: { id: "live", alias: "live", brokerage: "sim" } });
  await toasted([{ ...rejected(2), kind: "refused", title: "AAPL · BUY", words, order: null, approval: "f" }, { ...book(5, "agent"), order: null, words: "too late" }, { ...book(3, "agent"), order: null }, book(4, "you")]);
  expect(noticed()).toEqual([
    ["Order rejected", words, ""],
    ["Order rejected", words, "Open in ticket"],
    ["Order rejected", "too late", ""],
    ["AAPL · BUY", words, "Open in ticket"],
  ]);
});

test("trading halted is a notice of the reason, announced urgently", async () => {
  const words = "the record of an order could not be written";
  const [halt, ...more] = await toasted([{ ...rejected(2), kind: "trading_halted", title: "Trading halted", words, account: { id: "taji_sim", alias: "sim", brokerage: "sim" } }]);
  expect(more).toHaveLength(0);
  expect([".nt-head", ".nt-cap", ".nt-words"].map((part) => halt!.querySelector(part)!.textContent)).toEqual(["Trading halted", "sim", words]);
  expect(halt!.getAttribute("role")).toBe("alertdialog");
});

test("a halt that stood before the page is one notice of its reason, whatever the accounts; one begun after is its event's alone", async () => {
  halts = { a: "the disk is full", b: "the disk is full" };
  const [halt, ...more] = await toasted([]);
  expect(more).toHaveLength(0);
  expect([".nt-head", ".nt-words"].map((part) => halt!.querySelector(part)!.textContent)).toEqual(["Trading halted", "the disk is full"]);

  await act(async () => root!.unmount());
  queryClient.clear();
  rows = baselineRows = [];
  halts = { a: null };
  expect(await toasted([])).toHaveLength(0);
  halts = { a: "the disk is full" };
  await act(async () => heard("changed", { type: "changed", paths: [{ path: "trading/a/account" }] }));
  await settle();
  expect(document.querySelectorAll(".toast")).toHaveLength(0);
});

test("a halt's notice, an event's or one that stood before the page, goes once trading is resumed", async () => {
  const resumed = async () => {
    halts = { a: null };
    await act(async () => heard("changed", { type: "changed", paths: [{ path: "trading/a/account" }] }));
    await quiet(() => String(document.querySelectorAll(".toast").length));
    return document.querySelectorAll(".toast").length;
  };
  halts = { a: "the disk is full" };
  expect(await toasted([])).toHaveLength(1);
  expect(await resumed()).toBe(0);

  await act(async () => root!.unmount());
  queryClient.clear();
  rows = baselineRows = [];
  halts = { a: null };
  await toasted([]);
  halts = { a: "the disk is full" };
  await act(async () => heard("changed", { type: "changed", paths: [{ path: "trading/a/account" }] }));
  rows = [{ ...rejected(2), kind: "trading_halted", title: "Trading halted", words: "the disk is full" }];
  await act(async () => heard("changed", { type: "changed", paths: [{ path: "events" }] }));
  await settle();
  expect(document.querySelectorAll(".toast")).toHaveLength(1);
  expect(await resumed()).toBe(0);
});

test("a lagged frame rereads the events past the cursor", async () => {
  const toasts = await toasted([rejected(2)], () => heard("lagged", {}));
  expect(toasts).toHaveLength(1);
});

test("a rejection is announced urgently", async () => {
  const [bad] = await toasted([rejected(2)]);
  expect(bad!.getAttribute("role")).toBe("alertdialog");
});

test("a fill is announced politely", async () => {
  const [fill] = await toasted([{ ...rejected(2), kind: "filled", title: "Filled" }]);
  expect(fill!.getAttribute("role")).toBe("dialog");
});

/** A `plugin` row the kernel added for `plugin`: a notice only where it says so. */
const pluginRow = (seq: number, plugin: string, title: string, notice: boolean) => ({
  ...acted(seq, title, null, null),
  kind: "plugin",
  who: null,
  words: "SPY crossed its flip at 5,412.50",
  plugin,
  notice,
});

test("a notice shows the plugin id, not its name", async () => {
  // A plugin may name itself as Taji's own notices are worded; its toast leads with its id and the plugin mark.
  plugins = [{ id: "taji-gex", name: "Taji", version: "0.1.0", source: "build", enabled: true, reason: null }];
  const toasts = await toasted([pluginRow(2, "taji-gex", "Gamma flip on SPY", true), pluginRow(3, "taji-gex", "Walls moved", false)]);
  expect(toasts).toHaveLength(1);
  expect(toasts[0]!.querySelector(".nt-head")!.textContent).toBe("taji-gex · plugin: Gamma flip on SPY");
  expect(toasts[0]!.querySelector(".nt-plugin")!.textContent).toBe("plugin");
  expect(toasts[0]!.querySelector(".nt-words")!.textContent).toBe("SPY crossed its flip at 5,412.50");
  expect(toasts[0]!.textContent).not.toContain("Taji · ");
});

test("a plugin's row rings only as a notice", async () => {
  // The page plays a cue itself in a browser: each sound it fetches is one it plays.
  const held = globalThis.AudioContext;
  Object.assign(globalThis, { AudioContext: class { decodeAudioData = async () => null; } });
  try {
    await toasted([pluginRow(2, "quiet", "Walls moved", false), pluginRow(3, "quiet", "Walls moved again", false)]);
    expect(posts.filter((one) => one.endsWith(".wav"))).toEqual([]);
    rows = [pluginRow(4, "quiet", "Gamma flip on SPY", true)];
    await act(async () => heard("changed", { type: "changed", paths: [{ path: "events" }] }));
    await settle();
    await until(() => posts.some((one) => one.endsWith(".wav")));
    expect(posts.filter((one) => one.endsWith(".wav")).map((one) => one.split("/").at(-1))).toEqual(["alarm-clock.wav"]);
  } finally {
    Object.assign(globalThis, { AudioContext: held });
  }
});

test("the agent's draft the user sent reads as the agent's, sent by you", async () => {
  const placed = { ...rejected(2), kind: "placed", title: "Limit order placed on NQZ26", words: null, account: { alias: "paper", brokerage: "sim" } };
  const toasts = await toasted([
    { ...placed, who: "agent", sent_by: "you" },
    { ...placed, seq: 3, title: "Limit order placed on AAPL", who: "agent", sent_by: "agent" },
  ]);
  const cap = (title: string) => toasts.find((one) => one.querySelector(".nt-head")!.textContent === title)!.querySelector(".nt-cap")!.textContent;
  expect(cap("Limit order placed on NQZ26")).toBe("paper · agent's draft · sent by you");
  expect(cap("Limit order placed on AAPL")).toBe("paper · by agent");
});
