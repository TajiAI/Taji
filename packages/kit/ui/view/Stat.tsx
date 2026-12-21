// One figure as the kernel served it: label, value and unit, its change, and where and when it is from.
import type { ReactNode } from "react";
import { changeOf, numberText } from "./figure";
import "./view.css";

export type StatProps = {
  label?: ReactNode;
  /** Words print as given (a `Tick` around a streaming one); none is a dash. */
  value?: ReactNode;
  unit?: ReactNode;
  /** The change, served signed: `"-1.25%"`, `0.4`. */
  delta?: number | string | null;
  source?: ReactNode;
  asOf?: ReactNode;
  className?: string;
};

export default function Stat({ label, value, unit, delta, source, asOf, className }: StatProps) {
  const change = delta == null || delta === "" ? null : changeOf(delta);
  const none = value == null || value === "";
  return (
    <dl className={["vw-stat", className].filter(Boolean).join(" ")}>
      <dt>{label ?? "Value"}</dt>
      <dd className="num vw-stat-v">
        {none ? "—" : typeof value === "number" ? numberText(value) : value}
        {unit != null && !none && <span className="vw-unit">{unit}</span>}
      </dd>
      {change && (
        <dd className="num vw-stat-d" data-direction={change.direction}>
          {change.text}
        </dd>
      )}
      {(source != null || asOf != null) && (
        <dd className="vw-stat-by">
          {source}
          {source != null && asOf != null && " · "}
          {asOf}
        </dd>
      )}
    </dl>
  );
}
