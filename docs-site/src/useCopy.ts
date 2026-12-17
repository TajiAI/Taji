import { useRef, useState } from 'react';

type Status = { key: string; text: string } | null;

// Copies text and shows the outcome for two seconds; `key` names which of several buttons it answers.
export default function useCopy(): { status: Status; copy: (text: string, key?: string) => Promise<void> } {
  const [status, setStatus] = useState<Status>(null);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const copy = async (text: string, key = '') => {
    let outcome = 'Copied';
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      outcome = 'Copy failed';
    }
    clearTimeout(timer.current);
    setStatus({ key, text: outcome });
    timer.current = setTimeout(() => setStatus(null), 2000);
  };
  return { status, copy };
}
