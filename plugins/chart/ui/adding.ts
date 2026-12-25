// An indicator's add, whichever surface asks (the Indicators dialog, the favourites, a pick on the chart, the phone's sheet):
// it says it is adding from the press, posts nothing again before the kernel answers, then says it was added, or the refusal.
import { useSyncExternalStore } from "react";
import { act, sayRefused, verb } from "@taji/plugin";
import { sayNote, type Post } from "@taji/plugin/window";

/** An add unanswered this long is a refusal, so its row can be pressed again: `act`'s own limit. */
const ANSWER_MS = 10_000;

type Adds = ReadonlyMap<string, "adding" | "added">;
let adds: Adds = new Map();
const heard = new Set<() => void>();
const hear = (one: () => void) => (heard.add(one), () => void heard.delete(one));
const now = () => adds;
const set = (next: Adds) => {
  adds = next;
  heard.forEach((one) => one());
};

const keyOf = (chart: string, id: string) => `${chart}|${id}`;

/** How `chart`'s adds stand, by catalog id: out, or answered since the last `forgetAdded`. */
export const useAdds = (chart: string) => {
  const held = useSyncExternalStore(hear, now, now);
  return (id: string) => held.get(keyOf(chart, id));
};

/** Whether `chart`'s add of `id` awaits the kernel. */
export const adding = (chart: string, id: string) => adds.get(keyOf(chart, id)) === "adding";

export const forgetAdded = () => set(new Map([...adds].filter(([, state]) => state === "adding")));

/** Posts `row`'s add to `chart`, unless one is out; whether the kernel added it, null for a repeat. */
export async function addOnce(chart: string, row: { id: string; title: string }, post: Post): Promise<boolean | null> {
  if (adding(chart, row.id)) return null;
  const key = keyOf(chart, row.id);
  set(new Map(adds).set(key, "adding"));
  sayNote(`Adding ${row.title}…`);
  const answer = await (post.patches ? act(post.path, post.body, post.patches) : verb(post.path, post.body, AbortSignal.timeout(ANSWER_MS)));
  const added = answer.status === 200;
  const next = new Map(adds);
  if (added) next.set(key, "added");
  else next.delete(key);
  set(next);
  if (added) sayNote(`Added ${row.title}`);
  else sayRefused(answer.body);
  return added;
}
