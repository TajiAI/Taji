// The tooltip, in the window and in each framed pane's document: its words on a dark box with an ear toward
// the trigger, 4px off it. Any element holding `data-tip` shows its words while hovered: left of it on the right bar,
// above it where `data-tip-side="top"` (the bottom bar), under it where `"bottom"` (the options filters), right of
// it where `"right"` (the drawing strip), on the other side where that one would leave the window, and `data-tip-keys`'
// words after them as key chips; the pointer may cross onto the box (a bridge covers the 4px gap) and rest there, a press on it keeps it (WCAG 1.4.13); while shown it is the trigger's `aria-describedby` unless its words are the trigger's name; one marked `data-tip-cut`
// only while its own words, or those of the element it names by id, are cut (a long dialog title's ellipsis). From nothing shown it waits 500ms then fades in; from one shown to the
// next it shows at once. One listener per document; leaving or a press starts its fade out at once, and none shows while a button is held. A `[data-tip]`
// taking keyboard focus (`:focus-visible`, so not a click's) shows it the same way, and Escape hides a shown one alone. A
// click on one marked `data-tip-tap` (a mark that is no control: a finger has no hover) shows it at once, until the next press.
import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { keyChips } from "./keymap";

type Side = "left" | "right" | "top" | "bottom";
type Shown = { text: string; side: Side; keys: string[]; el: Element; rect: DOMRect; cold: boolean; leaving?: true };

const DELAY_MS = 500;

/** The tooltip's timing over `[data-tip]` elements: `over` with the hovered or focused one (or null), `now` a tapped one
 *  at once, `hide` on leave, blur or press, `showing` whether one is on screen (not merely pending). A pointerover from a child of the trigger already pending or shown changes nothing. */
export function tipper(show: (el: Element | null, cold: boolean) => void, delay = DELAY_MS) {
  let wait: ReturnType<typeof setTimeout> | undefined;
  let at: Element | null = null;
  let on = false;
  const hide = () => {
    clearTimeout(wait);
    at = null;
    on = false;
    show(null, false);
  };
  return {
    over(el: Element | null) {
      if (!el) return hide();
      if (el === at) return;
      at = el;
      if (on) return show(el, false);
      clearTimeout(wait);
      wait = setTimeout(() => {
        on = true;
        show(el, true);
      }, delay);
    },
    now(el: Element) {
      clearTimeout(wait);
      at = el;
      on = true;
      show(el, false);
    },
    hide,
    showing: () => on,
    stop: () => clearTimeout(wait),
  };
}

/** The tip trigger holding `at`, if it shows: a `data-tip-cut` one only while its words, or those of the element its value
 *  names by id (a row's open names its words), are cut, there or in an element inside. */
export function tipOf(at: Element | null): Element | null {
  const el = at?.closest?.("[data-tip]") ?? null;
  if (!el?.hasAttribute("data-tip-cut")) return el;
  const named = el.getAttribute("data-tip-cut");
  const root = named ? el.ownerDocument.getElementById(named) : el;
  return root && [root, ...root.querySelectorAll("*")].some((one) => one.scrollWidth > one.clientWidth) ? el : null;
}

/** Whether a focus shows its tip: not after a pointer press (`html[data-input="pointer"]`, set by `watchInput`; a clicked
 *  text field matches `:focus-visible` too, so that alone is not enough) and only where `:focus-visible` matches (which
 *  also leaves out a script's focus). */
export function focusShows(input: string | undefined, focusVisible: boolean) {
  return input !== "pointer" && focusVisible;
}

/** Escape while a tip shows hides it and goes no further (a dialog or menu behind it stays open); true when it did. */
export function escapeTip(tip: { showing(): boolean; hide(): void }, event: KeyboardEvent) {
  if (event.key !== "Escape" || !tip.showing()) return false;
  tip.hide();
  event.stopImmediatePropagation();
  return true;
}

/** The shift that keeps a box spanning `left..right` 4px inside a window `width` wide, on a whole pixel (a centred box
 *  over a trigger at a fractional place would blur its words). */
export function inside(left: number, right: number, width: number) {
  return Math.round(left + Math.max(4 - left, Math.min(0, width - 4 - right))) - left;
}

/** The trigger's name as a reader says it: its `aria-labelledby` targets' words, else its `aria-label`, else its text. */
function nameOf(el: Element) {
  const by = el.getAttribute("aria-labelledby");
  const name = by ? by.split(" ").map((one) => document.getElementById(one)?.textContent ?? "").join(" ") : (el.getAttribute("aria-label") ?? el.textContent ?? "");
  return name.trim().toLowerCase();
}

const FLIP = { left: "right", right: "left", top: "bottom", bottom: "top" } as const;

/** Where a `width` by `height` tip sits 4px off the trigger `at`: on `side`, or the opposite one where `side` would cross
 *  the window's 4px margin and the opposite would not (with room on neither, moved inside the window); then centred on the trigger along that edge and shifted inside
 *  the window (the right bar's last icon's tip rises), `ear` the shift that holds its ear on the trigger's centre. */
export function place(side: Side, at: { left: number; top: number; right: number; bottom: number }, width: number, height: number, view: { width: number; height: number }) {
  const across = side === "left" || side === "right";
  const [size, room] = across ? [width, view.width] : [height, view.height];
  const off = (to: Side) => (to === "left" ? at.left - 4 - width : to === "right" ? at.right + 4 : to === "top" ? at.top - 4 - height : at.bottom + 4);
  const fits = (to: Side) => off(to) >= 4 && off(to) + size <= room - 4;
  const to = fits(side) || !fits(FLIP[side]) ? side : FLIP[side];
  const [span, length] = across ? [height, view.height] : [width, view.width];
  const start = (across ? at.top + at.bottom : at.left + at.right) / 2 - span / 2;
  const along = start + inside(start, start + span, length);
  const near = Math.round(off(to));
  const main = near + inside(near, near + size, room);
  return { side: to, x: across ? main : along, y: across ? along : main, ear: start - along };
}

export default function Tip() {
  const [shown, setShown] = useState<Shown | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const id = useId();
  // The box is its padded words' width rounded, plus 2px, measured at the window's corner so a trigger near a side
  // does not squeeze it.
  useLayoutEffect(() => {
    const el = box.current;
    if (!el || !shown) return;
    el.style.width = el.style.left = el.style.top = "";
    el.style.width = `${Math.floor(el.clientWidth + 2)}px`;
    const at = place(shown.side, shown.rect, el.offsetWidth, el.offsetHeight, { width: innerWidth, height: innerHeight });
    el.dataset.side = at.side;
    el.style.left = `${at.x}px`;
    el.style.top = `${at.y}px`;
    el.style.setProperty("--ear", `${at.ear}px`);
  }, [shown]);
  // A tip saying the trigger's own name describes nothing: a reader would say it twice.
  const anchor = shown && !shown.leaving && shown.text.trim().toLowerCase() !== nameOf(shown.el) ? shown.el : null;
  useEffect(() => {
    if (!anchor) return;
    const own = anchor.getAttribute("aria-describedby");
    anchor.setAttribute("aria-describedby", own ? `${own} ${id}` : id);
    return () => {
      const rest = (anchor.getAttribute("aria-describedby") ?? "").split(" ").filter((one) => one && one !== id).join(" ");
      if (rest) anchor.setAttribute("aria-describedby", rest);
      else anchor.removeAttribute("aria-describedby");
    };
  }, [anchor, id]);
  useEffect(() => {
    const tip = tipper((el, cold) => {
      if (!el) return setShown((was) => (was && !matchMedia("(prefers-reduced-motion: reduce)").matches ? { ...was, leaving: true } : null));
      const text = el.getAttribute("data-tip");
      // Its words may have gone while the tip waited.
      if (!text) return tip.hide();
      const side = el.getAttribute("data-tip-side");
      const keys = keyChips(el.getAttribute("data-tip-keys") ?? "").filter(Boolean);
      setShown({ text, side: side === "top" || side === "bottom" || side === "right" ? side : "left", keys, el, rect: el.getBoundingClientRect(), cold });
    });
    // None while a button is held: a press hides it, and a drag's captured pointer stays over the row it lifted.
    const onTip = (event: Event) => (event.target as Element | null)?.closest?.(".tip") != null;
    const over = (event: PointerEvent) => event.buttons === 0 && !onTip(event) && tip.over(tipOf(event.target as Element | null));
    const out = (event: PointerEvent) => event.relatedTarget === null && tip.hide();
    document.addEventListener("pointerover", over);
    document.addEventListener("pointerout", out);
    const press = (event: PointerEvent) => onTip(event) || tip.hide();
    document.addEventListener("pointerdown", press, { capture: true });
    const focus = (event: FocusEvent) => {
      const at = event.target as Element | null;
      const el = tipOf(at);
      if (el && focusShows(document.documentElement.dataset.input, el.matches(":focus-visible") || at!.matches(":focus-visible"))) tip.over(el);
    };
    const escape = (event: KeyboardEvent) => escapeTip(tip, event);
    const tap = (event: MouseEvent) => {
      const el = (event.target as Element | null)?.closest?.("[data-tip-tap]");
      if (el?.hasAttribute("data-tip")) tip.now(el);
    };
    document.addEventListener("click", tap);
    document.addEventListener("focusin", focus);
    document.addEventListener("focusout", tip.hide);
    document.addEventListener("keydown", escape, true);
    return () => {
      tip.stop();
      document.removeEventListener("pointerover", over);
      document.removeEventListener("pointerout", out);
      document.removeEventListener("pointerdown", press, { capture: true });
      document.removeEventListener("click", tap);
      document.removeEventListener("focusin", focus);
      document.removeEventListener("focusout", tip.hide);
      document.removeEventListener("keydown", escape, true);
    };
  }, []);
  if (!shown) return null;
  return createPortal(
    <div
      className="tip"
      id={id}
      data-eid="tip"
      data-cold={shown.cold || undefined}
      data-leaving={shown.leaving}
      role="tooltip"
      ref={box}
      onAnimationEnd={() => shown.leaving && setShown((was) => (was?.leaving ? null : was))}
    >
      {shown.text}
      {shown.keys.map((key) => (
        <kbd key={key}>{key}</kbd>
      ))}
    </div>,
    document.body,
  );
}
