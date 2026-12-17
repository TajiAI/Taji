// The link's truth for the page (`@taji/kit/state/link`): the one socket's state, its last frame read once a second, and
// whether the phone itself is online (the desktop window's kernel is on its machine: its link has no offline).
import { useMemo, useSyncExternalStore, type ReactNode } from "react";
import { useConnection, useDisplayTz } from "@taji/plugin";
import { useLastHeard } from "@taji/plugin/host";
import { LinkNow, type Link } from "@taji/kit/state/link";
import { clockIn } from "@taji/kit/state/time";

const onOnline = (told: () => void) => {
  addEventListener("online", told);
  addEventListener("offline", told);
  return () => {
    removeEventListener("online", told);
    removeEventListener("offline", told);
  };
};

export default function Linked({ window, children }: { window: boolean; children: ReactNode }) {
  const open = useConnection() === "open";
  const online = useSyncExternalStore(onOnline, () => navigator.onLine, () => true);
  const { at, stale } = useLastHeard();
  const zone = useDisplayTz();
  const state: Link["state"] = open ? "on" : online || window ? "off" : "nonet";
  // Words only a down or stale link shows: on a fresh one each new minute would render every reader, a chart pane among them.
  const heard = at === null || (state === "on" && !stale) ? null : clockIn(zone)(at);
  const link = useMemo(() => ({ state, heard, stale, window }), [state, heard, stale, window]);
  return <LinkNow.Provider value={link}>{children}</LinkNow.Provider>;
}
