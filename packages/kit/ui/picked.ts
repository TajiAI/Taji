import { startTransition, useEffect, useState } from "react";

/** A segmented pick moves at once; the page follows in a transition, so its render never eats the glide's first frames. */
export function usePicked<T extends string | null>(value: T, onChange: (next: NonNullable<T>) => void) {
  const [picked, setPicked] = useState(value);
  useEffect(() => setPicked(value), [value]);
  const pick = (next: string) => {
    setPicked(next as T);
    startTransition(() => onChange(next as NonNullable<T>));
  };
  return [picked, pick] as const;
}
