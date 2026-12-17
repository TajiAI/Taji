import { useEffect } from "react";

let refusedOnce = false;
/** The screen kept on while `want`: requested again when the page is seen again (the browser drops it on hide), released
 *  when `want` ends or the page hides. */
export function useWakeLock(want: boolean) {
  useEffect(() => {
    // Safari before 16.4 has no Screen Wake Lock.
    if (!want || !("wakeLock" in navigator)) return;
    let lock: WakeLockSentinel | null = null;
    let gone = false;
    const release = () => {
      void lock?.release();
      lock = null;
    };
    const ask = () =>
      navigator.wakeLock.request("screen").then(
        (held) => (gone || document.visibilityState !== "visible" ? void held.release() : void (lock = held)),
        (error: unknown) => {
          if (refusedOnce) return;
          refusedOnce = true;
          console.warn("The screen wake lock was refused:", error);
        },
      );
    const seen = () => (document.visibilityState === "visible" ? void ask() : release());
    if (document.visibilityState === "visible") void ask();
    document.addEventListener("visibilitychange", seen);
    return () => {
      gone = true;
      document.removeEventListener("visibilitychange", seen);
      release();
    };
  }, [want]);
}
