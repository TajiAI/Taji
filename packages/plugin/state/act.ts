// The user's act, shown before the kernel hears it: each patch writes its field into the cache before the post
// leaves; a refusal restores only a field this act still owns and has the key read again once no later act on it is
// pending. The ack is the kernel's push: a 200 naming a `seq` holds each patch until the frame at or above it is heard
// (`onReach`, before the frame's rereads begin, so its reread and its carried value are the kernel's answer), or until
// `ACK_MS` says the frame was lost and the key is read again; a 200 with none (a verb that names no frame) is the ack
// itself. Until the ack a read cannot be known to hold the act, so a patch is applied again to each read landing before
// it, and to each node a frame carries; one begun after it is the kernel's answer, and a read that began after the
// frame but landed masked before the 200 named it is read again, as is a key the acking frame does not move (a chart
// verb's reply names its undo frame, its node's sometimes sent an envelope before).
import { hashKey } from "@tanstack/react-query";
import { invalidate, lastSeq, onCarried, onReach, queryClient, rereadWhere } from "./store";
import { verbWithin } from "./wire";

/**
 * One field of the read `["read", key]` this act writes. `apply` takes the node as the cache holds it (undefined when
 * unread) and returns it patched, a new object, or the same object to leave the key alone; `field` is the path of what
 * it wrote, the one thing a refusal may restore (`[]` the whole node).
 */
export type Patch = { key: string; field: string[]; apply: (prior: unknown) => unknown };

/** How long a post may go unanswered before its act rolls back and frees its keys' next post: `IndicatorSettings`' `ANSWER_MS`. */
const ANSWER_MS = 10_000;
/**
 * How long a patch waits, after a 200 naming a `seq`, for the frame at or above it before it is let go and its key read
 * again, as a `lagged` lets it go: the kernel sends the frame in the turn that answers the verb
 * (`/ws/live` drains every 16 ms), so a frame not heard 2 s after its 200 was lost, not slow. A late frame after it only reads the key once more.
 */
export const ACK_MS = 2_000;
/** Each key's last act, which its next post waits on: the wire is one connection per request, so two in flight are not ordered. */
const chains = new Map<string, Promise<unknown>>();
/** The act that last wrote each `[key, ...field]`: a refusal restores a field only while its own act still owns it. */
const owners = new Map<string, object>();
/** Keys a refused act left to be read again by the last act chained on them: an earlier reread would wipe their patches. */
const owed = new Set<string>();

/**
 * A patch a read begun before its act's ack cannot know: `settled` the ack's stamp, null until it; `masked` the start
 * of the newest read or carried value it was applied over while unsettled.
 */
type Live = { apply: (prior: unknown) => unknown; settled: number | null; masked?: number };
/** Each key's live patches, in the order written: a later act's applies last. */
const live = new Map<string, Live[]>();
/** One clock for each read's start and each act's ack. */
let clock = 0;
/** Each read out now: the clock at its start. */
const began = new Map<string, number>();

queryClient.getQueryCache().subscribe((event) => {
  if (event.type !== "updated" || event.query.queryKey[0] !== "read") return;
  const { query, action } = event;
  if (action.type === "fetch") return void began.set(query.queryHash, ++clock);
  if (action.type === "error") return void began.delete(query.queryHash);
  // A manual success is `setQueryData`, this listener's own write included.
  if (action.type !== "success" || action.manual) return;
  const start = began.get(query.queryHash) ?? 0;
  began.delete(query.queryHash);
  const landed = query.state.data;
  const next = over(String(query.queryKey[1]), start, landed);
  // Inside the landing's own notify batch, so no render holds the read without the patch.
  if (next !== landed) queryClient.setQueryData(query.queryKey, next);
});

// A value the kernel carried in a frame lands as a read begun as it arrives.
onCarried((key, value) => over(key, ++clock, value));

/** Acts whose post is out with a patch: while any is, each frame heard is marked, since its 200 may name one heard before it. */
let posting = 0;
/** Each seq heard while `posting`, at the clock it was heard, with the reads its frame moves. */
const marks: { seq: number; at: number; moves: (read: string) => boolean }[] = [];
/** Patches whose 200 named a seq no frame heard yet reaches. */
const awaiting: { seq: number; key: string; kept: Live }[] = [];

// Stamped before the frame's rereads begin and before its carried values land, so they drop the patch. A frame that
// does not move the patch's key (its node went in an envelope below the reply's seq) leaves the key to be read again.
onReach((seq, loss, moves) => {
  const now = ++clock;
  if (posting > 0 && seq !== null) marks.push({ seq, at: now, moves });
  const again = new Set<string>();
  for (const one of awaiting.filter((one) => loss || (seq !== null && one.seq <= seq))) {
    awaiting.splice(awaiting.indexOf(one), 1);
    one.kept.settled = now;
    if (!moves(one.key)) again.add(one.key);
  }
  for (const key of again) void rereadWhere((read) => read === key);
});

/** `held`'s patches still waiting on their frame let go, as a loss lets them go, and their keys read again. */
function lost(held: typeof awaiting): void {
  const now = ++clock;
  const again = new Set<string>();
  for (const one of held) {
    const at = awaiting.indexOf(one);
    if (at < 0) continue;
    awaiting.splice(at, 1);
    one.kept.settled = now;
    again.add(one.key);
  }
  for (const key of again) void rereadWhere((read) => read === key);
}

/** `node`, landed in `key`'s read begun at `start`, with every patch it cannot know over it. */
function over(key: string, start: number, node: unknown): unknown {
  const held = live.get(key);
  if (!held) return node;
  // Begun after a patch's ack, the read holds the kernel's answer to it, and the patch is done.
  const owed = held.filter((one) => one.settled === null || start < one.settled);
  if (owed.length) live.set(key, owed);
  else live.delete(key);
  for (const one of owed) if (one.settled === null) one.masked = Math.max(one.masked ?? 0, start);
  return owed.reduce((prior, one) => one.apply(prior), node);
}

function hear(key: string, one: Live): void {
  live.set(key, [...(live.get(key) ?? []), one]);
}

/** `apply`, a write the reply to an act made in `key`'s read, applied again to any read of it begun before now that lands later. */
export function written(key: string, apply: (prior: unknown) => unknown): void {
  hear(key, { apply, settled: ++clock });
}

const at = (node: unknown, field: string[]): unknown =>
  field.reduce<unknown>((on, step) => (on !== null && typeof on === "object" ? (on as Record<string, unknown>)[step] : undefined), node);

/** `node` with `value` at `field`, every object on the way copied; undefined removes the field. */
function put(node: unknown, field: string[], value: unknown): unknown {
  if (field.length === 0) return value;
  const [step, ...rest] = field as [string, ...string[]];
  const base = node !== null && typeof node === "object" ? (node as Record<string, unknown>) : {};
  const next: Record<string, unknown> = Array.isArray(base) ? ([...base] as unknown as Record<string, unknown>) : { ...base };
  const below = put(base[step], rest, value);
  if (below === undefined) delete next[step];
  else next[step] = below;
  return next;
}

/**
 * Posts `path` once every earlier act on its keys has settled, with `patches` in the cache from this call on; `answerMs`
 * unanswered is a refusal, and a 200's frame unheard `ackMs` after it a loss.
 */
export function act(path: string, body: unknown, patches: Patch[], answerMs = ANSWER_MS, ackMs = ACK_MS): Promise<{ status: number; body: unknown }> {
  const token = {};
  const wrote = patches.flatMap(({ key, field, apply }) => {
    const prior = queryClient.getQueryData(["read", key]);
    const next = apply(prior);
    if (next === prior) return [];
    queryClient.setQueryData(["read", key], next);
    const owner = hashKey([key, ...field]);
    owners.set(owner, token);
    const kept: Live = { apply, settled: null };
    hear(key, kept);
    return [{ key, field, owner, kept, was: at(prior, field), now: hashKey([at(next, field)]) }];
  });
  const keys = [...new Set(patches.map((one) => one.key))];
  if (wrote.length) posting += 1;
  const done: Promise<{ status: number; body: unknown }> = Promise.all(keys.map((key) => chains.get(key)))
    .then(() => verbWithin(path, body, answerMs))
    .catch((error: unknown) => ({ status: 0, body: { error: "no_answer", reason: String(error) } }))
    .then((answer) => {
      const raw = (answer.body as { seq?: unknown } | null)?.seq;
      const seq = answer.status === 200 && Number.isSafeInteger(raw) ? (raw as number) : null;
      // Its frame heard already: settled as of it. Not yet: held past the 200 until it is (`onReach`).
      const mark = seq === null ? undefined : marks.find((one) => one.seq >= seq);
      const stamp = seq === null || mark || seq <= lastSeq() ? (mark?.at ?? ++clock) : null;
      const again = new Set<string>();
      const held: (typeof awaiting)[number][] = [];
      for (const one of wrote) {
        if (answer.status !== 200) live.set(one.key, (live.get(one.key) ?? []).filter((other) => other !== one.kept));
        else if (stamp === null) held.push({ seq: seq as number, key: one.key, kept: one.kept });
        else {
          one.kept.settled = stamp;
          // The frame's reread landed under the patch before this 200 named the frame, or the frame never read the
          // key (its node came in an envelope below it): the kernel's answer is unseen.
          if (seq !== null && (!mark || !mark.moves(one.key) || (one.kept.masked ?? -1) >= stamp)) again.add(one.key);
        }
        if (owners.get(one.owner) !== token) continue;
        owners.delete(one.owner);
        if (answer.status === 200) continue;
        const query = ["read", one.key];
        const current = queryClient.getQueryData(query);
        // A push's refetch replaces the node object, and may have written the field itself: compare what it holds.
        if (hashKey([at(current, one.field)]) !== one.now) continue;
        // `setQueryData` ignores an undefined: a node this act made from nothing goes.
        if (one.field.length === 0 && one.was === undefined) queryClient.removeQueries({ queryKey: query, exact: true });
        else queryClient.setQueryData(query, put(current, one.field, one.was));
      }
      if (held.length) {
        awaiting.push(...held);
        setTimeout(() => lost(held), ackMs); // Never cleared: once `onReach` settles them, `lost` finds none awaiting.
      }
      if (answer.status !== 200) for (const one of wrote) owed.add(one.key);
      for (const key of again) void rereadWhere((read) => read === key);
      if (wrote.length && --posting === 0) marks.length = 0;
      for (const key of keys) {
        if (chains.get(key) !== done) continue;
        chains.delete(key);
        if (owed.delete(key)) void invalidate(key);
      }
      return answer;
    });
  for (const key of keys) chains.set(key, done);
  return done;
}
