// The page's refusals of an act (a Close, a Cancel all, a phone's place after its sheet shut), said as notices beside the kernel's order outcomes.

export type Refusal = { account: string; line: string; words: string };

const listeners = new Set<(n: Refusal) => void>();

export function refuse(n: Refusal): void {
  for (const fn of listeners) fn(n);
}

export function onRefused(fn: (n: Refusal) => void): () => void {
  listeners.add(fn);
  return () => void listeners.delete(fn);
}
