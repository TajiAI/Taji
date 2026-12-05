/** What a Restart gives the new kernel run: `main` boots it and re-mints the main page; the rest are each made anew on its nonce, or listen again. */
export type Pages = {
  main: () => Promise<void>;
  agent: () => Promise<void> | void;
  sounder: () => void;
  capturer: () => void;
  /** Runs for as long as the kernel does: started, never awaited. */
  hear: () => unknown;
};

/** Every page but one failing still leaves the others on the new run. */
export async function remint(p: Pages) {
  await p.main();
  const failed = (name: string) => (err: unknown) => console.error(`taji ui: restart: ${name}: ${(err as Error).message}`);
  void Promise.resolve().then(p.hear).catch(failed("hear"));
  for (const [name, again] of Object.entries({ sounder: p.sounder, capturer: p.capturer, agent: p.agent }))
    await Promise.resolve().then(again).catch(failed(name));
}

/** `run` as the one live loop: starting it again aborts the earlier's `signal`, which hangs up the socket it holds, so a Restart never doubles one. */
export function latest(run: (signal: AbortSignal) => Promise<void>) {
  let live: AbortController | undefined;
  return () => {
    live?.abort();
    live = new AbortController();
    return run(live.signal);
  };
}
