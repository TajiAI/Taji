// The live-only tapes: `marks` products no source reads with history, which the kernel records only while they stream.
import { createContext, useContext, useEffect, useRef } from "react";
import { useNode } from "./store";
import { useTicks, type TickProduct } from "./ticks";

/** A frame's: those of its reads its host hands it, since it may not read `plugins`. Null in the window, which does. */
export const Tapes = createContext<string[] | null>(null);

const NONE: string[] = [];

/** Every live-only tape this page knows of; none, and nothing read, unless `on`. */
export function useTapes(on: boolean): string[] {
  const handed = useContext(Tapes);
  const listed = useNode(on && handed === null ? "plugins" : null, (plugins) =>
    plugins.flatMap((plugin) => plugin.products ?? []).filter(({ shape, spans }) => shape === "marks" && spans.length > 0 && !spans.includes("history")).map(({ product }) => product),
  ).data;
  return handed ?? listed ?? NONE;
}

const REREAD_MS = 1000;

/** While shown, a live-only tape streams, since the kernel records it only then; each push rereads the table's GET, at most once
 *  a second: the kernel's read stays the only source of rows. */
export function useTape(of: { product: string; words?: Record<string, string> } | null, reread: () => void): void {
  const live = useTapes(of !== null).includes(of?.product ?? "");
  const { rows } = useTicks((of?.product ?? "") as TickProduct, live ? (of?.words?.symbols ?? null) : null);
  const again = useRef(reread);
  again.current = reread;
  const last = useRef(0);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => {
    if (rows.length === 0) return;
    const go = () => {
      timer.current = undefined;
      last.current = Date.now();
      again.current();
    };
    const wait = last.current + REREAD_MS - Date.now();
    if (wait <= 0) go();
    else timer.current ??= setTimeout(go, wait);
  }, [rows]);
  useEffect(() => () => clearTimeout(timer.current), []);
}
