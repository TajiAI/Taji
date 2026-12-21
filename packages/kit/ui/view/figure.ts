const MINUS = "−"; // U+2212, never a hyphen

const NUMBER = new Intl.NumberFormat("en-US", { maximumFractionDigits: 8, signDisplay: "negative" });

/** A number as the parts print it: grouped, up to 8 decimals, `−` before a negative one, never `−0`. */
export const numberText = (n: number) => (Number.isFinite(n) ? NUMBER.format(n).replace("-", MINUS) : "—");

export type Direction = "up" | "down" | "flat";

/** The words before a figure, its sign (a currency may stand between: `-$1.20`), and the figure. */
const SIGNED = /^([^\d.]*?)([+\-−]?)(\s*(?:[A-Z]{0,3}\p{Sc})?\s*)((?:\d[\d,]*)?\.?\d+)/u;

/** A change's words and direction, both off its first figure: `-` and `−` alike are down, a figure that prints as zero is
 *  flat and loses its sign, a rise shows its `+`. */
export function changeOf(delta: number | string): { text: string; direction: Direction } {
  const said = typeof delta === "number" ? numberText(delta) : delta.trim();
  const found = SIGNED.exec(said);
  if (!found) return { text: said, direction: "flat" };
  const [all, before, sign, currency, figure] = found;
  const zero = !/[1-9]/.test(figure!);
  const down = sign === "-" || sign === MINUS;
  return { text: `${before}${zero ? "" : down ? MINUS : "+"}${currency}${figure}${said.slice(all.length)}`, direction: zero ? "flat" : down ? "down" : "up" };
}
