// The page's one cache of the kernel's nodes, keyed by the wire path it read.
// ONE `/ws/live` socket invalidates it, or writes a node the kernel carried in
// its frame: N panes plus the panel would otherwise each hold a stream and each
// re-derive the path rules.
import type { components } from "@taji/wire";
import { QueryClient, useQueries, useQuery, type Query } from "@tanstack/react-query";
import { useSyncExternalStore } from "react";
import { LIMITS, withLogins, type LimitsNode } from "./limits";
import { covers } from "./paths";
import { openSocket } from "./socket";
import { onPhone, read, tokenRefused, type ReadAnswer } from "./wire";

type Schemas = components["schemas"];

/** A phone's reads wait out a lost network; the window's kernel, and a plugin frame's host (`<label>.localhost`), are on this machine. */
export const networkMode = (at: Pick<Location, "hostname"> | undefined = globalThis.location): "always" | "online" =>
  onPhone(at) && !at?.hostname.endsWith(".localhost") ? "online" : "always";

export const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      // The wire says when a node moved; nothing here ages on a clock.
      staleTime: Infinity,
      retry: false,
      refetchOnWindowFocus: false,
      refetchOnReconnect: false,
      networkMode: networkMode(),
    },
  },
});

let link: "open" | "down" = "down";
const watching = new Set<() => void>();
let lastHeardAt: number | null = null;

function linked(state: "open" | "down"): void {
  if (link === state) return;
  link = state;
  for (const wake of watching) wake();
}

function notedHeard(at: number): void {
  lastHeardAt = at;
}

/** A read a frame made stale while it was in flight: `again` is the dirty mark, `next` lands with the read after the mark. */
const rereads = new Map<string, { again: boolean; next: Promise<void> }>();

/**
 * Reads `query` again after a frame moved it, settling when the first read begun after the frame has landed. A read in
 * flight lands (cancelling would throw its answer away), then one reread is chained; frames during either only mark it.
 */
function reread(query: Query): Promise<void> {
  const chained = rereads.get(query.queryHash);
  if (chained) {
    chained.again = true;
    // The next read's landing, not the chain's end: under steady frames the chain never ends.
    return chained.next;
  }
  const one = { queryKey: query.queryKey, exact: true };
  // A `paused` read is not out on the wire (a phone's, offline): invalidating it cancels nothing that would land.
  if (query.state.fetchStatus !== "fetching") return queryClient.invalidateQueries(one);
  let land = () => {};
  const chain = { again: true, next: new Promise<void>((resolve) => (land = resolve)) };
  rereads.set(query.queryHash, chain);
  void (async () => {
    try {
      await query.promise?.catch(() => {});
      // staleTime Infinity: TanStack's invalidated mark alone, set while a read is out, rereads nothing.
      while (chain.again) {
        chain.again = false;
        const landed = land;
        chain.next = new Promise<void>((resolve) => (land = resolve));
        await queryClient.invalidateQueries(one).finally(landed);
      }
    } finally {
      rereads.delete(query.queryHash);
      land();
    }
  })();
  return chain.next;
}

/** Every read whose path `match` takes, each reread once a read begun after this call lands. */
function rereadEach(match: (path: string) => boolean): Promise<void> {
  const hit = queryClient.getQueryCache().findAll({ predicate: (query) => match(String(query.queryKey[1] ?? "")) });
  return Promise.all(hit.map(reread)).then(() => {});
}

/** Every read in error whose path `skip` does not take, each reread once a read begun after this call lands. */
function rereadErrored(skip: (path: string) => boolean): Promise<void> {
  const hit = queryClient.getQueryCache().findAll({ predicate: (query) => query.state.status === "error" && !skip(String(query.queryKey[1] ?? "")) });
  return Promise.all(hit.map(reread)).then(() => {});
}

/** Every read the frame at `path` makes stale (every read, with none), each reread once a read begun after it lands. */
function stale(path: string | null): Promise<void> {
  return rereadEach((read) => path === null || covers(path, read));
}

type Hear = (event: string, data: { path?: string; err?: string; seq?: number }) => void;
const hearing = new Set<Hear>();

/** Every `changed`/`failed` frame of THE socket, one per path of an envelope with the envelope's `seq`, heard before the reads it makes stale refetch, and `lagged` at each loss. */
export function onFrame(hear: Hear): () => void {
  hearing.add(hear);
  return () => hearing.delete(hear);
}

/** One path of a `changed` envelope: `node` and `value` where the kernel carried that node's newest whole. */
type Entry = Schemas["PathChange"];

/** What a carried value lands as: the act layer puts its patches still out over it (`act.ts`). */
let landing: (node: string, value: unknown) => unknown = (_node, value) => value;
export function onCarried(land: typeof landing): void {
  landing = land;
}
/** Each node's last carried value still waiting out a read whose answer the cancel came too late for. */
const carrying = new Map<string, object>();

/**
 * `value`, the kernel's `node` at a frame after every one heard before it, in place of its read, with no fetch: a read
 * of it in flight is cancelled (it may answer older) and its owed reread is met, resolving whoever awaits it. Every
 * other read the frame at `path` moves (`covers`: aliases, ancestors) is reread as a path-only frame's would be.
 */
function carry(path: string, node: string, value: unknown): Promise<void> {
  const key = ["read", node];
  const query = queryClient.getQueryCache().find({ queryKey: key, exact: true });
  if (query) {
    const chained = rereads.get(query.queryHash);
    if (chained) chained.again = false;
    // A cancel reverts synchronously (query-core's `onCancel`), so the value set next is not reverted under it.
    void queryClient.cancelQueries({ queryKey: key, exact: true });
    queryClient.setQueryData(key, landing(node, value));
    const mine = {};
    carrying.set(node, mine);
    // Still fetching: its answer was in before the cancel, and `Query.fetch` lands it hops later; set the value again after.
    const late = query.state.fetchStatus === "fetching" ? query.promise : undefined;
    const again = () => {
      if (carrying.get(node) !== mine) return;
      carrying.delete(node);
      queryClient.setQueryData(key, landing(node, value));
    };
    if (late) late.then(again, again);
    else carrying.delete(node);
  }
  return rereadEach((read) => read !== node && covers(path, read));
}

/** The newest `seq` heard on THE socket: a chart verb's 200 names the frame carrying its change by it. */
let newest = 0;
/** The newest sequence number heard on the live stream. */
export const lastSeq = () => newest;
/**
 * Frames heard whose rereads are still out, in the order heard: the one carrying a seq is the first at or above it, and
 * those before it are envelopes the kernel may have sent the same change in (a node, then its undo apart).
 */
const out: { seq: number; landed: Promise<void> }[] = [];
/** Each `whenSeen` whose seq no frame heard yet reaches. */
const waiting: { seq: number; land: () => void }[] = [];

/**
 * Told each frame's seq (null: none) as it is heard, before any reread it begins, `loss` for `lagged` and `resync`, and
 * `moves`, whether it rereads or carries a read: the kernel may send an act's node in an envelope below its reply's seq (`act.ts`).
 */
let reaching: (seq: number | null, loss: boolean, moves: (read: string) => boolean) => void = () => {};
export function onReach(hook: typeof reaching): void {
  reaching = hook;
}

/**
 * The frame numbered `seq` (null: none) was heard, its rereads landing with `landed`; whoever waits on a seq it reaches,
 * or anyone at all after a `loss` (`lagged`, `resync`: it stands for every frame), is let go then, never at the frame alone.
 */
function reached(seq: number | null, landed: Promise<void>, loss = false): void {
  if (seq !== null) {
    newest = seq;
    const frame = { seq, landed };
    out.push(frame);
    const gone = () => void out.splice(out.indexOf(frame), 1);
    landed.then(gone, gone);
  }
  const through = upTo(out.length - 1, seq === null ? [landed] : []);
  for (const one of waiting.filter((one) => loss || (seq !== null && one.seq <= seq))) {
    waiting.splice(waiting.indexOf(one), 1);
    void through.then(one.land);
  }
}

/** Every reread begun by the frames heard up to `out[last]`, and `more`, landed or failed. */
const upTo = (last: number, more: Promise<void>[] = []): Promise<void> =>
  Promise.allSettled([...out.slice(0, last + 1).map((frame) => frame.landed), ...more]).then(() => {});

/**
 * Resolves once a frame numbered `seq` or above (a merged frame carries the newest it covers) has been heard and every
 * reread it and each frame heard before it began has landed: a verb's reply names its frame by `seq`, the frame alone
 * has not read the node yet, and the node may have come in an envelope below it.
 * The kernel's counter is one across reopens and boots from its start's Unix microsecond, so a seq from before a
 * reconnect is never above the one after; a reopen's `since` paths reach `hello`'s seq, and a loss reaches every seq.
 */
export function whenSeen(seq: number): Promise<void> {
  if (seq <= newest) {
    const at = out.findIndex((frame) => frame.seq >= seq);
    return at < 0 ? upTo(out.length - 1) : upTo(at);
  }
  return new Promise((land) => void waiting.push({ seq, land }));
}

/** One frame, as THE socket hears it, or `lagged`: whatever was framed while it was down is lost. */
export function heard(event: string, data: unknown): void {
  const raw = (data as { seq?: unknown } | null)?.seq;
  const seq = Number.isSafeInteger(raw) ? (raw as number) : null;
  reaching(seq, event === "lagged", moves(event, data));
  reached(seq, applied(event, data), event === "lagged");
}

/** The reads `applied` rereads or carries for the frame. */
function moves(event: string, data: unknown): (read: string) => boolean {
  if (event === "lagged") return () => true;
  if (event !== "changed" && event !== "failed") return () => false;
  const { paths, path } = data as { paths?: Entry[]; path?: string };
  if (event === "changed" && Array.isArray(paths)) return (read) => paths.some((entry) => entry.node === read || covers(entry.path, read));
  return (read) => typeof path === "string" && covers(path, read);
}

/** `heard`'s frame applied: the rereads it began, landing. */
function applied(event: string, data: unknown): Promise<void> {
  // A frame holds only the logins that changed: it lands on a read already answered (an updater's undefined sets nothing).
  if (event === "rate_limits") {
    const { logins } = data as Pick<Schemas["RateLimitsChanged"], "logins">;
    queryClient.setQueryData<LimitsNode>(["read", LIMITS], (held) => held && withLogins(held, logins));
    return Promise.resolve();
  }
  if (event === "lagged") {
    for (const hear of hearing) hear(event, {});
    return stale(null);
  }
  if (event !== "changed" && event !== "failed") return Promise.resolve();
  const { paths, seq } = data as Partial<Pick<Schemas["Envelope"], "paths" | "seq">>;
  if (event === "changed" && Array.isArray(paths)) {
    const landed = paths.map((entry) => {
      for (const hear of hearing) hear(event, { path: entry.path, seq });
      return entry.node !== undefined && "value" in entry ? carry(entry.path, entry.node, entry.value) : stale(entry.path);
    });
    return Promise.all(landed).then(() => {});
  }
  const frame = data as Partial<Pick<Schemas["Failure"], "path" | "err" | "seq">>;
  for (const hear of hearing) hear(event, frame);
  return frame.path ? stale(frame.path) : Promise.resolve();
}

/** The open `/ws/live` connection's name, its `hello`'s `client`: an indicator preview's lease is its own. */
let client: string | null = null;
export const liveClient = () => client;

/** THE `/ws/live` socket. Called once from `main.tsx`, never from an effect. `hidden`: a page that never shows, which
 * the kernel hears capture asks on but counts as no window. */
export function connect(hidden = false): void {
  openSocket("/ws/live", {
    frame: (header) => heard(header.type, header),
    heard: notedHeard,
    opened: (again, hello) => {
      client = typeof hello.client === "string" ? hello.client : null;
      linked("open");
      // A reopen's `since` is answered by the paths framed while it was down, or `resync` when the kernel lost them
      // (or is another run). Without either, the first open's reads predate the socket and a reopen's lost frames.
      const seq = Number.isSafeInteger(hello.seq) ? hello.seq : null;
      const loss = hello.resync === true || (again && !Array.isArray(hello.paths));
      const { paths } = hello;
      reaching(seq, loss, loss || !Array.isArray(paths) ? () => true : (read) => paths.some((path) => covers(String(path), read)));
      if (loss) return reached(seq, applied("lagged", {}), true);
      // A read that failed while down is in no frame's path, and nothing else reads it again.
      reached(
        seq,
        Array.isArray(paths)
          ? Promise.all([...paths.map((path) => applied("changed", { path: String(path) })), rereadErrored((read) => paths.some((path) => covers(String(path), read)))]).then(() => {})
          : stale(null),
      );
    },
    down: (terminal) => {
      linked("down");
      if (terminal) tokenRefused();
    },
  }, hidden ? { hidden: true } : {});
}

/** The small nodes a desk or page opens on: kept unread for good, so it draws at once and a stale one corrects itself. */
const LASTING = /^(desks|plugins|link\/forms|data\/(coverage|panels)|desk\/[^/]+\/(layouts?|chart(\/\d+)?\/view))$/;
const kept = (path: string | null) => (path !== null && LASTING.test(path) ? { gcTime: Infinity } : {});

/** `select` narrows the read: the caller renders again only when what it returns changes, not on every change of the node. */
export function useNode<P extends string, S = ReadAnswer<P>>(
  path: P | null,
  select?: (data: ReadAnswer<P>) => S,
): {
  data: S | undefined;
  error: Error | null;
  pending: boolean;
};
export function useNode<T, S = T>(
  path: string | null,
  select?: (data: T) => S,
): {
  data: S | undefined;
  error: Error | null;
  pending: boolean;
};
export function useNode<T, S = T>(
  path: string | null,
  select?: (data: T) => S,
): {
  data: S | undefined;
  error: Error | null;
  pending: boolean;
} {
  const answer = useQuery<T, Error, S>({
    queryKey: ["read", path],
    queryFn: ({ signal }) => read(path as string, signal) as Promise<T>,
    enabled: path !== null,
    select,
    ...kept(path),
  });
  return {
    data: answer.data,
    error: (answer.error as Error | null) ?? null,
    pending: path !== null && answer.isPending,
  };
}

/** `useNode` over many paths at once, one answer per path in order. */
export function useNodes<P extends string>(paths: P[]): { data: ReadAnswer<P> | undefined; error: Error | null }[];
export function useNodes<T>(paths: string[]): { data: T | undefined; error: Error | null }[];
export function useNodes<T>(paths: string[]): { data: T | undefined; error: Error | null }[] {
  return useQueries({
    queries: paths.map((path) => ({
      queryKey: ["read", path],
      queryFn: ({ signal }) => read(path, signal) as Promise<T>,
      ...kept(path),
    })),
  }).map((answer) => ({ data: answer.data, error: (answer.error as Error | null) ?? null }));
}

/** Resolves once every read the frame would have moved has been read again, begun after this call, and landed. */
export function invalidate(path: string): Promise<void> {
  return stale(path);
}

/** `invalidate` over the reads whose path `match` takes, and no other: a frame's also moves its ancestors (`covers`). */
export function rereadWhere(match: (path: string) => boolean): Promise<void> {
  return rereadEach(match);
}

/** `invalidate` over every read the page holds, as a reconnect does: a read in flight lands, then rereads. */
export function rereadAll(): Promise<void> {
  return stale(null);
}

const onConnection = (wake: () => void) => {
  watching.add(wake);
  return () => watching.delete(wake);
};

/** The page's own link to the kernel, not the venue's to the market. */
export function useConnection(): "open" | "down" {
  return useSyncExternalStore(
    onConnection,
    () => link,
    () => link,
  );
}

/** Unix ms of the last frame heard on `/ws/live` (including `beat`), or `null` before the first. */
export const lastHeard = (): number | null => lastHeardAt;

/** A figure read off the device is stale once the last frame is this old, though the socket is still open. */
export const FIGURES_STALE_MS = 15_000;

let heardShown: { at: number | null; stale: boolean } = { at: null, stale: false };
const heardNow = () => {
  const stale = lastHeardAt !== null && Date.now() - lastHeardAt >= FIGURES_STALE_MS;
  if (heardShown.at !== lastHeardAt || heardShown.stale !== stale) heardShown = { at: lastHeardAt, stale };
  return heardShown;
};

const everySecond = (wake: () => void) => {
  const each = setInterval(wake, 1000);
  return () => clearInterval(each);
};

/** `lastHeard()` and whether it is `FIGURES_STALE_MS` old, read once a second: a beat or a frame renders nothing of its own. */
export function useLastHeard(): { at: number | null; stale: boolean } {
  return useSyncExternalStore(
    everySecond,
    heardNow,
    heardNow,
  );
}
