// The Change interval box: a digit typed on the desk opens it holding
// the digit, a comma holding the current interval selected; Enter posts what
// the text names (`parseInterval`), its words shown under it as typed.
import { send } from "@taji/plugin/window";
import { Dialog } from "@base-ui/react/dialog";
import { Info } from "lucide-react";
import { useEffect, useRef, useState, type RefObject } from "react";
import { said } from "@taji/kit/trade/refusal";
import { setTimeframe } from "./acts";
import { intervalWords, parseInterval, resolutionOf } from "./gesture";
import { DIGIT } from "@taji/kit/chart/interval";
import { acted } from "@taji/kit/chart/perf";
import { enter } from "@taji/kit/shell/keys";
import Float from "@taji/kit/ui/Float";

/** Shows `wanted` on `chart` and posts it; the kernel's words when it refuses, else null. */
export async function chooseTimeframe(chart: string, wanted: string): Promise<string | null> {
  acted("timeframe");
  const answer = await send(setTimeframe(chart, wanted));
  return answer.status === 200 ? null : said(answer.body);
}

export default function Timeframe({
  eid,
  chart,
  timeframe,
  trigger,
  onRefusal,
}: {
  /** The interval's own, `w.<pane>.interval`. */
  eid: string;
  chart: string | null;
  timeframe: string | null;
  /** Where a digit or comma typed on the desk lands (`DIGIT`): it opens the box or extends its text. */
  trigger: RefObject<HTMLButtonElement | null>;
  onRefusal: (said: string | null) => void;
}) {
  const [open, setOpen] = useState(false);
  const [text, setText] = useState("");
  const input = useRef<HTMLInputElement>(null);
  /** Opened by a comma: the current interval is selected, so typing replaces it. */
  const whole = useRef(false);
  // Keys land faster than renders (a quick 1 5 Enter): each is read against the box as the keys before it left it.
  const shown = useRef(false);
  const written = useRef("");
  const show = (next: boolean) => {
    shown.current = next;
    setOpen(next);
  };
  const write = (next: string) => {
    written.current = next;
    setText(next);
  };
  const submit = () => {
    const named = parseInterval(written.current);
    if (!named) return;
    show(false);
    if (chart && named !== timeframe) {
      void chooseTimeframe(chart, named).then(onRefusal);
    }
  };
  const now = useRef({ chart, timeframe, submit });
  now.current = { chart, timeframe, submit };
  /** The chart the box opened on: a focus moving off it (a refused `focus_pane` rolled back) closes it, never posting to another. */
  const on = useRef<string | null>(null);
  useEffect(() => {
    if (shown.current && chart !== on.current) show(false);
  }, [chart]);
  useEffect(() => {
    const button = trigger.current;
    if (!button) return;
    const heard = (event: Event) => {
      const key = (event as CustomEvent<string>).detail;
      if (!now.current.chart) return;
      const comma = key === ",";
      whole.current = comma && !shown.current;
      // A digit typed before the open box takes focus is still the box's.
      write(shown.current ? written.current + (comma ? "" : key) : comma ? resolutionOf(now.current.timeframe ?? "") : key);
      on.current = now.current.chart;
      show(true);
    };
    // So is every key the box takes once it is open (a 0, a unit, Backspace, Enter), never the chart's or the page's.
    const early = (event: KeyboardEvent) => {
      if (!shown.current || event.target === input.current || event.metaKey || event.ctrlKey || event.altKey) return;
      const key = event.key;
      if (enter(event)) now.current.submit();
      else if (key === "Backspace") write(whole.current ? "" : written.current.slice(0, -1));
      else if (/^[0-9hdwm]$/i.test(key)) write((whole.current ? "" : written.current) + key);
      else return;
      whole.current = false;
      event.preventDefault();
      event.stopPropagation();
    };
    button.addEventListener(DIGIT, heard);
    document.addEventListener("keydown", early, true);
    return () => {
      button.removeEventListener(DIGIT, heard);
      document.removeEventListener("keydown", early, true);
    };
  }, []);
  const named = parseInterval(text);

  return (
    <Dialog.Root open={open} onOpenChange={show}>
      <Dialog.Portal>
        <Dialog.Popup className="tf-box" render={(props) => <Float {...props} corner="--r-glass-dialog" drag />} data-eid={`${eid}.box`} initialFocus={input}>
          <div className="tf-head" data-drag>
            <Dialog.Title className="tf-t">Change interval</Dialog.Title>
            <span className="tf-info" data-tip="Minutes as a number (15), or a number and H, D, W or M: 2H, 3D, 2W, 6M">
              <Info size={18} strokeWidth={1.5} />
            </span>
          </div>
          <form
            onSubmit={(event) => {
              event.preventDefault();
              submit();
            }}
          >
            <input
              ref={input}
              className="tf-in"
              data-eid={`${eid}.typed`}
              aria-label="Interval"
              aria-invalid={text !== "" && !named}
              spellCheck={false}
              autoComplete="off"
              value={text}
              onChange={(event) => write(event.target.value)}
              onKeyDown={(event) => {
                if (!enter(event)) return;
                event.preventDefault();
                submit();
              }}
              onFocus={(event) => (whole.current ? event.currentTarget.select() : event.currentTarget.setSelectionRange(text.length, text.length))}
            />
          </form>
          <div className="tf-hint" data-eid={`${eid}.hint`}>
            {named ? intervalWords(named) : " "}
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
