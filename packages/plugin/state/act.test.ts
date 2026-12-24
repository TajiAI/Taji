import { afterAll, afterEach, beforeAll, beforeEach, expect, jest, test } from "bun:test";
import { QueryObserver } from "@tanstack/react-query";
import { act, type Patch } from "./act";
import { heard, lastSeq, queryClient, whenSeen } from "./store";
import { holdTimers } from "@taji/kit/test/clock";
import { quiet, until } from "@taji/kit/test/until";
import { read } from "./wire";

// A held patch's bound: only the test that names it lets it pass.
holdTimers();
// A kernel behind `fetch`: each post waits for the test to answer it; `/read/link` answers `served` and is counted.
type Post = { path: string; body: unknown; answer: (status: number, body?: object) => void };
let posts: Post[] = [];
let reads = 0;
let served: unknown = {};
/** A `/read/link` asked while it is set answers what `served` held when asked, once it opens. */
let gate: Promise<void> | null = null;
const real = globalThis.fetch;
beforeAll(
  () =>
    void (globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
      const path = String(input);
      if (path === "/read/link") {
        reads += 1;
        const answer = served;
        await gate;
        return Response.json(answer);
      }
      return new Promise<Response>((done, fail) => {
        init?.signal?.addEventListener("abort", () => fail(init.signal?.reason));
        posts.push({ path, body: JSON.parse(String(init?.body)), answer: (status, body) => done(Response.json(body ?? (status === 200 ? {} : { error: "refused" }), { status })) });
      });
    }) as typeof fetch),
);
afterAll(() => void (globalThis.fetch = real));
// A post a failed test left unanswered would hold its key's chain, and every later test's post behind it.
afterEach(async () => {
  jest.useRealTimers();
  for (let round = 0; round < 8; round += 1) {
    posts.forEach((one) => one.answer(200));
    await tick();
  }
});

/** The `link` node in the cache, read by an active observer so an invalidate refetches it. */
let stop = () => {};
beforeEach(() => {
  stop();
  posts = [];
  reads = 0;
  gate = null;
  queryClient.clear();
  queryClient.setQueryData(["read", "link"], { data: { databento: { tier: "plan", live: false } }, accounts: [] });
  stop = new QueryObserver(queryClient, { queryKey: ["read", "link"], queryFn: () => read("link") }).subscribe(() => {});
});

const link = () => queryClient.getQueryData(["read", "link"]) as { data: Record<string, { enabled?: boolean; tier?: string } | undefined> };
const enabled = (provider: string, on: boolean): Patch => ({
  key: "link",
  field: ["data", provider, "enabled"],
  apply: (prior) => {
    const node = prior as ReturnType<typeof link>;
    return { ...node, data: { ...node.data, [provider]: { ...node.data[provider], enabled: on } } };
  },
});
/** Until nothing moves for three turns: what the chains need is a count of turns, never of milliseconds. */
const tick = () => quiet(() => `${posts.length} ${reads} ${queryClient.isFetching()} ${JSON.stringify(link())}`);

test("a patch is in the cache before the post is answered, and a 200 leaves it there unread", async () => {
  const done = act("ui/settings/set", { key: "data.databento", value: false }, [enabled("databento", false)]);
  expect(link().data.databento).toEqual({ tier: "plan", live: false, enabled: false } as never);
  await tick();
  expect(posts.map((one) => one.path)).toEqual(["/verb/ui/settings/set"]);
  posts[0]!.answer(200);
  expect((await done).status).toBe(200);
  await tick();
  expect(link().data.databento?.enabled).toBe(false);
  expect(reads).toBe(0);
});

test("a refusal restores only its own field, another act's stands through the reread, which waits for the last act on the key", async () => {
  const first = act("ui/settings/set", { key: "data.databento", value: false }, [enabled("databento", false)]);
  const second = act("ui/settings/set", { key: "data.yahoo", value: false }, [enabled("yahoo", false)]);
  await tick();
  served = { data: { databento: { tier: "plan", live: false } }, accounts: [] };
  posts[0]!.answer(422);
  expect((await first).status).toBe(422);
  expect(link().data.databento).toEqual({ tier: "plan", live: false } as never);
  await tick();
  expect(reads).toBe(0);
  expect(link().data.yahoo?.enabled).toBe(false);
  served = { data: { databento: { tier: "plan", live: false }, yahoo: { enabled: false } }, accounts: [] };
  posts[1]!.answer(200);
  await second;
  await tick();
  expect(reads).toBe(1);
  expect(link().data.yahoo?.enabled).toBe(false);
});

test("a refusal leaves a field a later act wrote since, even when it holds the value this act wrote", async () => {
  const a = act("ui/settings/set", { key: "data.yahoo", value: false }, [enabled("yahoo", false)]);
  const b = act("ui/settings/set", { key: "data.yahoo", value: true }, [enabled("yahoo", true)]);
  const c = act("ui/settings/set", { key: "data.yahoo", value: false }, [enabled("yahoo", false)]);
  await tick();
  posts[0]!.answer(422);
  expect((await a).status).toBe(422);
  await tick();
  expect(link().data.yahoo?.enabled).toBe(false);
  expect(reads).toBe(0);
  posts[1]!.answer(200);
  await b;
  await tick();
  served = { data: { databento: { tier: "plan", live: false }, yahoo: { enabled: false } }, accounts: [] };
  posts[2]!.answer(200);
  await c;
  await tick();
  expect(reads).toBe(1);
  expect(link().data.yahoo?.enabled).toBe(false);
});

test("a post that never answers resolves as no answer, its field restored, and frees the key's next post", async () => {
  jest.useFakeTimers();
  const first = act("ui/settings/set", { key: "data.yahoo", value: false }, [enabled("yahoo", false)], 20);
  const second = act("ui/settings/set", { key: "data.yahoo", value: true }, [enabled("yahoo", true)]);
  while (posts.length < 1) await new Promise((turn) => setImmediate(turn));
  jest.advanceTimersByTime(20);
  jest.useRealTimers();
  expect((await first).status).toBe(0);
  expect(link().data.yahoo?.enabled).toBe(true);
  await until(() => posts.length === 2);
  expect(posts.map((one) => one.body)).toEqual([
    { key: "data.yahoo", value: false },
    { key: "data.yahoo", value: true },
  ]);
  posts[1]!.answer(200);
  await second;
});

test("two acts on one key reach the kernel in call order, the second only once the first is answered", async () => {
  const first = act("ui/settings/set", { key: "data.yahoo", value: false }, [enabled("yahoo", false)]);
  const second = act("ui/settings/set", { key: "data.yahoo", value: true }, [enabled("yahoo", true)]);
  expect(link().data.yahoo?.enabled).toBe(true);
  await tick();
  expect(posts.map((one) => one.body)).toEqual([{ key: "data.yahoo", value: false }]);
  posts[0]!.answer(200);
  await first;
  await tick();
  expect(posts.map((one) => one.body)).toEqual([
    { key: "data.yahoo", value: false },
    { key: "data.yahoo", value: true },
  ]);
  posts[1]!.answer(200);
  await second;
});

test("a refusal after a push replaced the node restores the field it still holds, and nothing the push wrote", async () => {
  const done = act("ui/settings/set", { key: "data.databento", value: false }, [enabled("databento", false)]);
  queryClient.setQueryData(["read", "link"], { data: { databento: { tier: "usage", live: true, enabled: false } }, accounts: [] });
  await tick();
  served = { data: { databento: { tier: "usage", live: true } }, accounts: [] };
  posts[0]!.answer(422);
  await done;
  expect(link().data.databento).toEqual({ tier: "usage", live: true } as never);
  await tick();

  const again = act("ui/settings/set", { key: "data.databento", value: false }, [enabled("databento", false)]);
  served = { data: { databento: { tier: "usage", live: true, enabled: true } }, accounts: [] };
  queryClient.setQueryData(["read", "link"], served);
  await tick();
  posts[1]!.answer(422);
  await again;
  expect(link().data.databento).toEqual({ tier: "usage", live: true, enabled: true } as never);
});

test("an apply that returns the node unchanged writes nothing, so a refusal neither restores nor reads", async () => {
  const done = act("ui/settings/set", { key: "data.yahoo", value: false }, [{ key: "link", field: ["data", "yahoo", "enabled"], apply: (prior) => prior }]);
  await tick();
  posts[0]!.answer(422);
  await done;
  await tick();
  expect(link().data.yahoo).toBeUndefined();
  expect(reads).toBe(0);
});

/** A `link` read out now, answering the node as it stands, landing once the returned `open` is called. */
function heldRead(): { open: () => void; landed: Promise<unknown> } {
  let open = () => {};
  gate = new Promise<void>((resolve) => (open = resolve));
  return { open, landed: queryClient.refetchQueries({ queryKey: ["read", "link"], exact: true }) };
}
const unswitched = () => ({ data: { databento: { tier: "plan", live: false } }, accounts: [] });

test("a read begun before an act lands under its patch, before and after its 200, and one begun after the 200 lands as the kernel answers", async () => {
  served = unswitched();
  const early = heldRead();
  await tick();
  const done = act("ui/settings/set", { key: "data.databento", value: false }, [enabled("databento", false)]);
  early.open();
  await early.landed;
  expect(link().data.databento?.enabled).toBe(false);
  const late = heldRead();
  await tick();
  posts[0]!.answer(200);
  await done;
  late.open();
  await late.landed;
  expect(link().data.databento?.enabled).toBe(false);
  // Since the 200: the kernel's answer, even one undoing the act.
  gate = null;
  await queryClient.refetchQueries({ queryKey: ["read", "link"], exact: true });
  expect(link().data.databento).toEqual({ tier: "plan", live: false } as never);
});

test("a read begun before a refused act lands as the kernel answered it", async () => {
  served = unswitched();
  const early = heldRead();
  await tick();
  const done = act("ui/settings/set", { key: "data.databento", value: false }, [enabled("databento", false)]);
  await tick();
  posts[0]!.answer(422);
  await done;
  early.open();
  await early.landed;
  expect(link().data.databento).toEqual({ tier: "plan", live: false } as never);
});

test("a link value a frame carries while a switch's post is out keeps the switch; one after its 200 replaces it", async () => {
  const done = act("ui/settings/set", { key: "data.databento", value: false }, [enabled("databento", false)]);
  await tick();
  const carried = (accounts: string[]) => ({ data: { databento: { tier: "plan", live: false } }, accounts });
  heard("changed", { seq: 1, paths: [{ path: "link", node: "link", value: carried(["a"]) }] });
  expect(link().data.databento?.enabled).toBe(false);
  expect((link() as unknown as { accounts: string[] }).accounts).toEqual(["a"]);
  posts[0]!.answer(200);
  await done;
  // Carried after the 200, the value is the kernel's answer to the post: the patch is done.
  heard("changed", { seq: 2, paths: [{ path: "link", node: "link", value: carried(["b"]) }] });
  expect(link().data.databento).toEqual({ tier: "plan", live: false } as never);
  expect(reads).toBe(0);
});

/** A seq above every one this file has heard: a chart verb's 200 names its frame by it. */
const ahead = (by = 1) => lastSeq() + 100 + by;
/** `link` read again now, as the kernel answers `served`. */
const reread = () => queryClient.refetchQueries({ queryKey: ["read", "link"], exact: true });

test("a patch whose 200 names a seq holds past the 200, over reads and carried values, until that frame's reread lands", async () => {
  const seq = ahead();
  const done = act("ui/settings/set", { key: "data.databento", value: false }, [enabled("databento", false)]);
  await tick();
  posts[0]!.answer(200, { node: "link", seq });
  expect((await done).body).toEqual({ node: "link", seq });
  // Begun after the 200, before its frame: the kernel's answer may not hold the act yet.
  served = unswitched();
  await reread();
  expect(link().data.databento?.enabled).toBe(false);
  heard("changed", { seq: seq - 1, paths: [{ path: "link", node: "link", value: unswitched() }] });
  expect(link().data.databento?.enabled).toBe(false);
  served = { data: { databento: { tier: "plan", live: false, enabled: false } }, accounts: [] };
  heard("changed", { seq, paths: [{ path: "link" }] });
  await whenSeen(seq);
  expect(link().data.databento?.enabled).toBe(false);
  await tick();
  // Acked: since, the kernel's answer, even one undoing the act.
  served = unswitched();
  await reread();
  expect(link().data.databento).toEqual({ tier: "plan", live: false } as never);
});

test("a refusal while another act's patch is held restores only its own field and reads the key once none is pending", async () => {
  const seq = ahead();
  const held = act("ui/settings/set", { key: "data.databento", value: false }, [enabled("databento", false)]);
  const refused = act("ui/settings/set", { key: "data.yahoo", value: false }, [enabled("yahoo", false)]);
  await tick();
  posts[0]!.answer(200, { node: "link", seq });
  await held;
  await tick();
  served = unswitched();
  posts[1]!.answer(409);
  expect((await refused).status).toBe(409);
  await tick();
  expect(reads).toBe(1);
  expect(link().data.yahoo?.enabled).toBeUndefined();
  expect(link().data.databento?.enabled).toBe(false);
  heard("changed", { seq, paths: [{ path: "link" }] });
  await whenSeen(seq);
});

test("two acts on one field keep the later's value after the earlier's ack, until the later's own", async () => {
  const seq = ahead();
  const first = act("ui/settings/set", { key: "data.yahoo", value: false }, [enabled("yahoo", false)]);
  const second = act("ui/settings/set", { key: "data.yahoo", value: true }, [enabled("yahoo", true)]);
  await tick();
  posts[0]!.answer(200, { node: "link", seq });
  await first;
  await tick();
  posts[1]!.answer(200, { node: "link", seq: seq + 1 });
  await second;
  // The kernel has applied the first only.
  served = { data: { databento: { tier: "plan", live: false }, yahoo: { enabled: false } }, accounts: [] };
  heard("changed", { seq, paths: [{ path: "link" }] });
  await whenSeen(seq);
  expect(link().data.yahoo?.enabled).toBe(true);
  await tick();
  await reread();
  expect(link().data.yahoo?.enabled).toBe(true);
  served = { data: { databento: { tier: "plan", live: false }, yahoo: { enabled: true } }, accounts: [] };
  heard("changed", { seq: seq + 1, paths: [{ path: "link" }] });
  await whenSeen(seq + 1);
  await tick();
  served = { data: { databento: { tier: "plan", live: false }, yahoo: { enabled: false } }, accounts: [] };
  await reread();
  expect(link().data.yahoo?.enabled).toBe(false);
});

test("a 200 naming no seq is the ack itself: a read begun after it lands as the kernel answers", async () => {
  const done = act("ui/settings/set", { key: "data.databento", value: false }, [enabled("databento", false)]);
  await tick();
  posts[0]!.answer(200, { node: "link" });
  await done;
  served = unswitched();
  await reread();
  expect(link().data.databento).toEqual({ tier: "plan", live: false } as never);
});

/** `link` as the kernel stores the switch: not as the window wrote it. */
const normalized = () => ({ data: { databento: { tier: "plan", live: false, enabled: "off" } }, accounts: [] });

test("the reread the acking frame began is the kernel's answer, shown once it lands and not before", async () => {
  const seq = ahead();
  const done = act("ui/settings/set", { key: "data.databento", value: false }, [enabled("databento", false)]);
  await tick();
  posts[0]!.answer(200, { node: "link", seq });
  await done;
  served = normalized();
  let open = () => {};
  gate = new Promise<void>((resolve) => (open = resolve));
  heard("changed", { seq, paths: [{ path: "link" }] });
  const seen = whenSeen(seq);
  await tick();
  // The frame is heard, its reread still out: the cache holds the act.
  expect(link().data.databento?.enabled).toBe(false);
  open();
  await seen;
  expect(link().data.databento?.enabled).toBe("off" as never);
});

test("a value the acking frame carries is the kernel's answer at once", async () => {
  const seq = ahead();
  const done = act("ui/settings/set", { key: "data.databento", value: false }, [enabled("databento", false)]);
  await tick();
  posts[0]!.answer(200, { node: "link", seq });
  await done;
  heard("changed", { seq, paths: [{ path: "link", node: "link", value: normalized() }] });
  expect(link().data.databento?.enabled).toBe("off" as never);
  await whenSeen(seq);
  expect(link().data.databento?.enabled).toBe("off" as never);
  expect(reads).toBe(0);
});

test("a frame heard and read back before the 200 that names it: the 200 settles the patch and reads the kernel's answer", async () => {
  const seq = ahead();
  const done = act("ui/settings/set", { key: "data.databento", value: false }, [enabled("databento", false)]);
  await tick();
  served = normalized();
  heard("changed", { seq, paths: [{ path: "link" }] });
  await whenSeen(seq);
  // Landed before the 200 named its frame: under the patch.
  expect(link().data.databento?.enabled).toBe(false);
  expect(reads).toBe(1);
  posts[0]!.answer(200, { node: "link", seq });
  await done;
  await tick();
  expect(reads).toBe(2);
  expect(link().data.databento?.enabled).toBe("off" as never);
});

test("a frame heard before the 200 that names it, its reread landing after: that reread is the kernel's answer", async () => {
  const seq = ahead();
  const done = act("ui/settings/set", { key: "data.databento", value: false }, [enabled("databento", false)]);
  await tick();
  served = normalized();
  let open = () => {};
  gate = new Promise<void>((resolve) => (open = resolve));
  heard("changed", { seq, paths: [{ path: "link" }] });
  await tick();
  posts[0]!.answer(200, { node: "link", seq });
  await done;
  open();
  await whenSeen(seq);
  expect(link().data.databento?.enabled).toBe("off" as never);
  await tick();
  expect(reads).toBe(1);
});

test("a 200 naming a frame heard after the act's node came in an envelope below it reads the node again", async () => {
  const seq = ahead();
  const done = act("ui/settings/set", { key: "data.databento", value: false }, [enabled("databento", false)]);
  await tick();
  served = normalized();
  heard("changed", { seq: seq - 1, paths: [{ path: "link" }] });
  await whenSeen(seq - 1);
  heard("changed", { seq, paths: [{ path: "desk/x/undo" }] });
  await tick();
  expect(link().data.databento?.enabled).toBe(false);
  posts[0]!.answer(200, { node: "link", seq });
  await done;
  await tick();
  expect(reads).toBe(2);
  expect(link().data.databento?.enabled).toBe("off" as never);
});

test("a held patch settled by a frame that does not move its key, its node framed in an envelope below, reads the node again", async () => {
  const seq = ahead();
  const done = act("ui/settings/set", { key: "data.databento", value: false }, [enabled("databento", false)]);
  await tick();
  posts[0]!.answer(200, { node: "link", seq });
  await done;
  served = normalized();
  heard("changed", { seq: seq - 1, paths: [{ path: "link" }] });
  await whenSeen(seq - 1);
  expect(link().data.databento?.enabled).toBe(false);
  heard("changed", { seq, paths: [{ path: "desk/x/undo" }] });
  await tick();
  expect(reads).toBe(2);
  expect(link().data.databento?.enabled).toBe("off" as never);
});

test("a 200 naming a seq whose frame is lost lets the patch go after its bound and reads the key again", async () => {
  const seq = ahead();
  const done = act("ui/settings/set", { key: "data.databento", value: false }, [enabled("databento", false)], 10_000, 40);
  await tick();
  // The bound's clock starts at the 200: the test drives it, and reads the loop on real timers.
  jest.useFakeTimers();
  posts[0]!.answer(200, { node: "link", seq });
  await done;
  // The frame never comes: inside the bound a read cannot be known to hold the act, so the patch stands over it.
  served = normalized();
  jest.advanceTimersByTime(39);
  await reread();
  expect(link().data.databento?.enabled).toBe(false);
  expect(reads).toBe(1);
  jest.advanceTimersByTime(1);
  jest.useRealTimers();
  await tick();
  // Past it the key was read again, and that read is the kernel's answer.
  expect(reads).toBe(2);
  expect(link().data.databento?.enabled).toBe("off" as never);
  // A frame heard late reads once more and finds nothing to settle.
  heard("changed", { seq, paths: [{ path: "link" }] });
  await whenSeen(seq);
  expect(link().data.databento?.enabled).toBe("off" as never);
});
