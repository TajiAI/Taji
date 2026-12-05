/** Bidi controls reorder how text reads without changing what it is (Trojan Source); a card the user approves from draws them as markers. */
const BIDI = /[؜‎‏‪-‮⁦-⁩]/gu;

export const showBidi = (text: string) => text.replace(BIDI, (mark) => `‹U+${mark.codePointAt(0)!.toString(16).toUpperCase().padStart(4, "0")}›`);

/** One line under shown text that carried a control; nothing when it carried none. */
export function BidiNote({ text, className }: { text: string; className?: string }) {
  return text.search(BIDI) >= 0 ? <p className={className}>Hidden text-direction characters are shown as ‹U+…›.</p> : null;
}
