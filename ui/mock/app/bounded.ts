/**
 * `work`, or past `ms` an error naming `phase`. A page whose web process stopped answering never settles a Playwright call
 * that takes no timeout of its own (`newPage`, `evaluate`, `count`, `close`): under load WebKit kills its GPU process as
 * unresponsive, and after three in 30 s ends or freezes its pages' web processes, with the call still waiting.
 */
export async function bounded<T>(phase: string, work: Promise<T>, ms: number): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<never>((_, fail) => (timer = setTimeout(() => fail(new Error(`${phase} gave no answer in ${ms} ms`)), ms)));
  try {
    return await Promise.race([work, late]);
  } finally {
    clearTimeout(timer);
  }
}
