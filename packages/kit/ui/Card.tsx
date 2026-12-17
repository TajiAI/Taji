// A full-window page's card: an opaque box on the page's ground (card.css). Its padding is its user's.
import type { HTMLAttributes } from "react";
import "./card.css";

export default function Card({ className, ...rest }: HTMLAttributes<HTMLDivElement>) {
  return <div className={["card", className].filter(Boolean).join(" ")} {...rest} />;
}
