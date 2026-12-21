// A page whose body is `late`, opened before it is held: its title stands on its ground until the body lands, and the
// focus the title took (`useArrival`) goes on to the body's own heading.
import { Suspense, useLayoutEffect, useRef, type ReactNode, type RefObject } from "react";
import "./opening.css";

function Title({ page, title, held }: { page: string; title: string; held: RefObject<boolean> }) {
  const heading = useRef<HTMLHeadingElement>(null);
  // The cleanup runs before the title leaves the document, while it still holds the focus.
  useLayoutEffect(() => {
    const drawn = heading.current;
    return () => void (held.current = drawn !== null && drawn === document.activeElement);
  }, [held]);
  return (
    <div className="fr-opening" data-page={page} data-pending>
      <div>
        <h1 ref={heading} tabIndex={-1}>
          {title}
        </h1>
      </div>
    </div>
  );
}

function Landed({ held }: { held: RefObject<boolean> }) {
  useLayoutEffect(() => {
    if (held.current) document.querySelector<HTMLElement>('.fr-center h1[tabindex="-1"]')?.focus({ preventScroll: true });
    held.current = false;
  }, [held]);
  return null;
}

/** `title` is the body's own heading, so nothing changes under the reader as it lands. */
export default function Opening({ page, title, children }: { page: string; title: string; children: ReactNode }) {
  const held = useRef(false);
  return (
    <Suspense fallback={<Title page={page} title={title} held={held} />}>
      {children}
      <Landed held={held} />
    </Suspense>
  );
}
