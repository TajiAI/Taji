import type { HTMLAttributes } from "react";
import "./view.css";

export type StackProps = HTMLAttributes<HTMLDivElement> & {
  /** Side by side, wrapping where they do not fit. */
  row?: boolean;
  gap?: "s" | "m" | "l";
};

export default function Stack({ row = false, gap = "m", className, ...rest }: StackProps) {
  return <div {...rest} className={["vw-stack", className].filter(Boolean).join(" ")} data-row-wise={row || undefined} data-gap={gap} />;
}
