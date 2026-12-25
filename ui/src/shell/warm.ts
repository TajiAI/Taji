// The late bodies (`late`) loaded before they are asked for, so the first open is as quick as the second: every one while the
// page is idle once the desk is drawn, and at once the one whose row the pointer or the focus lands on.
import { useEffect } from "react";
import { panes, warmLate } from "@taji/plugin/host";

type Load = () => Promise<void>;

/** The rows that open a late body, by `data-eid`: a page's in the account menu and the phone's More, a pane's in the dock and the gallery. */
const ROWS = ["side.account.", "ph.more.", "dock.app.", "gallery.card."];
const ROW = ROWS.map((row) => `[data-eid^="${row}"]`).join(",");

/** The load of the body `eid`'s row opens; none where the row opens no late one. */
export function loadOf(eid: string, pages: Record<string, Load>): Load | undefined {
  const row = ROWS.find((one) => eid.startsWith(one));
  if (!row) return undefined;
  const word = eid.slice(row.length);
  if (row === "side.account." || row === "ph.more.") return pages[word.split(".")[0]!];
  // A row's own parts (`dock.app.<kind>.menu`) stand for it.
  const body = panes().find((pane) => word === pane.kind || word.startsWith(`${pane.kind}.`))?.Body as { load?: Load } | undefined;
  return body?.load;
}

/** `pages` are the shell's own late pages by their row's word, one object for the window's life; `drawn` once the first desk is. */
export function useWarm(pages: Record<string, Load>, drawn: boolean): void {
  useEffect(() => (drawn ? warmLate() : undefined), [drawn]);
  useEffect(() => {
    // On the document: a menu's rows are portalled out of the frame.
    const warm = ({ target }: Event) => {
      const eid = target instanceof Element ? target.closest(ROW)?.getAttribute("data-eid") : null;
      if (eid) void loadOf(eid, pages)?.();
    };
    document.addEventListener("pointerover", warm, { passive: true });
    document.addEventListener("focusin", warm);
    return () => {
      document.removeEventListener("pointerover", warm);
      document.removeEventListener("focusin", warm);
    };
  }, [pages]);
}
