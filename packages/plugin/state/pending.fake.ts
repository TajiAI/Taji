import { queryClient } from "./store";

/** Runs `check` with every post held pending; `answer(status)` answers the oldest once it has left. */
export async function withPending(check: (answer: (status: number) => Promise<void>) => Promise<void>): Promise<void> {
  const real = globalThis.fetch;
  const held: ((status: number) => void)[] = [];
  globalThis.fetch = (() => new Promise<Response>((done) => held.push((status) => done(Response.json(status === 200 ? {} : { error: "refused" }, { status }))))) as unknown as typeof fetch;
  try {
    await check(async (status) => {
      await new Promise((resolve) => setTimeout(resolve, 0));
      held.shift()!(status);
    });
  } finally {
    globalThis.fetch = real;
    queryClient.clear();
  }
}
