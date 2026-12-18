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

/**
 * Whether this window stamps the person's Start Menu shortcut: a packaged one past the hand-off, so one its kernel
 * started, unless that kernel runs on throwaway folders and marked it `TAJI_THROWAWAY` (`home::throwaway`).
 */
export function stampsShortcut(packaged: boolean, env: Record<string, string | undefined>): boolean {
  return packaged && env.TAJI_THROWAWAY === undefined;
}

const NAME = /^[a-z0-9_-]{1,64}$/;
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

export type Flags = { background: boolean; gl: boolean; keyed: boolean; form?: string; target?: string };

/** `subcommands.rs::ui_args`, and the kernel's `--keyed`: each flag at most once, a target only beside a form, no form with `--background`. */
export function parse(args: string[]): Flags | undefined {
  const flags: Flags = { background: false, gl: false, keyed: false };
  for (let i = 0; i < args.length; i++) {
    const flag = args[i];
    if (flag === "--background" && !flags.background) flags.background = true;
    else if (flag === "--gl" && !flags.gl) flags.gl = true;
    else if (flag === "--keyed" && !flags.keyed) flags.keyed = true;
    else if (flag === "--form" && flags.form === undefined && /^[a-z-]+$/.test(args[i + 1] ?? "")) flags.form = args[++i];
    else if (flag === "--target" && flags.target === undefined && args[i + 1] !== undefined) flags.target = args[++i];
    else return undefined;
  }
  const { background, form, target } = flags;
  if (background && form !== undefined) return undefined;
  if (target === undefined) return flags;
  if (form === undefined) return undefined;
  const [desk, name, extra] = target.split("/");
  return extra === undefined && UUID.test(desk ?? "") && NAME.test(name ?? "") ? flags : undefined;
}

/** `taji ui`'s flags as its argv, each only where it has its type. */
export function uiArgs(f: { background?: unknown; gl?: unknown; form?: unknown; target?: unknown }): string[] {
  return [
    ...(f.background === true ? ["--background"] : []),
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
