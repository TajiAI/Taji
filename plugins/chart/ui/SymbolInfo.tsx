// The legend's ⋯ on the main series (Symbol info…, Add text note) and its Symbol info…, the 480px dialog: who the symbol is
// (`get/details`), how it trades (the chart's instrument), and the Session bar, today or the week (All sessions), off
// the calendar the legend's status reads. A field no read serves shows "—".
import { Dialog } from "@base-ui/react/dialog";
import { Menu } from "@base-ui/react/menu";
import { ChevronDown, ChevronUp, Info, SquarePen } from "lucide-react";
import { useMemo, useState } from "react";
import { answered, typeOf } from "@taji/kit/advanced/rows";
import { stampIn, addDays } from "@taji/kit/calendar/rows";
import { symbolsWord, textOf } from "@taji/kit/state/item";
import { Unserved, useNode, useProduct, type DetailsRow, run } from "@taji/plugin";
import * as G from "@taji/kit/ui/glyphs";
import type { Spec } from "@taji/kit/chart/instrument";
import { dayLine, hoursOf, hoursPath, tradingHours, type CalendarNode } from "./sessions";
import { Head } from "@taji/kit/chart/Sheet";
import { Timeline, useMarket } from "./Status";
import Float from "@taji/kit/ui/Float";
import { keyLabel, useKeymap } from "@taji/kit/shell/keymap";

const DASH = "—";
const DAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

export default function SymbolMore({ item, spec, exchange }: { item: string; spec: Spec; exchange: string | null }) {
  useKeymap();
  const symbol = textOf(item);
  const [open, setOpen] = useState(false);
  return (
    <>
      <Menu.Root>
        <Menu.Trigger className="lg-act" data-eid="pane.legend.series.more" aria-label={`More for ${symbol}`} data-tip="More" data-tip-side="top">
          <G.More size={18} strokeWidth={1.5} />
        </Menu.Trigger>
        <Menu.Portal>
          <Menu.Positioner className="presets-layer" side="bottom" align="start">
            <Menu.Popup className="ctxmenu" render={(props) => <Float {...props} />} data-eid="pane.legend.series.menu">
              <div className="ctxbox">
                <Menu.Item className="ctx" onClick={() => setOpen(true)}>
                  <span className="ic">
                    <Info size={18} strokeWidth={1.5} />
                  </span>
                  <span className="lb">Symbol info…</span>
                </Menu.Item>
                <Menu.Item className="ctx" data-eid="pane.legend.series.note" onClick={() => void run("watchlist.openNotes@1", item)}>
                  <span className="ic">
                    <SquarePen size={18} strokeWidth={1.5} />
                  </span>
                  <span className="lb">{`Add text note for ${symbol}`}</span>
                  <span className="kb">{keyLabel("note")}</span>
                </Menu.Item>
              </div>
            </Menu.Popup>
          </Menu.Positioner>
        </Menu.Portal>
      </Menu.Root>
      {open && <SymbolInfo item={item} spec={spec} exchange={exchange} onClose={() => setOpen(false)} />}
    </>
  );
}

function SymbolInfo({ item, spec, exchange, onClose }: { item: string; spec: Spec; exchange: string | null; onClose: () => void }) {
  const [all, setAll] = useState(false);
  // The details groups draw once the read answers, never "—" first; refused, its words stand in their place.
  const details = useProduct<DetailsRow | null>("details", symbolsWord(item));
  const read = answered([details]);
  const refused = details.data === undefined ? details.error : null;
  const body = (read?.[0] ?? null) as DetailsRow | null;
  const symbol = textOf(item);
  const { now, calendar } = useMarket(spec.class, symbol);
  const today = calendar ? dayLine(now, spec.class, calendar, exchange) : null;
  // The week's Sunday to Saturday in New York, a day either side so each day's overnight is in it.
  const sunday = addDays(stampIn(now * 1000, "America/New_York").slice(0, 10), -DAYS.indexOf(today?.day ?? "Sun"));
  const weekRead = useNode<CalendarNode>(all ? hoursPath(spec.class, symbol, addDays(sunday, -1), addDays(sunday, 7)) : null).data;
  const week = useMemo(() => weekRead && tradingHours(weekRead, spec.class), [weekRead, spec.class]);
  const days =
    all && today
      ? DAYS.flatMap((_, i) => {
          const at = now + (i - DAYS.indexOf(today.day)) * 86_400;
          const held = hoursOf(at, spec.class) ?? week;
          return held ? [dayLine(at, spec.class, held, exchange)] : [];
        })
      : undefined;
  const fields = infoFields(symbol, spec, exchange, body);
  return (
    <Dialog.Root open onOpenChange={(next) => !next && onClose()}>
      <Dialog.Portal>
        <Dialog.Popup className="sheet si" render={(props) => <Float {...props} corner="--r-glass-dialog" drag />} data-eid="symbol-info">
          <Head title="Symbol info" className="si-head" />
          <div className="si-body">
            {refused && <Unserved label="Symbol info" product="details" error={refused} eid="symbol-info.refused" />}
            {read && !refused && fields.map((group) => (
              <dl className="si-group" key={group[0]![0]}>
                {group.map(([label, value]) => (
                  <div className="si-field" key={label}>
                    <dt>{label}</dt>
                    <dd className={value === null ? "si-none" : undefined}>{value ?? DASH}</dd>
                  </div>
                ))}
              </dl>
            ))}
            <div className="si-session" data-eid="symbol-info.session">
              <div className="si-session-head">
                <span>Session</span>
                <button type="button" className="si-all" aria-expanded={all} onClick={() => setAll(!all)}>
                  {all ? <ChevronUp size={16} strokeWidth={1.5} /> : <ChevronDown size={16} strokeWidth={1.5} />}
                  All sessions
                </button>
              </div>
              {/* The calendar unread, the bar is left out until it lands, never "—" first. */}
              {today && <Timeline day={today} week={days} />}
            </div>
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** Symbol info's two groups: each label and its value, null where the read holds none (no source serves ISIN or CFI code). */
export function infoFields(symbol: string, spec: Spec, exchange: string | null, body: DetailsRow | null): [string, string | null][][] {
  const d = body;
  const type = typeOf({ class: spec.class }, body);
  return [
    [
      ["Symbol", exchange ? `${exchange}:${symbol}` : symbol],
      ["Name", d?.name ?? null],
      ["Sector", d?.sector ?? null],
      ["Industry", d?.industry ?? null],
      ["ISIN", null],
      ["CUSIP", d?.cusip ?? null],
      ["FIGI", d?.figi ?? null],
      ["CFI code", null],
      // The fund reads it Home page, and shows the bare domain (ssga.com).
      [type === "Fund" ? "Home page" : "Website", d?.homepage ? d.homepage.replace(/^https?:\/\/(www\.)?/, "").replace(/\/$/, "") : null],
    ],
    [
      ["Type", type],
      ["Point value", spec.multiplier === null ? null : String(spec.multiplier)],
      ["Listed exchange", d?.exchange ?? null],
      ["Exchange", exchange ?? d?.exchange ?? null],
      ["Currency", d?.currency ?? null],
      ["Tick size", spec.tick === null ? null : String(spec.tick)],
    ],
  ];
}
