import { afterAll, mock } from "bun:test";

/** Swaps module `name` for the real one with `overrides` laid over it, and puts the real one back when the test file ends: bun's module mocks are process-wide, so the files that run after would otherwise keep the override. A relative module is named by its path, `Bun.resolveSync(spec, import.meta.dir)`, since this file is not the test's. Returns the real module. */
export async function mockModule<T extends object>(name: string, overrides: (real: T) => Record<string, unknown>): Promise<T> {
  const real = { ...(await import(name)) } as T;
  mock.module(name, () => ({ ...real, ...overrides(real) }));
  afterAll(() => {
    mock.module(name, () => real);
  });
  return real;
}
