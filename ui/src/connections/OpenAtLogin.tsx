// Settings' "Open Taji at login", its Startup section: `taji.open_at_login`, which Taji's window registers with the OS
// (`window/src/login.ts`) and the kernel never reads. Shown only in a window that can (`window.taji.openAtLogin`): never in a
// browser tab, on a phone or in a checkout's window.
import { useSyncExternalStore } from "react";
import { keep, onSettings, setting } from "@taji/plugin";
import Switch from "@taji/kit/ui/Switch";
import { Setting } from "./Voice";

const KEY = "taji.open_at_login";
const read = () => setting(KEY, false);
/** Whether this window can register Taji to open at login: Taji's own window, not a browser tab, a phone or a checkout's. */
export const canOpenAtLogin = (): boolean => (globalThis as unknown as { taji?: { openAtLogin?: unknown } }).taji?.openAtLogin === true;

export default function OpenAtLogin() {
  const on = useSyncExternalStore(onSettings, read, read);
  if (!canOpenAtLogin()) return null;
  return (
    <div className="vc-set" data-eid="login.settings">
      <Setting name="Open Taji at login" eid="login" help="Starts Taji with no window; recording, alerts, held exits and Remote Control keep running.">
        <Switch eid="login.switch" label="Open Taji at login" on={on} onValueChange={(next) => keep(KEY, next)} />
      </Setting>
    </div>
  );
}
