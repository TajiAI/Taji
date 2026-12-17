// Sending: the one fact the wire does not hold between a 202 and the
// `orders` frame, so the lines do not blink out while the kernel places.
import { useSyncExternalStore } from "react";

let sending: { account: string; until: number } | null = null;
const listeners = new Set<() => void>();
const tell = () => listeners.forEach((wake) => wake());
/** Called on a 202 from `draft/place`, the ticket's and One-click trading's. */
export function markSending(account: string): void {
  sending = { account, until: Date.now() + 5000 };
  tell();
  setTimeout(() => {
    if (sending && Date.now() >= sending.until) {
      sending = null;
      tell();
    }
  }, 5000);
}
export function stopSending(): void {
  if (!sending) return;
  sending = null;
  tell();
}
const onSending = (wake: () => void) => {
  listeners.add(wake);
  return () => listeners.delete(wake);
};
export const useSending = () =>
  useSyncExternalStore(
    onSending,
    () => sending,
    () => sending,
  );
