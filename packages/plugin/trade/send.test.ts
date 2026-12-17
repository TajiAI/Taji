import { afterEach, expect, setSystemTime, test } from "bun:test";
import { QueryObserver } from "@tanstack/react-query";
import { queryClient } from "../state/store";
import { read } from "../state/wire";
import { until } from "@taji/kit/test/until";
import { fields, flipped, heldReason, heldWhy, inflight, linePost, pressSend, sendDraft, sideHeld } from "./send";
import { cancelOrder, closePosition, PLACE_BUDGET_MS, reversePosition, send } from "./acts";

/** The rev of the ticket the press rendered. */
const SHOWN = "0193a6f0-0000-7000-8000-00000000000a";
/** A place's deadline, checked by the test that names it. */
const EXPIRES = { expires_at: expect.any(Number) };

/** The device clock, pinned to a whole second so the kernel's `Date` header can name an exact offset from it. */
const NOW = 1_790_000_000_000;
const real = globalThis.fetch;
afterEach(() => {
  globalThis.fetch = real;
  setSystemTime();
});

/** Each verb posted, answered 202 for a place and 200 otherwise; `gate` holds every answer until released. */
function wire(gate?: Promise<void>) {
  const posts: { path: string; body: unknown }[] = [];
  globalThis.fetch = (async (url: string, init: RequestInit) => {
    const path = String(url).replace("/verb/", "");
    posts.push({ path, body: JSON.parse(String(init.body)) });
    await gate;
    return new Response("{}", { status: path.endsWith("/place") ? 202 : 200 });
  }) as typeof fetch;
  return posts;
}

test("the draft places by draft/place, repeating live only on a live row", async () => {
  const posts = wire();
  expect((await sendDraft("taji_sim", SHOWN, SHOWN, false) as { status: number }).status).toBe(202);
  expect((await sendDraft("alpaca_live_xxxx", SHOWN, SHOWN, true) as { status: number }).status).toBe(202);
  expect(posts).toEqual([
    { path: "trading/taji_sim/draft/place", body: { rev: SHOWN, ...EXPIRES } },
    { path: "trading/alpaca_live_xxxx/draft/place", body: { rev: SHOWN, live: true, ...EXPIRES } },
  ]);
});

test("a place, close and reverse expire with their answer's budget, a close or reverse naming the net shown; a cancel never expires", async () => {
  const posts = wire();
  setSystemTime(new Date(NOW));
  await sendDraft("taji_sim", SHOWN, SHOWN, false);
  for (const post of [closePosition("taji_sim", "AAPL", false, "100"), reversePosition("taji_sim", "AAPL", true, "-1"), cancelOrder("taji_sim", "o1")]) await send(post);
  const at = (n: number) => (posts[n]!.body as { expires_at: number }).expires_at;
  for (const n of [0, 1, 2]) expect(at(n)).toBe(NOW + PLACE_BUDGET_MS);
  expect(posts.map((one) => one.body)).toEqual([
    { rev: SHOWN, expires_at: at(0) },
    { live: false, expect: "100", expires_at: at(1) },
    { live: true, expect: "-1", expires_at: at(2) },
    {},
  ]);
});

test("order expires_at follows the kernel's Date header when the device clock is skewed", async () => {
  const skewMs = 60_000;
  setSystemTime(new Date(NOW));
  const kernelMs = NOW + skewMs;
  const posts: { path: string; body: unknown }[] = [];
  globalThis.fetch = (async (url: string, init?: RequestInit) => {
    const path = String(url);
    if (path.startsWith("/read/")) {
      return new Response("{}", { status: 200, headers: { Date: new Date(kernelMs).toUTCString() } });
    }
    posts.push({ path: path.replace("/verb/", ""), body: JSON.parse(String(init?.body)) });
    return new Response("{}", { status: 202 });
  }) as typeof fetch;
  try {
    await read("desks");
    await sendDraft("taji_sim", SHOWN, SHOWN, false);
    const expiresAt = (posts[0]!.body as { expires_at: number }).expires_at;
    expect(expiresAt).toBe(kernelMs + PLACE_BUDGET_MS);
  } finally {
    // Reset the observed offset back to local time for following tests.
    globalThis.fetch = (async (_url: string) => new Response("{}", { status: 200, headers: { Date: new Date().toUTCString() } })) as typeof fetch;
    await read("desks");
  }
});

test("a one-click place says so to the kernel; the ticket's Send and a confirm's place do not", async () => {
  const posts = wire();
  await sendDraft("taji_sim", SHOWN, SHOWN, false, true);
  await sendDraft("alpaca_live_xxxx", SHOWN, SHOWN, true, true);
  await sendDraft("taji_sim", SHOWN, SHOWN, false);
  expect(posts.map((one) => one.body)).toEqual([{ rev: SHOWN, one_click: true, ...EXPIRES }, { rev: SHOWN, live: true, one_click: true, ...EXPIRES }, { rev: SHOWN, ...EXPIRES }]);
});

test("a place accepting the legs Taji would hold says held: true; heldWhy reads the kernel's held_exits reason, else null", async () => {
  const posts = wire();
  await sendDraft("taji_sim", SHOWN, SHOWN, false, false, true);
  expect(posts.map((one) => one.body)).toEqual([{ rev: SHOWN, held: true, ...EXPIRES }]);
  const reason = "2 legs would be held by Taji (TP1, SL1 · spread exits); they trip only while Taji runs with a live feed; place with held: true to accept";
  expect(heldWhy({ status: 409, body: { error: "held_exits", reason, legs: ["TP1", "SL1"] } })).toBe(reason);
  expect(heldWhy({ status: 409, body: { error: "stale_draft", reason: "the draft changed" } })).toBeNull();
  expect(heldWhy(null)).toBeNull();
});

test("a place waits for the edit in flight and goes nowhere when that edit is refused", async () => {
  const posts = wire();
  let land!: (answer: { status: number; body: unknown }) => void;
  inflight.track(new Promise((done) => (land = done)));
  const placed = sendDraft("taji_sim", SHOWN, SHOWN, false);
  await new Promise((wake) => setTimeout(wake, 0));
  expect(posts).toEqual([]);
  land({ status: 200, body: null });
  await placed;
  expect(posts.map((one) => one.path)).toEqual(["trading/taji_sim/draft/place"]);

  posts.length = 0;
  inflight.track(Promise.resolve({ status: 422, body: null }));
  expect(await sendDraft("taji_sim", SHOWN, SHOWN, false)).toBeNull();
  expect(posts).toEqual([]);
});

test("a place after this client's own edit it waited for names that edit's answer's rev", async () => {
  const posts = wire();
  inflight.track(Promise.resolve({ status: 200, body: { node: "trading/taji_sim/draft", rev: "edited" } }));
  await sendDraft("taji_sim", SHOWN, SHOWN, false);
  expect(posts).toEqual([{ path: "trading/taji_sim/draft/place", body: { rev: "edited", ...EXPIRES } }]);
});

test("a rev the press did not render is never sent: another post's answer, a re-read", async () => {
  const placed: unknown[] = [];
  globalThis.fetch = (async (url: string, init?: RequestInit) => {
    const path = String(url);
    if (path.endsWith("/draft/place")) placed.push(JSON.parse(String(init!.body)));
    return new Response(JSON.stringify({ rev: "foreign" }), { status: path.endsWith("/place") ? 202 : 200 });
  }) as typeof fetch;
  await linePost("trading/taji_sim", "orders/o1/cancel", {}, ["ticket", "draft"]);
  await sendDraft("taji_sim", SHOWN, SHOWN, false);
  expect(placed).toEqual([{ rev: SHOWN, ...EXPIRES }]);
});

test("a stale draft answers the place's refusal and posts no second place", async () => {
  const posts: string[] = [];
  const stale = { error: "stale_draft", reason: "the draft changed since it was read; nothing placed" };
  globalThis.fetch = (async (url: string) => {
    const path = String(url).replace("/verb/", "");
    posts.push(path);
    return path.endsWith("/place") ? new Response(JSON.stringify(stale), { status: 409 }) : new Response("{}", { status: 200 });
  }) as typeof fetch;
  expect(await sendDraft("taji_sim", SHOWN, SHOWN, false)).toEqual({ status: 409, body: stale });
  expect(posts.filter((path) => path.endsWith("/place"))).toEqual(["trading/taji_sim/draft/place"]);
});

/** The rev of a draft read that trails the ticket's: its fields are what the press drew. */
const DRAWN = "0193a6f0-0000-7000-8000-00000000000b";
const STALE = { error: "stale_draft", reason: "the draft changed since it was read; nothing placed" };

test("a press whose ticket and draft reads name different revs places nothing: both are re-read and the place answers stale_draft", async () => {
  const stop = watchAccount("taji_sim");
  const reads: string[] = [];
  const posts: string[] = [];
  globalThis.fetch = (async (url: string) => {
    const u = String(url);
    if (u.startsWith("/read/")) reads.push(u.slice("/read/".length));
    else posts.push(u.slice("/verb/".length));
    return new Response("{}", { status: u.endsWith("/place") ? 202 : 200 });
  }) as typeof fetch;
  try {
    expect(await sendDraft("taji_sim", SHOWN, DRAWN, false)).toEqual({ status: 409, body: STALE });
    await until(() => reads.includes("trading/taji_sim/ticket") && reads.includes("trading/taji_sim/draft"));
    expect(posts).toEqual([]);
  } finally {
    stop();
  }
});

test("after this client's own edit, the place names that edit's rev though the draft read still trails", async () => {
  const posts = wire();
  inflight.track(Promise.resolve({ status: 200, body: { node: "trading/taji_sim/draft", rev: "edited" } }));
  await sendDraft("taji_sim", SHOWN, DRAWN, false);
  expect(posts).toEqual([{ path: "trading/taji_sim/draft/place", body: { rev: "edited", ...EXPIRES } }]);
});

test("a field showing text no commit posted holds the place", async () => {
  const posts = wire();
  const release = fields.hold(() => true);
  expect(await sendDraft("taji_sim", SHOWN, SHOWN, false)).toBe("unposted");
  release();
  expect(posts).toEqual([]);
});

test("a second press while a place is on the wire places nothing", async () => {
  let open!: () => void;
  const posts = wire(new Promise<void>((done) => (open = done)));
  const first = sendDraft("taji_sim", SHOWN, SHOWN, false);
  expect(await sendDraft("taji_sim", SHOWN, SHOWN, false)).toBeNull();
  open();
  await first;
  expect(posts.filter((one) => one.path.endsWith("/place"))).toHaveLength(1);
});

test("the chip places at once with One-click trading on, and with it off only asks", () => {
  const calls: string[] = [];
  pressSend(true, () => calls.push("place"), () => calls.push("ask"));
  expect(calls).toEqual(["place"]);
  calls.length = 0;
  pressSend(false, () => calls.push("place"), () => calls.push("ask"));
  expect(calls).toEqual(["ask"]);
});

test("asking posts nothing; the confirm's act is the place", async () => {
  const posts = wire();
  let confirm: (() => Promise<unknown>) | null = null;
  pressSend(false, () => void sendDraft("taji_sim", SHOWN, SHOWN, false), () => (confirm = () => sendDraft("taji_sim", SHOWN, SHOWN, false)));
  expect(posts).toEqual([]);
  await confirm!();
  expect(posts.map((one) => one.path)).toEqual(["trading/taji_sim/draft/place"]);
});

test("Market flips to a limit at the spot, Limit to market; no other type flips", () => {
  expect(flipped("market", "185.22")).toEqual({ order_type: "limit", price: "185.22" });
  expect(flipped("limit", "185.22")).toEqual({ order_type: "market" });
  for (const type of ["stop", "stop_limit", "trailing_stop", "moo", "moc", "loo", "loc"]) expect(flipped(type, "185.22")).toBeNull();
});

test("what holds the send is the ticket's own sentence", () => {
  const ok: Parameters<typeof heldReason>[0] = { disposition: { tone: "ok", chip: "CLEAR", note: "" }, route: { account: "a", alias: "a", live: false, rule: "auto", why: "", fee: null }, drops: null };
  expect(heldReason(ok)).toBeNull();
  expect(heldReason({ ...ok, disposition: { tone: "bad", chip: "REFUSED · over buying power", note: "" } })).toBe("Over buying power");
  expect(heldReason({ ...ok, route: { error: "no_account", reason: "no paper account holds equity" } })).toBe("No account: no paper account holds equity");
  expect(heldReason({ ...ok, drops: "an extended-hours entry carries no bracket" })).toBe("An extended-hours entry carries no bracket");
});

/** A chart-line price edit left on the wire until `answer` is given it: its status, 200 to land or 422 to refuse. */
function heldEdit() {
  const posts: string[] = [];
  let answer!: (status: number) => void;
  const held = new Promise<number>((done) => (answer = done));
  globalThis.fetch = (async (url: string) => {
    const path = String(url).replace("/verb/", "");
    posts.push(path);
    return new Response("{}", { status: path.endsWith("/edit") ? await held : 202 });
  }) as typeof fetch;
  return { posts, answer };
}

test("a staged line's edit still on the wire holds the chip's place until it lands", async () => {
  const { posts, answer } = heldEdit();
  const edit = linePost("trading/taji_sim", "draft/edit", { price: "184.00" }, ["ticket", "draft"]);
  const placed = sendDraft("taji_sim", SHOWN, SHOWN, false);
  await new Promise((wake) => setTimeout(wake, 0));
  expect(posts).toEqual(["trading/taji_sim/draft/edit"]);
  answer(200);
  await edit;
  await placed;
  expect(posts).toEqual(["trading/taji_sim/draft/edit", "trading/taji_sim/draft/place"]);
});

test("a staged line's edit the kernel refuses leaves the chip's place unposted", async () => {
  const { posts, answer } = heldEdit();
  const edit = linePost("trading/taji_sim", "draft/edit", { price: "0" }, ["ticket", "draft"]);
  const placed = sendDraft("taji_sim", SHOWN, SHOWN, false);
  answer(422);
  await edit;
  expect(await placed).toBeNull();
  expect(posts).toEqual(["trading/taji_sim/draft/edit"]);
});

test("a post that is not the draft's is not an edit a place waits on", async () => {
  const { posts } = heldEdit();
  void linePost("trading/taji_sim", "orders/o1/cancel", {}, []);
  await sendDraft("taji_sim", SHOWN, SHOWN, false);
  expect(posts).toEqual(["trading/taji_sim/orders/o1/cancel", "trading/taji_sim/draft/place"]);
});

test("the side chip is held off while a line drag is held, saying why; the ticket's own reason comes first", () => {
  const ticket: Parameters<typeof sideHeld>[0]["ticket"] = { can_send: true, disposition: { tone: "ok", chip: "CLEAR", note: "" }, route: { account: "a", alias: "a", live: false, rule: "auto", why: "", fee: null }, drops: null };
  const free = { busy: false, asking: false, stage: "paper", dragging: false, ticket };
  expect(sideHeld(free)).toEqual({ disabled: false, tip: undefined });
  expect(sideHeld({ ...free, dragging: true })).toEqual({ disabled: true, tip: "Finish moving the line" });
  const refused = { ...ticket, can_send: false, disposition: { tone: "bad" as const, chip: "REFUSED · over buying power", note: "" } };
  expect(sideHeld({ ...free, dragging: true, ticket: refused })).toEqual({ disabled: true, tip: "Over buying power" });
});

const UNKNOWN = { status: 0, body: { error: "no_answer", reason: "Order status unknown. Check Positions." } };

/** Subscribes active reads for `account`'s orders, positions (`account`), ticket, and draft so `invalidate()` refetches them. */
function watchAccount(account: string): () => void {
  const paths = [`trading/${account}/orders`, `trading/${account}/orders?working=1`, `trading/${account}/account`, `trading/${account}/ticket`, `trading/${account}/draft`];
  const unsubs = paths.map((path) => {
    queryClient.setQueryData(["read", path], {});
    return new QueryObserver(queryClient, { queryKey: ["read", path], queryFn: () => read(path) }).subscribe(() => {});
  });
  return () => {
    for (const stop of unsubs) stop();
    queryClient.clear();
  };
}

test("a place whose fetch never answers ends after the budget with Order status unknown, enables the press again, and invalidates orders and positions", async () => {
  const stop = watchAccount("taji_sim");
  const reads: string[] = [];
  const posts: string[] = [];
  globalThis.fetch = ((url: string, init?: RequestInit) => {
    const u = String(url);
    if (u.startsWith("/read/")) {
      reads.push(u.slice("/read/".length));
      return Promise.resolve(new Response("{}", { status: 200 }));
    }
    posts.push(u.slice("/verb/".length));
    return new Promise<Response>((_, fail) => init?.signal?.addEventListener("abort", () => fail(init.signal!.reason)));
  }) as typeof fetch;
  try {
    expect(await (sendDraft as (a: string, s: string, d: string, l: boolean, o?: boolean, h?: boolean, ms?: number) => Promise<unknown>)("taji_sim", SHOWN, SHOWN, false, false, false, 20)).toEqual(UNKNOWN);
    expect(posts).toEqual(["trading/taji_sim/draft/place"]);
    expect(reads).toContain("trading/taji_sim/orders");
    expect(reads).toContain("trading/taji_sim/orders?working=1");
    expect(reads).toContain("trading/taji_sim/account");
    expect(reads).toContain("trading/taji_sim/ticket");
    expect(reads).toContain("trading/taji_sim/draft");

    // The press is enabled again after the budget expires.
    globalThis.fetch = (async (url: string) => {
      const u = String(url);
      if (u.startsWith("/verb/")) posts.push(u.slice("/verb/".length));
      return new Response("{}", { status: 202 });
    }) as typeof fetch;
    expect(await sendDraft("taji_sim", SHOWN, SHOWN, false)).toEqual({ status: 202, body: {} });
    expect(posts).toEqual(["trading/taji_sim/draft/place", "trading/taji_sim/draft/place"]);
  } finally {
    stop();
  }
});

test("a rejected fetch or a 503 HTML body answers Order status unknown, posts once, and invalidates orders and positions", async () => {
  for (const mode of ["reject", "html503"] as const) {
    const stop = watchAccount("taji_sim");
    const reads: string[] = [];
    const posts: string[] = [];
    globalThis.fetch = (async (url: string) => {
      const u = String(url);
      if (u.startsWith("/read/")) {
        reads.push(u.slice("/read/".length));
        return new Response("{}", { status: 200 });
      }
      posts.push(u.slice("/verb/".length));
      if (mode === "reject") throw new TypeError("network down");
      return new Response("<html><body>503 Service Unavailable</body></html>", { status: 503, headers: { "content-type": "text/html" } });
    }) as typeof fetch;
    try {
      expect(await sendDraft("taji_sim", SHOWN, SHOWN, false)).toEqual(UNKNOWN);
      expect(posts).toEqual(["trading/taji_sim/draft/place"]);
      expect(reads).toContain("trading/taji_sim/orders");
      expect(reads).toContain("trading/taji_sim/orders?working=1");
      expect(reads).toContain("trading/taji_sim/account");
      expect(reads).toContain("trading/taji_sim/ticket");
      expect(reads).toContain("trading/taji_sim/draft");
    } finally {
      stop();
    }
  }
});

test("a place whose ticket and draft re-reads never land answers at once, so the next press places again", async () => {
  const stop = watchAccount("taji_sim");
  const posts: string[] = [];
  globalThis.fetch = ((url: string) => {
    const u = String(url);
    if (u.startsWith("/read/")) return new Promise<Response>(() => {});
    posts.push(u.slice("/verb/".length));
    return Promise.resolve(new Response("{}", { status: 202 }));
  }) as typeof fetch;
  try {
    expect(await sendDraft("taji_sim", SHOWN, SHOWN, false)).toEqual({ status: 202, body: {} });
    expect(await sendDraft("taji_sim", SHOWN, SHOWN, false)).toEqual({ status: 202, body: {} });
    expect(posts).toEqual(["trading/taji_sim/draft/place", "trading/taji_sim/draft/place"]);
  } finally {
    stop();
  }
});

test("a JSON 4xx refusal keeps its own words and does not invalidate orders or positions", async () => {
  const stop = watchAccount("taji_sim");
  const reads: string[] = [];
  const refused = { error: "insufficient_buying_power", reason: "Over buying power" };
  globalThis.fetch = (async (url: string) => {
    const u = String(url);
    if (u.startsWith("/read/")) {
      reads.push(u.slice("/read/".length));
      return new Response("{}", { status: 200 });
    }
    return new Response(JSON.stringify(refused), { status: 422 });
  }) as typeof fetch;
  try {
    expect(await sendDraft("taji_sim", SHOWN, SHOWN, false)).toEqual({ status: 422, body: refused });
    expect(reads).not.toContain("trading/taji_sim/orders");
    expect(reads).not.toContain("trading/taji_sim/orders?working=1");
    expect(reads).not.toContain("trading/taji_sim/account");
  } finally {
    stop();
  }
});

/** Every verb posted, `answer` answering it; every read logged and answered `{}`. */
function orderWire(answer: (init?: RequestInit) => Promise<Response>) {
  const reads: string[] = [];
  const posts: string[] = [];
  globalThis.fetch = (async (url: string, init?: RequestInit) => {
    const u = String(url);
    if (u.startsWith("/read/")) {
      reads.push(u.slice("/read/".length));
      return new Response("{}", { status: 200 });
    }
    posts.push(u.slice("/verb/".length));
    return answer(init);
  }) as typeof fetch;
  return { reads, posts };
}

const CLOSE = closePosition("taji_sim", "AAPL", false, "100");

test("a close whose fetch never answers, is rejected, or meets a 503 HTML page ends as Order status unknown, posted once, its orders and positions re-read", async () => {
  const answers = {
    hung: (init?: RequestInit) => new Promise<Response>((_, fail) => init?.signal?.addEventListener("abort", () => fail(init.signal!.reason))),
    reject: async () => {
      throw new TypeError("network down");
    },
    html503: async () => new Response("<html><body>503 Service Unavailable</body></html>", { status: 503, headers: { "content-type": "text/html" } }),
  };
  for (const answer of Object.values(answers)) {
    const stop = watchAccount("taji_sim");
    const { reads, posts } = orderWire(answer);
    try {
      expect(await send(CLOSE, 20)).toEqual(UNKNOWN);
      expect(posts).toEqual(["trading/taji_sim/positions/AAPL/close"]);
      expect(reads).toContain("trading/taji_sim/orders");
      expect(reads).toContain("trading/taji_sim/orders?working=1");
      expect(reads).toContain("trading/taji_sim/account");
    } finally {
      stop();
    }
  }
});

test("a close's JSON 409 refusal keeps its own body", async () => {
  const refused = { error: "nothing_held", reason: "Nothing held in AAPL" };
  const { posts } = orderWire(async () => Response.json(refused, { status: 409 }));
  expect(await send(CLOSE)).toEqual({ status: 409, body: refused });
  expect(posts).toEqual(["trading/taji_sim/positions/AAPL/close"]);
});

test("a post naming no account goes bare: its own answer, whatever it is, and nothing re-read", async () => {
  const stop = watchAccount("taji_sim");
  const { reads, posts } = orderWire(async () => new Response("<html>503</html>", { status: 503, headers: { "content-type": "text/html" } }));
  try {
    expect((await send({ path: "trading/taji_sim/draft/stage", body: {} })).status).toBe(503);
    expect(posts).toEqual(["trading/taji_sim/draft/stage"]);
    expect(reads).toEqual([]);
  } finally {
    stop();
  }
});
