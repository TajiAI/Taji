// A typed number: `onCommit` hears it on Enter, on leaving or as a step is let go; one out of range is said and never sent.
import { useId, type ReactNode } from "react";
import { numberText } from "./figure";
import { useCommit } from "./useCommit";
import "./view.css";

const STEP_KEYS = ["ArrowUp", "ArrowDown"];

export type NumberInputProps = {
  label?: ReactNode;
  value?: number | null;
  min?: number;
  max?: number;
  /** What the arrows add, and what a typed number must be a multiple of from `min`; unset, any number is taken. */
  step?: number;
  unit?: ReactNode;
  disabled?: boolean;
  eid?: string;
  className?: string;
  onCommit?: (value: number) => void;
};

/** What a field takes, said when it refuses. */
export function rangeWords(min?: number, max?: number, step?: number): string {
  const range = min !== undefined && max !== undefined ? ` from ${numberText(min)} to ${numberText(max)}` : min !== undefined ? ` of ${numberText(min)} or more` : max !== undefined ? ` of ${numberText(max)} or less` : "";
  return `Enter a number${range}${step !== undefined ? `, in steps of ${numberText(step)}` : ""}.`;
}

export default function NumberInput({ label, value = null, min, max, step, unit, disabled, eid, className, onCommit }: NumberInputProps) {
  const id = useId();
  const { field, refused } = useCommit(value, onCommit, STEP_KEYS);
  return (
    <div className={["vw-field", className].filter(Boolean).join(" ")}>
      <div className="vw-label">
        <label htmlFor={id}>{label ?? "Value"}</label>
      </div>
      <div className="vw-number">
        <input
          {...field}
          id={id}
          type="number"
          inputMode={min !== undefined && min >= 0 ? "decimal" : undefined}
          className="num"
          data-eid={eid}
          min={min}
          max={max}
          step={step ?? "any"}
          disabled={disabled}
          aria-invalid={refused || undefined}
          aria-describedby={`${id}-why`}
        />
        {unit != null && <span className="vw-unit">{unit}</span>}
      </div>
      <p id={`${id}-why`} className="vw-why" role="status">
        {refused && rangeWords(min, max, step)}
      </p>
    </div>
  );
}
