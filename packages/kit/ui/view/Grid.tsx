import type { CSSProperties, HTMLAttributes } from "react";
import "./view.css";

export type GridProps = HTMLAttributes<HTMLDivElement> & {
  /** A column's least width in px: as many equal columns as fit. */
  min?: number;
  /** The most columns, however wide the grid. */
  columns?: number;
  gap?: "s" | "m" | "l";
};

export default function Grid({ min = 160, columns, gap = "m", className, style, ...rest }: GridProps) {
  const sized = { "--vw-min": `${min}px`, ...(columns && { "--vw-cols": columns }), ...style } as CSSProperties;
  return <div {...rest} className={["vw-grid", className].filter(Boolean).join(" ")} data-gap={gap} data-capped={columns ? true : undefined} style={sized} />;
}
