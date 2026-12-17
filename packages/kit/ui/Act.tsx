// The `base.css` family button (`.act`): a page's primary in `safe`'s weight, a destructive act or a Sell in `danger`'s
// --down ink, an order's Buy the `prominent` accent. A page's own size or height is a class beside it (`vr-act`, `vs-go`).
import type { ComponentProps } from "react";

export type ActVariant = "safe" | "danger" | "prominent";

/** The family's class, for a host that is not a plain button (a link, a Base UI trigger). */
export const actClass = (variant?: ActVariant, className?: string) => ["act", variant && `act--${variant}`, className].filter(Boolean).join(" ");

export default function Act({ variant, eid, className, type = "button", ...button }: Omit<ComponentProps<"button">, "className"> & { variant?: ActVariant; eid?: string; className?: string }) {
  return <button {...button} type={type} className={actClass(variant, className)} data-eid={eid} />;
}
