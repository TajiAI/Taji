// "Open Taji at login" (`taji.open_at_login` in `ui/settings`, off unless kept `true`): the OS's own registration of it, and
// the launch it makes. macOS's is the app's login item, which starts it with no arguments; Windows' is the `Run` value named for the
// app's id, and Linux's an XDG autostart file, both passing `--login`. Either launch opens no window (`main.ts`). The OS's
// switch (System Settings, Task Manager, deleting the file) wins once as this process starts; the kept setting wins on each change
// after it. A checkout's Electron registers nothing.
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, isAbsolute, join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import type { App } from "electron";

export const KEY = "taji.open_at_login";
const ARGS = ["--login"];

/** This launch's arguments, the login's `--login` (or `opened`, a Mac's login launch) as `--background`. A window the kernel started is never a login's. */
export function launched(args: string[], opened: () => boolean): string[] {
  const rest = args.filter((arg) => arg !== "--login");
  if (rest.length === args.length && (rest.includes("--keyed") || !opened())) return rest;
  return [...rest, "--background"];
}

/** The autostart file, in `$XDG_CONFIG_HOME` where that is absolute, else `~/.config`. */
export function autostartFile(env: Record<string, string | undefined>, home: string): string {
  const config = env.XDG_CONFIG_HOME;
  return join(config && isAbsolute(config) ? config : join(home, ".config"), "autostart", "taji.desktop");
}

/** The autostart file's text. `Exec` quotes the path, then escapes it as a string value, and doubles `%`, a field code's mark; `TryExec` drops the entry once the program is gone, as after an uninstall. */
export function desktopEntry(execPath: string): string {
  const quoted = `"${execPath.replace(/["`$\\]/g, "\\$&")}"`.replaceAll("\\", "\\\\").replaceAll("%", "%%");
  const tried = execPath.replaceAll("\\", "\\\\");
  return `[Desktop Entry]\nType=Application\nName=Taji\nTryExec=${tried}\nExec=${quoted} --login\nIcon=taji\nTerminal=false\n`;
}

/** Whether an autostart file's text starts its program: `Hidden=true` is the same as no file. */
export const starts = (text: string | null): boolean => text !== null && !/^Hidden\s*=\s*true\s*$/m.test(text);

/** What to do where the setting and the OS may differ: at the start `keep` the OS's state as the setting, later `register` the setting. */
export function reconcile(kept: boolean, registered: boolean, started: boolean): "keep" | "register" | null {
  if (kept === registered) return null;
  return started ? "register" : "keep";
}

export type Registration = { state(): boolean; apply(on: boolean): void };
type LoginApp = Pick<App, "getLoginItemSettings" | "setLoginItemSettings">;

/** The OS's registration of this app. */
export function registration(app: LoginApp, platform: string, execPath: string, file: string): Registration {
  if (platform === "darwin")
    return {
      state: () => app.getLoginItemSettings().status === "enabled",
      apply: (openAtLogin) => app.setLoginItemSettings({ openAtLogin }),
    };
  if (platform === "win32")
    return {
      state: () => app.getLoginItemSettings({ args: ARGS }).executableWillLaunchAtLogin,
      apply: (openAtLogin) => app.setLoginItemSettings({ openAtLogin, args: ARGS }),
    };
  return {
    state: () => {
      try {
        return starts(readFileSync(file, "utf8"));
      } catch (err) {
        if ((err as NodeJS.ErrnoException).code === "ENOENT") return false;
        throw err;
      }
    },
    apply: (on) => {
      if (!on) return rmSync(file, { force: true });
      mkdirSync(dirname(file), { recursive: true });
      writeFileSync(file, desktopEntry(execPath));
    },
  };
}

/** The kernel's copy of the setting. */
export type Kept = { read(): Promise<boolean>; write(on: boolean): Promise<void> };

const TRIES = 5;

/**
 * The returned function brings the setting and the OS together, one call at a time: the first to succeed is the start's,
 * each later one a change's. The start's read is tried `TRIES` times, `wait` between them: a switch moved after a start
 * that failed would be taken for the start, and put back.
 */
export function reconciler(os: Registration, kept: Kept, wait = () => sleep(1000)): () => Promise<void> {
  let started = false;
  let last = Promise.resolve();
  const read = async (left: number): Promise<boolean> => {
    try {
      return await kept.read();
    } catch (err) {
      if (started || left <= 1) throw err;
      await wait();
      return read(left - 1);
    }
  };
  const step = async () => {
    const on = await read(TRIES);
    const registered = os.state();
    const act = reconcile(on, registered, started);
    if (act === "keep") await kept.write(registered);
    if (act === "register") os.apply(on);
    started = true;
  };
  return () => (last = last.then(step).catch((err: Error) => console.error(`taji ui: open at login: ${err.message}`)));
}

/** This process's reconciler; a checkout's does nothing. */
export function openAtLogin(app: App, kept: Kept): () => Promise<void> {
  if (!app.isPackaged) return async () => {};
  return reconciler(registration(app, process.platform, process.execPath, autostartFile(process.env, homedir())), kept);
}
