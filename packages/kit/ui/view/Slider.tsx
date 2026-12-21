// The native range input in Taji's inks, its words beside it: they follow the thumb, `onCommit` waits for its release.
import { useEffect, useId, type CSSProperties, type ReactNode } from "react";
import { numberText } from "./figure";
import { useCommit } from "./useCommit";
import "./view.css";

const STEP_KEYS = ["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "PageUp", "PageDown", "Home", "End"];

export type SliderProps = {
  label?: ReactNode;
  value?: number;
  min?: number;
  max?: number;
  step?: number;
  unit?: string;
  /** The value's words, shown and read out: `(n) => n + " days"`. */
  format?: (value: number) => string;
  disabled?: boolean;
  eid?: string;
  className?: string;
  /** The value let go at (the pointer or key up, Enter), never one passed on the way. */
  onCommit?: (value: number) => void;
};

export default function Slider({ label, value, min = 0, max = 100, step = 1, unit, format, disabled, eid, className, onCommit }: SliderProps) {
  const id = useId();
  const { draft, field, commit } = useCommit(value ?? min, onCommit, STEP_KEYS);
  // On the window, since a drag may end off the slider: capturing the pointer stops WebKit's own drag of a range.
  useEffect(() => {
    window.addEventListener("pointerup", commit);
    return () => window.removeEventListener("pointerup", commit);
  });
  const at = Number(draft);
  const words = format ? format(at) : unit ? `${numberText(at)} ${unit}` : numberText(at);
  return (
    <div className={["vw-field", className].filter(Boolean).join(" ")}>
      <div className="vw-label">
        <label htmlFor={id}>{label ?? "Value"}</label>
        <span className="num vw-said" aria-hidden="true">
          {words}
        </span>
      </div>
      <input
        {...field}
        id={id}
        type="range"
        className="vw-range"
        data-eid={eid}
        min={min}
        max={max}
        step={step}
        disabled={disabled}
        aria-valuetext={words}
        style={{ "--control-value": at, "--control-min": min, "--control-max": max } as CSSProperties}
      />
    </div>
  );
}
