/** The words of each element `selector` matches in server-rendered `markup`, in order, entities as written. */
export function texts(markup: string, selector: string): string[] {
  const found: string[] = [];
  new HTMLRewriter()
    .on(selector, {
      element: () => void found.push(""),
      text: (piece) => void (found[found.length - 1] += piece.text),
    })
    .transform(markup);
  return found;
}
