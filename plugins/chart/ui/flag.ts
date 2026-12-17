/** Sets or clears the boolean attribute `name` on `inside`'s nearest `.chart` (itself, if it is one), only where it changes: a write restyles the chart. */
export function flag(inside: Element, name: string, on: boolean) {
  const chart = inside.closest(".chart");
  if (chart && chart.hasAttribute(name) !== on) chart.toggleAttribute(name, on);
}
