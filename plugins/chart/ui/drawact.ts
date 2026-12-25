// A drawing's own acts through `state/act.ts`: the cache holds what the user did before the kernel answers. A move
// patches the body's anchors before its post, a restyle its style and a relabel its label, and the kernel's push of the
// body replaces them. A new drawing has no id until the reply names it, so the pane shows it as a ghost meanwhile
// (`Pane.tsx` `pending`); the reply writes its row and a body composed as the kernel seats them, then reads the
// kernel's (its frame usually lands before the reply).
import { notifyManager } from "@tanstack/react-query";
import { ACK_MS, act, invalidate, rereadWhere, schedule, whenSeen, written } from "@taji/plugin";
import { queryClient, send, type Post } from "@taji/plugin/window";
import { WIDTHS, annotations, type DrawnObject, type ObjectBody, type ObjectRow } from "./objects";
import { relabel, restyle, type Anchors, type Style } from "./acts";

/** What `add_annotation` takes (`acts.ts`' adds). */
type Added = { primitive: { kind: string; payload?: unknown }; style: Record<string, unknown>; scope?: unknown; label?: string | null };

const body = (key: string) => queryClient.getQueryData<ObjectBody>(["read", key]);

/**
 * The kernel's `style` for a posted one (fixture `desk-drawing.json`): `#RRGGBB[AA]` as one packed 0xAARRGGBB integer,
 * a width word as its pixels; anything else as posted.
 */
function seatedStyle(style: Record<string, unknown>): Record<string, unknown> {
  const hex = typeof style.color === "string" ? /^#([0-9a-f]{6})([0-9a-f]{2})?$/i.exec(style.color) : null;
  const width = typeof style.width === "string" ? (WIDTHS as Record<string, number>)[style.width] : undefined;
  return {
    ...style,
    ...(hex ? { color: ((parseInt(hex[2] ?? "ff", 16) << 24) | parseInt(hex[1]!, 16)) >>> 0 } : {}),
    ...(width === undefined ? {} : { width }),
  };
}

/** The body the kernel reads back for `added` posted on `deskId`'s chart, its paint order `z` (`desk-drawing.json`'s fields). */
export function seated(added: Added, id: string, deskId: string, z: number): ObjectBody & Record<string, unknown> {
  return {
    id,
    label: added.label ?? null,
    locked: false,
    primitive: added.primitive as ObjectBody["primitive"],
    scope: (added.scope ?? { kind: "desk" }) as ObjectBody["scope"],
    source: { desk_id: deskId, owner: "user" },
    style: seatedStyle(added.style) as ObjectBody["style"],
    visible: true,
    z_index: z,
  };
}

/** One past the highest paint order of the chart's drawings the cache holds, the first at 0: the kernel's for a new one (`agent_dispatch.rs`). */
export function nextZ(chart: string): number {
  const rows = annotations(queryClient.getQueryData<ObjectRow[]>(["read", `${chart}/objects`]) ?? []);
  const zs = rows.map((row) => body(`${chart}/objects/${row.id}`)?.z_index ?? 0);
  return zs.length ? Math.max(...zs) + 1 : 0;
}

/**
 * Posts a new drawing behind any act on the chart's list; on the 200 the cache holds its row and body unless the
 * kernel's push already put them there, a composed body then read again; on a refusal the list is read again.
 * Answers the new id and the `seq` of the frame carrying it (0 when the reply names none), or null.
 */
export async function placeDrawing(chart: string, deskId: string, post: Post): Promise<{ id: string; seq: number } | null> {
  const list = `${chart}/objects`;
  // Writes nothing: the id is the reply's. It orders this post after the list's earlier acts, so each `nextZ` sees the last.
  const answer = await act(post.path, post.body, [{ key: list, field: [], apply: (prior) => prior }]);
  const node = (answer.body as { node?: string } | null)?.node;
  if (answer.status !== 200 || !node) {
    void invalidate(list);
    return null;
  }
  const id = node.split("/").at(-1)!;
  const added = post.body as Added;
  const composed = body(`${list}/${id}`) === undefined;
  const row = (rows: ObjectRow[] | undefined) => (rows === undefined || rows.some((one) => one.id === id) ? rows : [...rows, { id, kind: added.primitive.kind, node }]);
  // One notification, so no render holds the row without its body: the body lands first.
  notifyManager.batch(() => {
    if (composed) queryClient.setQueryData(["read", `${list}/${id}`], seated(added, id, deskId, nextZ(chart)));
    queryClient.setQueryData<ObjectRow[]>(["read", list], row);
  });
  // A list read out since before the add would land without it.
  written(list, row as (prior: unknown) => unknown);
  // The kernel's frame beat this reply, so no frame is left to read its body (decimal prices, its z): read it here,
  // at once if observed, else when the pane first observes it.
  if (composed) void rereadWhere((path) => path === `${list}/${id}`);
  return { id, seq: seqOf(answer.body) };
}

/** The `seq` a chart verb's 200 names, of the last frame its change sent; 0 when it names none: the 200 is then its ack. */
export const seqOf = (body: unknown): number => {
  const seq = (body as { seq?: unknown } | null)?.seq;
  return typeof seq === "number" ? seq : 0;
};

/**
 * A drawing the pane draws itself until the cache's does and its act is acked: `id` null until a new one's reply names
 * it; `was` the body a move left, absent for a new one; `at` the symbol and interval it was drawn on; `owed` while the
 * act's ack has not landed (`acked`).
 */
export type Pending = { cid: string; at: string; shape: DrawnObject; id: string | null; was?: ObjectBody; owed?: true };

/**
 * The ghosts still owed, `held` itself when none goes: one goes once its ack has landed and the body the pane renders
 * for its id is no longer the one it had when acted on (none for a new drawing), never before, else a frame shows
 * neither; one drawn on another symbol or interval goes.
 */
export function stillOwed(held: Pending[], at: string, bodyOf: (id: string) => ObjectBody | undefined): Pending[] {
  const kept = held.filter((one) => one.at === at && (one.id === null || one.owed || bodyOf(one.id) === one.was));
  return kept.length === held.length ? held : kept;
}

/** `held` with the ghosts `gone` picks no longer owed an ack, `held` itself when none is: `stillOwed` drops them once their body renders. */
export function acked(held: Pending[], gone: (one: Pending) => boolean): Pending[] {
  if (!held.some((one) => one.owed && gone(one))) return held;
  return held.map((one) => (one.owed && gone(one) ? { cid: one.cid, at: one.at, shape: one.shape, id: one.id, ...(one.was ? { was: one.was } : {}) } : one));
}

/**
 * Runs `ack` in the act lane's next frame once the kernel's push of frame `seq` and the rereads it began have settled
 * (`whenSeen`), at once for a 200 naming no frame (`seq` 0), or once `ackMs` says the frame was lost (`act.ts` reads the
 * body again then): the push is a drawing act's ack. Nothing orders it after TanStack's notify of those rereads, so
 * `ack` marks (`acked`) and the pane's render drops (`stillOwed`).
 */
export function onAck(seq: number, ack: () => void, ackMs = ACK_MS): Promise<void> {
  if (seq === 0) return Promise.resolve().then(() => schedule("act", ack));
  let timer: ReturnType<typeof setTimeout> | undefined;
  const lost = new Promise<void>((resolve) => (timer = setTimeout(resolve, ackMs)));
  return Promise.race([whenSeen(seq), lost]).then(() => {
    clearTimeout(timer);
    schedule("act", ack);
  });
}

/** Removes drawing `id` (`post` its `delete_object`): its row leaves the chart's list before the post, and a refusal, said (`send`), puts it back. */
export function deleteDrawing(chart: string, id: string, post: Post): Promise<{ status: number; body: unknown }> {
  return send({
    ...post,
    patches: [
      {
        key: `${chart}/objects`,
        field: [],
        apply: (prior) => {
          const rows = prior as ObjectRow[] | undefined;
          return rows?.some((row) => row.id === id) ? rows.filter((row) => row.id !== id) : prior;
        },
      },
    ],
  });
}

/** `post` (a `set_anchors` of drawing `id`) with the body's anchors moved to `anchors` first, the rest of its payload kept as the kernel keeps it. */
export function moveDrawing(chart: string, id: string, anchors: Anchors, post: Post): Promise<{ status: number; body: unknown }> {
  return act(post.path, post.body, [
    {
      key: `${chart}/objects/${id}`,
      field: ["primitive", "payload"],
      apply: (prior) => {
        const was = prior as ObjectBody | undefined;
        if (!was?.primitive) return prior;
        return { ...was, primitive: { ...was.primitive, payload: { ...was.primitive.payload, ...anchors.payload } } };
      },
    },
  ]);
}

/**
 * Restyles drawing `id` to `style` (its `update_annotation`): the body wears it, as the kernel seats it, before the post.
 * A style the kernel takes replaces the whole; one sent without `text` keeps the body's (`agent_dispatch.rs`).
 */
export function restyleDrawing(chart: string, id: string, style: Style): Promise<{ status: number; body: unknown }> {
  const post = restyle(chart, id, style);
  return act(post.path, post.body, [
    {
      key: `${chart}/objects/${id}`,
      field: ["style"],
      apply: (prior) => {
        const was = prior as ObjectBody | undefined;
        if (!was?.primitive) return prior;
        const text = style.text ?? was.style?.text;
        return { ...was, style: { ...seatedStyle(style), ...(text ? { text } : {}) } };
      },
    },
  ]);
}

/** Sets text drawing `id`'s words to `label` (its `update_annotation`): the body says them before the post. */
export function relabelDrawing(chart: string, id: string, label: string): Promise<{ status: number; body: unknown }> {
  const post = relabel(chart, id, label);
  return act(post.path, post.body, [
    {
      key: `${chart}/objects/${id}`,
      field: ["label"],
      apply: (prior) => {
        const was = prior as ObjectBody | undefined;
        return was?.primitive ? { ...was, label } : prior;
      },
    },
  ]);
}
