/** The window key the kernel wrote to a keyed window's stdin (`ui/window`): one line of 64 lowercase hex, else none. */
export function keyOf(text: string): string | undefined {
  return /^([0-9a-f]{64})\n?$/.exec(text)?.[1];
}

/**
 * Whether this window hands off to `taji ui`, which asks the kernel for its keyed window: a packaged one opened the
 * normal way (Finder, Dock, Start, the installer, an update's relaunch). The kernel marks each window it starts
 * `TAJI_SPAWNED`, so one it starts unkeyed (`TAJI_UI_DIR`) never loops back through it. The mark is removed from `env`
 * here: a process this window starts (an update's installer, which relaunches the app) must not carry it.
 */
export function handsOff(packaged: boolean, keyed: boolean, env: Record<string, string | undefined>): boolean {
  const spawned = env.TAJI_SPAWNED !== undefined;
  delete env.TAJI_SPAWNED;
  return packaged && !keyed && !spawned;
}

/** `taji ui`'s flags as its argv, each only where it has its type. */
export function uiArgs(f: { gl?: unknown; form?: unknown; target?: unknown }): string[] {
  return [
    ...(f.gl === true ? ["--gl"] : []),
    ...(typeof f.form === "string" ? ["--form", f.form] : []),
    ...(typeof f.target === "string" ? ["--target", f.target] : []),
  ];
}

/** The hand-off's environment: `TAJI_WINDOW` would make `taji ui` run this window again, and `TAJI_UI_DIR` a kernel start it unkeyed. */
export function handOffEnv(env: Record<string, string | undefined>): Record<string, string | undefined> {
  const { TAJI_WINDOW: _window, TAJI_UI_DIR: _dir, ...rest } = env;
  return rest;
}
