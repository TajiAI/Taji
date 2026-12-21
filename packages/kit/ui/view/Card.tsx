// The page card's box (card.css) as an `article` that is its contents' container, so what is inside sizes to the card.
import { useId, type HTMLAttributes, type ReactNode } from "react";
import "../card.css";
import Head from "./Head";
import "./view.css";

export type CardProps = Omit<HTMLAttributes<HTMLElement>, "title"> & { title?: ReactNode; aside?: ReactNode };

export default function Card({ title, aside, className, children, ...rest }: CardProps) {
  const id = useId();
  return (
    <article aria-labelledby={title != null ? id : undefined} {...rest} className={["card vw-card", className].filter(Boolean).join(" ")}>
      <div className="vw-card-in">
        <Head id={id} title={title} aside={aside} />
        {children}
      </div>
    </article>
  );
}
