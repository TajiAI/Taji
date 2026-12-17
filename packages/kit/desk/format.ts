/** Authors by glyph, never by hue. */
export function authorGlyph(author: string): string {
  if (author.startsWith("seat:")) return "▲";
  // A kernel watch is neither the agent nor a seat.
  if (author.startsWith("watch:")) return "◎";
  return author === "user" ? "●" : "◆";
}
