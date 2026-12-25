import { useId, type HTMLAttributes, type ReactNode } from "react";
import Head from "./Head";
import "./view.css";

export type SectionProps = Omit<HTMLAttributes<HTMLElement>, "title"> & { title?: ReactNode; aside?: ReactNode };

export default function Section({ title, aside, className, children, ...rest }: SectionProps) {
  const id = useId();
  return (
    <section aria-labelledby={title != null ? id : undefined} {...rest} className={["vw-section", className].filter(Boolean).join(" ")}>
      <Head id={id} title={title} aside={aside} />
      {children}
    </section>
  );
}
