// The landing film's mark over the stock window (`main.ts`): chapter 3's chart head names its levels' source. The quiet skin is the film layer's (`film/index.tsx`).
import { print } from "../site";
import { CHART } from "../siteLevels";
import "./site.css";

const el = (tag: string, className: string, text: string, eid?: string) => {
  const one = document.createElement(tag);
  one.className = className;
  one.textContent = text;
  if (eid) one.dataset.eid = eid;
  return one;
};

/** NQ day trading's chart (`siteLevels.ts`) wears its levels' source, . */
function levelsSource() {
  const head = document.querySelector(`.pane[data-pane-id="${CHART}"] [data-eid="pane.head"]`);
  if (!head || head.querySelector(".site-from")) return;
  head.querySelector('[data-eid="pane.tools"]')?.before(el("span", "site-from site-warn", "levels from NQ options", "site.from"));
}

/** Chapter 3's chart wears its levels' source, again whenever the head is drawn anew. */
export function levels() {
  levelsSource();
  new MutationObserver(levelsSource).observe(document.body, { childList: true, subtree: true });
}

/** `__flowPrint()`, for the film: one more option print atop Flow, five seconds after the newest, which the pane rereads. */
export function printable() {
  const w = window as unknown as { __tree: Record<string, { rows: Record<string, unknown>[] }>; __push: (event: string, data: unknown) => void; __flowPrint: () => void };
  w.__flowPrint = () => {
    const node = w.__tree["get/option_flow"]!;
    w.__tree["get/option_flow"] = { ...node, rows: [print(Number(node.rows[0]?.ts_utc ?? 0) + 5, node.rows.length), ...node.rows] };
    w.__push("changed", { path: "get/option_flow" });
  };
}
