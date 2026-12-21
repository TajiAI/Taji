// A number field's draft and the one moment it is said: the draft moves with the input, `onCommit` hears it once, when the
// pointer or a stepping key is let go, on Enter or on leaving. A held drag or key repeat never reaches a read or an order.
import { useEffect, useLayoutEffect, useRef, useState, type ChangeEvent, type KeyboardEvent } from "react";
import { enter } from "../../shell/keys";

const wordsOf = (value: number | null) => (value === null ? "" : String(value));

export function useCommit(value: number | null, onCommit: ((value: number) => void) | undefined, stepKeys: readonly string[]) {
  const input = useRef<HTMLInputElement>(null);
  const [draft, setDraft] = useState(() => wordsOf(value));
  const [refused, setRefused] = useState(false);
  const sent = useRef(value);
  const editing = useRef(false);
  const stepping = useRef(false);

  const reset = () => {
    editing.current = false;
    setDraft(wordsOf(value));
    setRefused(false);
  };

  // A new value from the owner replaces the draft, but not one under the user's hand.
  useLayoutEffect(() => {
    sent.current = value;
    if (editing.current) return;
    setDraft(wordsOf(value));
    setRefused(false);
  }, [value]);

  const commit = () => {
    const el = input.current;
    if (!el || !editing.current) return;
    const next = Number(el.value);
    if (el.value === "" || !Number.isFinite(next) || !el.validity.valid) return setRefused(true);
    editing.current = false;
    setRefused(false);
    if (next === sent.current) return;
    sent.current = next;
    onCommit?.(next);
  };

  // React's `onChange` is the native `input`; the native `change` is the release, a spinner's and an assistive tech's too,
  // but also each repeat of a held arrow key, which waits for its keyup.
  useEffect(() => {
    const el = input.current;
    const released = () => {
      if (!stepping.current) commit();
    };
    el?.addEventListener("change", released);
    return () => el?.removeEventListener("change", released);
  });

  return {
    draft,
    refused,
    commit,
    field: {
      ref: input,
      value: draft,
      onChange: (event: ChangeEvent<HTMLInputElement>) => {
        editing.current = true;
        setDraft(event.target.value);
      },
      onKeyDown: (event: KeyboardEvent<HTMLInputElement>) => {
        if (enter(event)) commit();
        else if (event.key === "Escape" && editing.current) {
          event.stopPropagation();
          reset();
        } else if (stepKeys.includes(event.key)) stepping.current = true;
      },
      onKeyUp: (event: KeyboardEvent<HTMLInputElement>) => {
        if (!stepKeys.includes(event.key)) return;
        stepping.current = false;
        commit();
      },
      onBlur: () => {
        stepping.current = false;
        commit();
      },
    },
  };
}
