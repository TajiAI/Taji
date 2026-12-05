// Plain underline radio group of words on Base UI RadioGroup + Radio.Root.
import { Radio } from "@base-ui/react/radio";
import { RadioGroup } from "@base-ui/react/radio-group";
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import "./segmented.css";

export type SegmentedOption = { value: string; label: ReactNode; disabled?: boolean };

/** Tracks the picked button's offset and width inside a group or tab list for the sliding underline bar. */
export function useTabBar(value: string | null) {
  const group = useRef<HTMLDivElement>(null);
  const items = useRef(new Map<string, HTMLElement>());
  const [bar, setBar] = useState<{ x: number; w: number } | null>(null);

  const measure = useCallback(() => {
    const el = value !== null ? items.current.get(value) : undefined;
    if (!el) {
      setBar(null);
      return;
    }
    const next = { x: el.offsetLeft, w: el.offsetWidth };
    setBar((was) => (was && was.x === next.x && was.w === next.w ? was : next));
  }, [value]);

  useLayoutEffect(() => {
    measure();
  }, [measure]);

  useEffect(() => {
    const host = group.current;
    if (!host || typeof ResizeObserver === "undefined") return;
    // `measure` moves the bar the observed items sit under: a frame later, not inside the delivery.
    let frame = 0;
    const watch = new ResizeObserver(() => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(measure);
    });
    watch.observe(host);
    const el = value !== null ? items.current.get(value) : undefined;
    if (el) watch.observe(el);
    return () => {
      watch.disconnect();
      cancelAnimationFrame(frame);
    };
  }, [measure, value]);

  const itemRef = useCallback(
    (key: string) => (el: HTMLElement | null) => {
      if (el) items.current.set(key, el);
      else items.current.delete(key);
    },
    [],
  );

  return { group, itemRef, bar };
}

export default function Segmented({
  options,
  value,
  onValueChange,
  "aria-label": ariaLabel,
  className,
  eid,
}: {
  options: readonly SegmentedOption[];
  value: string | null;
  onValueChange: (value: string) => void;
  "aria-label": string;
  className?: string;
  eid?: string;
}) {
  const { group, itemRef, bar } = useTabBar(value);
  return (
    <RadioGroup
      ref={group}
      className={className ? `seg ${className}` : "seg"}
      aria-label={ariaLabel}
      data-eid={eid}
      value={value}
      onValueChange={(next) => {
        if (typeof next === "string") onValueChange(next);
      }}
    >
      {options.map((option) => (
        <Radio.Root
          key={option.value}
          ref={itemRef(option.value)}
          value={option.value}
          disabled={option.disabled}
          nativeButton
          render={<button type="button" />}
          className="seg-btn"
        >
          {option.label}
        </Radio.Root>
      ))}
      {bar && <span className="seg-bar" aria-hidden="true" style={{ width: bar.w, transform: `translateX(${bar.x}px)` }} />}
    </RadioGroup>
  );
}
