/** The words of `markup`, entities as written: the HTML parser drops every tag, and `drop` names elements to drop with their content. */
export function textOf(markup: string, drop?: string): string {
  const rewriter = new HTMLRewriter();
  if (drop) rewriter.on(drop, { element: (el) => void el.remove() });
  return rewriter.on("*", { element: (el) => void el.removeAndKeepContent() }).transform(markup);
}
