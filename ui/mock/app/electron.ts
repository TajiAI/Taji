// The worktree's Electron with a bare main, and a window on a chosen display, for the runs that need a real screen
// (`gamut.ts`, `perf.ts --electron`).
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { _electron, type ElectronApplication, type Page } from "playwright-core";

const electron = createRequire(new URL("../../../window/package.json", import.meta.url))("electron") as string;

/** A bare main: the windows are made from `openWindow`, and the app outlives each closed one. */
export async function launch(): Promise<{ el: ElectronApplication; quit: () => Promise<void> }> {
  const dir = mkdtempSync(join(tmpdir(), "taji-electron-"));
  writeFileSync(join(dir, "main.cjs"), 'require("electron").app.on("window-all-closed", () => {});');
  const el = await _electron.launch({ executablePath: electron, args: [join(dir, "main.cjs")] });
  return {
    el,
    quit: async () => {
      await el.close();
      rmSync(dir, { recursive: true, force: true });
    },
  };
}

/** A window `where` on `${base}?scene=<query>`; null where no such display is attached. */
export async function openWindow(el: ElectronApplication, base: string, where: "internal" | "external", query: string, size = { width: 1280, height: 832 }): Promise<Page | null> {
  const opened = el.waitForEvent("window", { timeout: 15_000 }).catch(() => null);
  const placed = await el.evaluate(({ BrowserWindow, screen }, { where, url, size }) => {
    const display = screen.getAllDisplays().find((one) => one.internal === (where === "internal"));
    if (!display) return false;
    const { x, y } = display.workArea;
    void new BrowserWindow({ x: x + 20, y: y + 20, ...size, show: true }).loadURL(url);
    return true;
  }, { where, url: `${base}?scene=${query}`, size });
  return placed ? (await opened)! : null;
}
