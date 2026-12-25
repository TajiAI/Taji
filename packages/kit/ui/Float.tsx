// Taji glass: a floating surface on liquikit's dark GlassPane, smoked over what it floats on (`base.css` `.float`). Not
// liquikit's MorphPane, whose popup motion fades, blurs and scales the content on springs past `--dur-2`: this pane fades
// in within `--dur-2` (no scale: it blurs the text over the backdrop filter), its rows in place and hit-testable from the
// first frame. A press presses the lens and swells its shape a few pixels past the pane's box, so the
// bevel bends what lies under the pane's edge (unshaped, liquikit grows a pressed lens by a tenth of the pane's height a
// side, past a menu's neighbours).
import { animate, motionValue, useMotionValue, useReducedMotion, type MotionValue } from "motion/react";
import { useLayoutEffect, useMemo, useRef, type HTMLAttributes, type PointerEvent, type Ref } from "react";
import { CLOSE, GlassPane, OPEN } from "../liquikit/glass";
import { useDrag } from "./drag";

/** A press's depth: past the 0.3 at which liquikit wakes the lens, short of its full press light, which floods a pane a
 * menu's size to flat grey. */
const PRESSED = 0.4;
/** How far a pressed lens reaches past each edge, in px. */
const SWELL = 6;
/** The frost: liquikit's `regular` blurs 14px a frost, and the material is 30px (the plot under the pane reads as colour,
 * not as candles). */
const FROST = 30 / 14;
/** Taji glass, every float's and spread on the link sheet's liquikit `GlassPane`: its body is `--float-body`, and as
 * liquikit scales the tint's opacity with the frost (`glass-pane.tsx`), that is divided out to rest at the token's alpha. */
export const SHEET_GLASS = { tint: "var(--float-body)", tintOpacity: 1 / (0.35 + 0.65 * FROST), frost: motionValue(FROST) };
/** liquikit's pane lens with a wider bevel, the band a press bends, lit brighter while it bends. */
const LENS = { bevel: 16, rimLight: 2 };
/** A float opening out of what opened it starts at this scale. */
const GROW = 0.97;
const token = (name: string) => parseFloat(getComputedStyle(document.documentElement).getPropertyValue(name));
const put = (value: MotionValue<number>, to: number) => value.get() !== to && value.set(to);

/** A float whose content lies beside its glass (the popup, the conversation: one element each, as neither remounts)
 * opening: each part from `GROW` and clear to whole in `--dur-2`, out of the centre of `from` (the dock app or the
 * composer it opened from); under reduced motion nothing, so the end state shows at once. */
export function grow(parts: (HTMLElement | null | undefined)[], from: Element | null, still: boolean) {
  if (still) return [];
  const at = from?.getBoundingClientRect();
  return parts
    .filter((part): part is HTMLElement => !!part)
    .map((part) => {
      if (at) {
        const box = part.getBoundingClientRect();
        part.style.transformOrigin = `${at.left + at.width / 2 - box.left}px ${at.top + at.height / 2 - box.top}px`;
      }
      return animate(part, { opacity: [0, 1], scale: [GROW, 1] }, { duration: token("--dur-2") / 1000, ease: "easeOut" });
    });
}

/** The same parts moved to a new place: each slides the `dx` px it came by in `--dur-2`. */
export const slide = (parts: (HTMLElement | null)[], dx: number, still: boolean) =>
  still ? [] : parts.filter((part) => part !== null).map((part) => animate(part, { x: [dx, 0] }, { duration: token("--dur-2") / 1000, ease: "easeOut" }));

/** `corner` names its radius token: `--r-glass` for a menu, `--r-glass-dialog` for a dialog or the ticket, `--r-alert` for
 * an Alert, `--r-capsule` for the dock, `--r-plate` for the composer's plate; `drag`, a dialog's, moves it by its `[data-drag]` head (`drag.ts`). */
export default function Float({ className, ref, onPointerDown, corner = "--r-glass", drag = false, ...rest }: HTMLAttributes<HTMLDivElement> & { ref?: Ref<HTMLDivElement>; corner?: "--r-glass" | "--r-glass-dialog" | "--r-alert" | "--r-capsule" | "--r-plate"; drag?: boolean }) {
  const root = useRef<HTMLDivElement | null>(null);
  const dragged = useDrag();
  const still = useReducedMotion() ?? false;
  const press = useMotionValue(0);
  const swell = useMotionValue(0);
  const x = useMotionValue(0);
  const y = useMotionValue(0);
  const width = useMotionValue(0);
  const height = useMotionValue(0);
  const radius = useMotionValue(0);
  const shape = useMemo(() => ({ x, y, width, height, radius }), [x, y, width, height, radius]);

  // Before the pane listens: a shape that moves wakes its lens for a while, and an opening one must not.
  useLayoutEffect(() => {
    const pane = root.current!;
    const fit = () => {
      const out = swell.get();
      put(x, pane.offsetWidth / 2);
      put(y, pane.offsetHeight / 2);
      put(width, pane.offsetWidth + 2 * out);
      put(height, pane.offsetHeight + 2 * out);
      put(radius, token(corner) + out);
      // The content clips its rows to the pane's corner, out past the pane's own padding (`base.css`): clipped at its own
      // edge, a padded card's first and last lines lose their ends to the curve.
      const style = getComputedStyle(pane);
      const pads = [style.paddingTop, style.paddingRight, style.paddingBottom, style.paddingLeft].map((pad) => `-${pad}`).join(" ");
      pane.style.setProperty("--float-clip", `inset(${pads} round ${token(corner)}px)`);
    };
    fit();
    const observer = new ResizeObserver(fit);
    observer.observe(pane);
    const unswell = swell.on("change", fit);
    const grow = still ? undefined : animate(pane, { opacity: [0, 1] }, { duration: token("--dur-2") / 1000, ease: "easeOut" });
    return () => {
      observer.disconnect();
      unswell();
      grow?.stop();
    };
  }, [corner, still, swell, x, y, width, height, radius]);

  const pressed = (event: PointerEvent<HTMLDivElement>) => {
    onPointerDown?.(event);
    if (event.button !== 0) return;
    const to = (down: boolean) => {
      if (still) return press.set(down ? PRESSED : 0);
      animate(press, down ? PRESSED : 0, down ? OPEN : CLOSE);
      animate(swell, down ? SWELL : 0, down ? OPEN : CLOSE);
    };
    to(true);
    const release = () => {
      to(false);
      window.removeEventListener("pointerup", release);
      window.removeEventListener("pointercancel", release);
    };
    window.addEventListener("pointerup", release);
    window.addEventListener("pointercancel", release);
  };

  return (
    <GlassPane
      {...rest}
      ref={(element) => {
        root.current = element;
        if (drag) dragged.ref(element);
        if (typeof ref === "function") ref(element);
        else if (ref) ref.current = element;
      }}
      className={["float", className].filter(Boolean).join(" ")}
      onPointerDown={pressed}
      radius={token(corner)}
      {...SHEET_GLASS}
      lens={LENS}
      refraction="interactive"
      press={press}
      liquid={0}
      shape={shape}
    />
  );
}
