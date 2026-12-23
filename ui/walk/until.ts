/**
 * Polls until the answer is not `null`, then gives it. `null` once `ms` have passed: a poll is
 * counted in time, not in tries, and each try races the time left, since one try on a locator that matches
 * nothing waits out Playwright's 30 s. A try still running at the deadline is left to settle unheard.
 */
export async function until<T>(what: () => Promise<T | null>, ms = 20_000, every = 250): Promise<T | null> {
  const end = performance.now() + ms;
  for (;;) {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const late = new Promise<null>((wake) => (timer = setTimeout(() => wake(null), Math.max(0, end - performance.now()))));
    const answer = await Promise.race([what(), late]).finally(() => clearTimeout(timer));
    if (answer !== null) return answer;
    if (performance.now() >= end) return null;
    await new Promise((wake) => setTimeout(wake, Math.min(every, end - performance.now())));
  }
}
