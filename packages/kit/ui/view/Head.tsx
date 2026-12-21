import type { ReactNode } from "react";

/** A card's or section's head: its title, and at the far end `aside` (a control, a time). Nothing with neither. */
export default function Head({ id, title, aside }: { id: string; title?: ReactNode; aside?: ReactNode }) {
  if (title == null && aside == null) return null;
  return (
    <header className="vw-head">
      {title != null && <h3 id={id}>{title}</h3>}
      {aside != null && <div className="vw-aside">{aside}</div>}
    </header>
  );
}
