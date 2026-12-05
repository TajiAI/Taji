// The phone's one sheet (its visual contract `ui/mock/phone/skeleton.html`): a modal `<dialog>` docked to the foot at half
// or full height, or hugging what it holds. The grabber or the head drags it with the finger and it snaps on release (up
// past the middle of half and full to full, down to half, down past 70% of half shut; a flick goes its own way); the
// body scrolls itself and never drags. Close, an outside tap, Esc and Back close it: opening pushes one history entry, at
// its depth (`{sheet: n}`, one over the sheet under it), and Back closes each sheet whose entry it leaves, as it does the
// step-up over one (`remote/StepUp.tsx`); dropped while open, its entry goes with it. `held` (an order in flight) refuses
// all but Close and Back. A field focused on a touch screen stands it at full height on the keyboard (`--kb`, off
// `visualViewport`) until the grabber is tapped, a drag ends at half, or it closes.
import { X } from "lucide-react";
import { createContext, useContext, useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode, type PointerEvent as ReactPointerEvent } from "react";
import "./sheet.css";

export type Height = "half" | "full" | "hug";

/** The open sheet's dialog. Outside a modal dialog the page is inert, so a pop-out opened inside one portals into it. */
const Layer = createContext<HTMLElement | undefined>(undefined);
export const useLayer = () => useContext(Layer);

/** A release faster than this, in px/ms, is a flick. */
const FLICK = 0.5;
/** A press moves this far, in px, before it is a drag: a tap on the grabber stays its click. */
const SLOP = 6;

let marks = 0;
/** `html[data-sheet]` while any sheet is open, this one or the link sheet: the phone's bar hides under it. */
export function useSheetMark(open: boolean) {
  useEffect(() => {
    if (!open) return;
    if (marks++ === 0) document.documentElement.dataset.sheet = "";
    return () => void (--marks === 0 && delete document.documentElement.dataset.sheet);
  }, [open]);
}

/** The open sheets' history entries under the one shown. */
const sheetDepth = (): number => (history.state as { sheet?: number } | null)?.sheet ?? 0;

/** A sheet's entry going back, until its `popstate`: a sheet opened meanwhile (a row's menu giving way to its confirm)
 *  pushes after it, else the back would take the new entry. */
let leaving: Promise<void> | null = null;
function leave(): void {
  leaving = new Promise((done) => addEventListener("popstate", () => ((leaving = null), done()), { once: true }));
  history.back();
}

const typing = (el: EventTarget | null) => el instanceof HTMLElement && el.matches("input, textarea, [contenteditable]");
const coarse = () => matchMedia("(pointer: coarse)").matches;
/** The keyboard's height over the page: what the visual viewport leaves at its foot (0 where the page is resized for it). */
const keyboard = (view: VisualViewport) => Math.max(0, Math.round(innerHeight - view.height - view.offsetTop));

type Drag = { id: number; y: number; h: number; ly: number; lt: number; vy: number; on: boolean };

export default function PhoneSheet({
  open,
  height,
  onHeight,
  onClose,
  held = false,
  title,
  head,
  children,
}: {
  open: boolean;
  height: Height;
  onHeight: (height: Height) => void;
  onClose: () => void;
  held?: boolean;
  /** The dialog's name: its `aria-labelledby`. */
  title: ReactNode;
  /** Acts beside the title, before Close. */
  head?: ReactNode;
  children: ReactNode;
}) {
  const named = useId();
  const box = useRef<HTMLDialogElement>(null);
  const [layer, setLayer] = useState<HTMLDialogElement>();
  const [keys, setKeys] = useState(false);
  const now = useRef({ open, height, held, keys, onHeight, onClose });
  now.current = { open, height, held, keys, onHeight, onClose };
  useSheetMark(open);
  useLayoutEffect(() => setLayer(box.current!), []);
  /** Its history entry's depth while it holds one, else 0. */
  const depth = useRef(0);

  useEffect(() => {
    const dialog = box.current!;
    if (open) {
      if (dialog.open) return;
      dialog.showModal();
      const push = () => {
        if (!now.current.open) return;
        depth.current = sheetDepth() + 1;
        history.pushState({ sheet: depth.current }, "");
      };
      if (leaving) void leaving.then(push);
      else push();
      // Opened with no keyboard: the title takes the focus, not the dialog's first field.
      dialog.querySelector<HTMLElement>(".ks-title")!.focus({ preventScroll: true });
      return;
    }
    setKeys(false);
    if (dialog.open) dialog.close();
    // Closed any way but Back: its history entry goes with it.
    if (depth.current && sheetDepth() >= depth.current) leave();
    depth.current = 0;
  }, [open]);

  // StrictMode's remount keeps the element: only one gone from the page lets its entry go.
  useEffect(() => {
    const dialog = box.current!;
    return () => {
      const held = depth.current;
      setTimeout(() => held && !dialog.isConnected && sheetDepth() >= held && leave());
    };
  }, []);

  // Back closes it.
  useEffect(() => {
    const back = () => now.current.open && sheetDepth() < depth.current && now.current.onClose();
    addEventListener("popstate", back);
    return () => removeEventListener("popstate", back);
  }, []);

  useEffect(() => {
    if (!open) return;
    const view = visualViewport!;
    const root = document.documentElement;
    const fit = () => root.style.setProperty("--kb", `${keyboard(view)}px`);
    fit();
    view.addEventListener("resize", fit);
    view.addEventListener("scroll", fit);
    return () => {
      view.removeEventListener("resize", fit);
      view.removeEventListener("scroll", fit);
      root.style.removeProperty("--kb");
    };
  }, [open]);

  // The drag, followed on the document rather than by capture: a tap on the grabber stays its click, and a mouse may
  // leave the head.
  const drag = useRef<Drag | null>(null);
  // A drag's release leaves its click owed to nobody: the next click from a pointer is that one, however late a busy
  // phone delivers it, until another press begins.
  const dragged = useRef(false);
  const press = (event: ReactPointerEvent) => {
    dragged.current = false;
    if (event.button !== 0 || (event.target as Element).closest(".ks-close")) return;
    drag.current = { id: event.pointerId, y: event.clientY, h: box.current!.getBoundingClientRect().height, ly: event.clientY, lt: event.timeStamp, vy: 0, on: false };
  };
  useEffect(() => {
    if (!open) return;
    const dialog = box.current!;
    const probe = (which: "half" | "full") => dialog.querySelector(`.ks-probe[data-h="${which}"]`)!.getBoundingClientRect().height;
    const move = (event: PointerEvent) => {
      const one = drag.current;
      if (one?.id !== event.pointerId) return;
      const dy = event.clientY - one.y;
      if (!one.on) {
        if (Math.abs(dy) < SLOP) return;
        one.on = true;
        dialog.classList.add("ks-still");
      }
      one.vy = (event.clientY - one.ly) / Math.max(1, event.timeStamp - one.lt);
      one.ly = event.clientY;
      one.lt = event.timeStamp;
      dialog.style.height = `${Math.min(Math.max(one.h - dy, 80), probe("full"))}px`;
    };
    const drop = (event: PointerEvent) => {
      const one = drag.current;
      if (one?.id !== event.pointerId) return;
      drag.current = null;
      if (!one.on) return;
      dragged.current = true;
      const { height: from, held, keys, onHeight, onClose } = now.current;
      const h = dialog.getBoundingClientRect().height;
      const [half, full] = [probe("half"), probe("full")];
      const flick = event.type === "pointerup" ? one.vy : 0;
      dialog.classList.remove("ks-still");
      dialog.style.height = "";
      if (from === "hug") return void ((event.clientY - one.y > 80 || flick > FLICK) && !held && onClose());
      if ((flick > FLICK ? h < half || (from === "half" && !keys) : h < half * 0.7) && !held) return onClose();
      const to = flick < -FLICK || (flick <= FLICK && h > (half + full) / 2) ? "full" : "half";
      if (to === "half") setKeys(false);
      onHeight(to);
    };
    document.addEventListener("pointermove", move);
    document.addEventListener("pointerup", drop);
    document.addEventListener("pointercancel", drop);
    return () => {
      document.removeEventListener("pointermove", move);
      document.removeEventListener("pointerup", drop);
      document.removeEventListener("pointercancel", drop);
    };
  }, [open]);

  // `closedby="any"` is not in Safari: there a press and its release both outside the sheet close it.
  const outside = useRef(false);
  const off = (event: ReactPointerEvent) => {
    const r = box.current!.getBoundingClientRect();
    return event.clientX < r.left || event.clientX > r.right || event.clientY < r.top || event.clientY > r.bottom;
  };
  const lightDismiss = !("closedBy" in HTMLDialogElement.prototype);

  const grab = () => {
    if (keys) {
      (document.activeElement as HTMLElement | null)?.blur();
      setKeys(false);
      return onHeight("half");
    }
    onHeight(height === "full" ? "half" : "full");
  };

  return (
    <dialog
      ref={box}
      className="ksheet"
      data-eid="ph.sheet"
      data-h={height}
      data-typing={keys || undefined}
      aria-labelledby={named}
      // Held, nothing but its own Close shuts it: not an outside tap, and not Esc where `closedby` is read.
      closedby={held ? "none" : "any"}
      onCancel={(event) => held && event.preventDefault()}
      onClose={() => now.current.open && now.current.onClose()}
      onFocus={(event) => !keys && typing(event.target) && coarse() && setKeys(true)}
      onPointerDown={(event) => void (outside.current = lightDismiss && off(event))}
      onPointerUp={(event) => outside.current && off(event) && !held && onClose()}
    >
      <Layer.Provider value={layer}>
        <header
          className="ks-head"
          onPointerDown={press}
          // A drag released over a head act is no press of it.
          onClickCapture={(event) => {
            // A key's click (`detail` 0) follows no drag.
            if (!dragged.current || event.detail === 0) return;
            dragged.current = false;
            event.preventDefault();
            event.stopPropagation();
          }}
        >
          {height !== "hug" && (
            <button type="button" className="ks-grab" data-eid="ph.sheet.grabber" aria-label={height === "full" || keys ? "Make the sheet shorter" : "Make the sheet taller"} onClick={grab} />
          )}
          <h2 className="ks-title" id={named} tabIndex={-1}>
            {title}
          </h2>
          {head}
          <button type="button" className="ks-close" data-eid="ph.sheet.close" aria-label="Close" onClick={onClose}>
            <span>
              <X size={16} strokeWidth={1.75} aria-hidden="true" />
            </span>
          </button>
        </header>
        <div className="ks-body">{children}</div>
        <i className="ks-probe" data-h="half" aria-hidden="true" />
        <i className="ks-probe" data-h="full" aria-hidden="true" />
      </Layer.Provider>
    </dialog>
  );
}
