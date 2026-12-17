// What a pane drew, as the capture read's text ask answers it (`GET /read/ui/capture?pane=<id>&as=text`): its element's
// `innerText` and the visible `aria-label`s, which carry `Chart`'s values. The frame reads it of its own root; the host
// runs the frame's answer through `capped` again in its own realm, since a pane can patch what the frame's cut relies on.

/** A pane's text, its labels in document order, and whether either was cut or a member dropped. */
export type Rendered = { text: string; labels: string[]; truncated: boolean };

/** The most of `text`, in bytes of UTF-8. */
export const TEXT_BYTES = 64 * 1024;
/** The most labels, and the most characters of one. */
export const LABELS = 2000;
export const LABEL_CHARS = 200;

const encoder = new TextEncoder();

/** `value` held to `Rendered`'s shape and caps: a `text` that is no string and a label that is none are dropped, `text` is cut at
 *  `TEXT_BYTES` on a character's edge, the strings of `labels` at `LABELS`, each at `LABEL_CHARS`. `truncated` is set by any of these, or when
 *  `value` says so already. */
export function capped(value: unknown): Rendered {
  const { text, labels, truncated: was } = (typeof value === "object" && value !== null ? value : {}) as Record<string, unknown>;
  let truncated = was === true || typeof value !== "object" || value === null;
  let kept = "";
  if (typeof text === "string") {
    const { read } = encoder.encodeInto(text, new Uint8Array(TEXT_BYTES));
    kept = text.slice(0, read);
    truncated ||= read < text.length;
  } else truncated ||= text !== undefined;
  const all: unknown[] = Array.isArray(labels) ? labels : [];
  const strings = all.filter((label): label is string => typeof label === "string");
  truncated ||= (labels !== undefined && !Array.isArray(labels)) || strings.length < all.length || strings.length > LABELS;
  const cut = strings.slice(0, LABELS).map((label) => {
    if (label.length <= LABEL_CHARS) return label;
    const chars = [...label];
    if (chars.length <= LABEL_CHARS) return label;
    truncated = true;
    return chars.slice(0, LABEL_CHARS).join("");
  });
  return { text: kept, labels: cut, truncated };
}

/** What `root` draws: its `innerText` (a table reads a line a row, a tab between cells) and the `aria-label` of each element at or
 *  under it that `checkVisibility()` passes, `capped`. */
export function renderedOf(root: HTMLElement): Rendered {
  const named = [...(root.matches("[aria-label]") ? [root] : []), ...root.querySelectorAll("[aria-label]")];
  return capped({ text: root.innerText, labels: named.filter((el) => el.checkVisibility()).map((el) => el.getAttribute("aria-label")) });
}
