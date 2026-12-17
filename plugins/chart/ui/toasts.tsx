// A fire told: each new entry in an alert's `fires` is a toast on the window's stack (`shell/Notices.tsx`) when the
// alert asks for one, Alert on and its ticker, the name and message, Edit alert and the time, closing itself after 20 s while Automatically hide toasts holds; and a chime when the alert asks for sound and the Alerts tab's
// Alert volume is on, struck again every 1.5 s for the alert's `sound_secs` until its toast closes or the volume goes off. The chime is Taji's own. A fire muted by
// its schedule is not told; nor is what fired before the window read the alerts. The auto timeframe's toggle is said here too.
import { AlarmClock } from "lucide-react";
import { useEffect, useRef } from "react";
import { Toast } from "@base-ui/react/toast";
import { read, setView, useDisplayTz, useNode } from "@taji/plugin";
import { send } from "@taji/plugin/window";
import { playSound } from "@taji/kit/trade/sounds";
import { CHIME } from "@taji/kit/trade/sounds/names";
import { textOf } from "@taji/kit/state/item";
import { openAlert } from "./AlertDialog";
import type { Fire, Watch } from "@taji/kit/chart/alerts";
import { DEFAULTS } from "./settings";
import type { ChartSettings } from "@taji/kit/chart/view";

const HIDE_MS = 20_000;
/** The chime's own length, and so the gap between strikes over a sound's seconds. */
const CHIME_MS = 1_500;

/** The stack's handle, held while the chart's bar is mounted: `AlertFires` has it. */
let stack: ReturnType<typeof Toast.useToastManager> | null = null;

/** The command key tapped twice (`packages/kit/shell/keys.ts`): the focused chart's auto timeframe, said on the stack. */
function sayAutoTimeframe(on: boolean): void {
  stack?.add({ type: "notice", timeout: 2000, title: on ? "Auto timeframe on" : "Auto timeframe off" });
}

/** The focused chart's auto timeframe flipped, and said on the stack once the kernel took it. */
export async function autoTimeframe(chart: string): Promise<void> {
  try {
    const view = await read(`${chart}/view`);
    const on = !{ ...DEFAULTS, ...(view as { settings?: Partial<ChartSettings> } | null)?.settings }.auto_timeframe;
    if ((await send(setView(chart, { settings: { auto_timeframe: on } }))).status === 200) sayAutoTimeframe(on);
  } catch {}
}

/** The chime's file, Taji's own (`trade/sounds/render.ts`): two sine notes a fifth apart, each struck and decaying. */
export const chime = (volume: number): void => void playSound(CHIME, volume);

/** `strike` now and every `gap` ms for `secs` seconds (once at 0); the answer stops the rest. */
export function ring(volume: number, secs: number, strike: (volume: number) => void = chime, gap = CHIME_MS): () => void {
  const strikes = Math.max(1, Math.floor((secs * 1000) / gap));
  strike(volume);
  const timers = Array.from({ length: strikes - 1 }, (_, at) => setTimeout(() => strike(volume), (at + 1) * gap));
  return () => timers.forEach(clearTimeout);
}

export default function AlertFires({ deskId, chart }: { deskId: string | null; chart: string | null }) {
  const watches = useNode<Watch[]>(deskId ? `desk/${deskId}/watches` : null).data;
  const look: ChartSettings = { ...DEFAULTS, ...useNode<{ settings?: Partial<ChartSettings> }>(chart ? `${chart}/view` : null).data?.settings };
  const zone = useDisplayTz();
  const toast = Toast.useToastManager();
  useEffect(() => {
    stack = toast;
    return () => {
      stack = null;
    };
  }, [toast]);
  const seen = useRef<Map<string, number> | null>(null);
  /** Each told fire's sound still striking, stopped when its toast closes or Alert volume goes off. */
  const playing = useRef(new Map<string, () => void>());
  const stop = (key: string) => {
    playing.current.get(key)?.();
    playing.current.delete(key);
  };
  useEffect(() => {
    if (look.alert_sound) return;
    for (const stop of playing.current.values()) stop();
    playing.current.clear();
  }, [look.alert_sound]);

  useEffect(() => {
    if (!watches) return;
    const before = seen.current;
    seen.current = new Map(watches.map((watch) => [watch.id, watch.fires.at(-1)?.at_utc ?? 0]));
    if (!before) return;
    const fresh = watches.flatMap((watch) => {
      const fire = watch.fires.at(-1);
      return fire && !fire.muted && fire.at_utc > (before.get(watch.id) ?? 0) ? [{ key: `${watch.id}:${fire.at_utc}`, watch, fire }] : [];
    });
    const sounded = fresh.filter((one) => one.watch.notify.sound);
    if (sounded.length > 0 && look.alert_sound) {
      const stop = ring(Math.min(100, look.alert_volume) / 100, Math.max(...sounded.map((one) => one.watch.notify.sound_secs)));
      for (const one of fresh) playing.current.set(one.key, stop);
      setTimeout(() => fresh.forEach((one) => playing.current.delete(one.key)), Math.max(...sounded.map((one) => one.watch.notify.sound_secs)) * 1000 + CHIME_MS);
    }
    if (!deskId) return;
    const time = new Intl.DateTimeFormat("en-US", { timeZone: zone, month: "short", day: "numeric", year: "numeric", hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23" });
    for (const { key, watch, fire } of fresh.filter((one) => one.watch.notify.toast)) {
      const digits = Math.max(2, String(typeof watch.price === "number" ? watch.price : (watch.spot ?? 0)).split(".")[1]?.length ?? 0);
      toast.add({
        id: key,
        type: "alert",
        data: { eid: "alert.toast" },
        timeout: look.alert_hide_toasts ? HIDE_MS : 0,
        onClose: () => stop(key),
        title: (
          <span className="af-head">
            <AlarmClock className="af-mark" size={14} strokeWidth={1.75} />
            Alert on
            <span className="af-tick">{textOf(watch.symbol)}</span>
          </span>
        ),
        description: (
          <>
            {watch.name && <span className="af-name">{watch.name}</span>}
            <span className="af-said">{watch.message}</span>
            <span className="af-foot">
              <button
                type="button"
                onClick={() => {
                  toast.close(key);
                  openAlert({ deskId, symbol: watch.symbol, price: typeof watch.price === "number" ? watch.price : (watch.spot ?? 0), digits, step: 10 ** -digits, watch });
                }}
              >
                Edit alert
              </button>
              <span className="num">{time.format(fire.at_utc * 1000)}</span>
            </span>
          </>
        ),
      });
    }
  }, [watches]);

  return null;
}
