// An alert's fire and an act parked for approval told to the OS: the page toasts the one (`plugins/chart/ui/toasts.tsx`) and
// draws the other's card (`ui/src/shell/Approvals.tsx`) while the window has focus, so this speaks only when it has not.
export type Watch = {
  id: string;
  /** An item, `equity:AAPL`. */
  symbol?: string;
  message: string;
  notify: { toast: boolean };
  fires?: { at_utc: number; muted?: boolean }[];
};

/** `seen`'s mark of each alert: the newest fire told or passed over. */
export type Seen = Map<string, number>;

/** Marks every fire on `rows` as passed over, so only later ones are told. */
export function baseline(rows: Watch[], seen: Seen): void {
  for (const row of rows) seen.set(row.id, Math.max(0, ...(row.fires ?? []).map((fire) => fire.at_utc)));
}

/**
 * The notifications for `row`'s fires past its mark in `seen`, which moves past them: one per unmuted fire of an
 * alert that asks for a toast, none while the window `focused` shows it. The message is the alert's own words, data.
 */
export function posts(row: Watch, seen: Seen, focused: boolean): { title: string; body: string }[] {
  const mark = seen.get(row.id) ?? 0;
  const fresh = (row.fires ?? []).filter((fire) => fire.at_utc > mark);
  if (fresh.length === 0) return [];
  seen.set(row.id, Math.max(...fresh.map((fire) => fire.at_utc)));
  if (focused || !row.notify.toast) return [];
  return fresh.filter((fire) => !fire.muted).map(() => ({ title: row.symbol ? `Alert on ${row.symbol.slice(row.symbol.indexOf(":") + 1)}` : "Alert", body: row.message }));
}

/** The notification for an act parked for your approval, `title` its `events` row's, as a linked channel previews it; none while the window `focused` shows its card. */
export const parked = (title: string, focused: boolean): { title: string; body: string }[] => (focused ? [] : [{ title: "Waiting for your approval", body: title }]);

const WATCH = /^desk\/([0-9a-f-]{36})\/watches\/([0-9a-f-]{36})$/;

/** The alert a `changed` path names, `[desk, id]`; null for any other path. */
export function watched(path: string): [string, string] | null {
  const hit = WATCH.exec(path);
  return hit ? [hit[1] as string, hit[2] as string] : null;
}

/**
 * The alerts a reopened socket's `hello`, or a `lagged`, says may have fired unheard: every Desk's when it asks for
 * a reread (a resync, a lag), else each one among the paths changed since the last `seq` heard.
 */
export function missed(hello: { paths?: string[]; reread: boolean }): "all" | [string, string][] {
  if (hello.reread) return "all";
  return (hello.paths ?? []).flatMap((path) => {
    const hit = watched(path);
    return hit ? [hit] : [];
  });
}
