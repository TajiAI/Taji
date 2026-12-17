import { useCallback, useState, type SetStateAction } from "react";

/**
 * State that holds for one `scope` (compared by `Object.is`): a render under another scope reads `initial` again, never
 * the last scope's value for a frame. React's "adjusting state when a prop changes", in place of an effect that resets it.
 */
export function useScoped<T>(scope: unknown, initial: T): [T, (next: SetStateAction<T>) => void] {
  const [held, setHeld] = useState({ scope, value: initial });
  if (!Object.is(held.scope, scope)) setHeld({ scope, value: initial });
  const value = Object.is(held.scope, scope) ? held.value : initial;
  const set = useCallback(
    (next: SetStateAction<T>) =>
      setHeld((was) => {
        const from = Object.is(was.scope, scope) ? was.value : initial;
        return { scope, value: typeof next === "function" ? (next as (was: T) => T)(from) : next };
      }),
    [scope, initial],
  );
  return [value, set];
}
