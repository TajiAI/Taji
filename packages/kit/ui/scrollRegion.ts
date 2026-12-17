import { useCallback, useEffect, useState } from "react";

/** Whether `el` overflows on either axis. */
export const overflows = (el: Pick<HTMLElement, "scrollWidth" | "clientWidth" | "scrollHeight" | "clientHeight">) =>
  el.scrollWidth > el.clientWidth || el.scrollHeight > el.clientHeight;

/** Props making a box a focusable scroll region (with `role="region"` and `aria-label` only when named) while it
 *  overflows; neither tab stop nor landmark attaches while its content fits. */
export function useScrollRegion<T extends HTMLElement = HTMLDivElement>(label?: string) {
  const [el, setEl] = useState<T | null>(null);
  const [scrolls, setScrolls] = useState(false);
  const ref = useCallback((node: T | null) => setEl(node), []);

  useEffect(() => {
    if (!el) {
      setScrolls(false);
      return;
    }
    const measure = () => setScrolls(overflows(el));
    measure();
    if (typeof ResizeObserver !== "function") return;
    const watch = new ResizeObserver(measure);
    watch.observe(el);
    for (const child of el.children) watch.observe(child);
    return () => watch.disconnect();
  }, [el]);

  useEffect(() => {
    if (el) setScrolls(overflows(el));
  });

  if (!scrolls) return { ref };
  return label ? { ref, tabIndex: 0 as const, role: "region" as const, "aria-label": label } : { ref, tabIndex: 0 as const };
}
