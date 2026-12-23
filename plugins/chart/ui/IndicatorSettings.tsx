// One bound indicator's settings, the dialog from its legend row's gear
// or a double-click on its title, for a built-in or a Desk's custom alike off
// `desk/<id>/catalog/<kind>/<definition>`. Inputs: the schema's parameters, then each
// Source (`format: "source"`) and Timeframe (`calc`). Style: each output, fill and
// level as the kernel serves it, the script's graphic objects and the shown
// values, edited into the binding's `params.style`. Visibility: the intervals it
// shows on, `style.visibility`. Defaults resets the inputs to the catalog's and
// drops the style. Each edit previews on the chart when its field is left (Enter
// or blur, a pick on change, a slider or a swatch on release) with no undo step,
// a draft the kernel would refuse posting nothing and taking a preview already
// drawn back; Ok records the edit as one undo step back to the params kept at
// open; Cancel, Escape, the ✕ or the dialog gone any other way preview those
// params back, the undo stack as it was; the page going away posts that as it
// leaves, and the kernel reverts a preview whose window's connection closed.
// Every post says the params it believes the binding holds: an edit elsewhere
// meanwhile is taken as the kept params, said in the foot, never overwritten. A
// refusal is said in the foot and the dialog stays.
import { Menu } from "@base-ui/react/menu";

import * as G from "@taji/kit/ui/glyphs";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { invalidate, read, sayRefused, useDisplayTz, useNode, verb, verbOnLeave } from "@taji/plugin";
import { liveClient, type Post } from "@taji/plugin/window";
import { refusalLine } from "@taji/kit/trade/refusal";
import { updateIndicator } from "./acts";
import { addable, catalogRowOf, type CatalogRow, type ServedRow } from "./Catalog";
import { InputRows, readyOf, type Params, type Schema } from "./InputRows";
import { inputTick, specOf, type WireSpec } from "@taji/kit/chart/instrument";
import type { Indicator } from "./marks";
import { documentPalette } from "./palette";
import { SettingsShell } from "@taji/kit/chart/Sheet";
import { StyleRows, VisibilityRows, edited, pruned, styled, type Edit, type Style } from "./StyleRows";
import "./indicator-sheet.css";
import Float from "@taji/kit/ui/Float";
import { Updown } from "@taji/kit/ui/Select";

/** One `chart/<pane>/indicators/<indicator>` node (`wire/mod.rs`). */
type Binding = { id: string; definition: { id: string; params: Record<string, unknown>; source: string } };
/** How long a post may go unanswered before the dialog says so and lets Ok again. */
const ANSWER_MS = 10_000;
/** The foot's words once the binding changed elsewhere under the dialog. */
export const CHANGED = "Changed elsewhere";
type Session = { kept: Params; shown: Params; seen: string[]; committing: boolean };
/** A restore's refusal with nothing to say: the binding gone, or changed elsewhere (nothing of the dialog's to put back). */
const gone = (body: unknown) => {
  const { error, violations } = (body ?? {}) as { error?: unknown; violations?: { code?: unknown }[] };
  return error === "changed" || !!violations?.some((one) => one.code === "unknown_object");
};

let editing: string | null = null;
const listeners = new Set<() => void>();
const subscribe = (listener: () => void) => (listeners.add(listener), () => void listeners.delete(listener));

/** Opens binding `id`'s settings; `null` closes them. */
export function editIndicator(id: string | null): void {
  editing = id;
  listeners.forEach((one) => one());
}

/** `value` as JSON with its keys sorted, so two params compare whatever their key order. */
const canonical = (value: unknown): string =>
  JSON.stringify(value, (_, one) => (one && typeof one === "object" && !Array.isArray(one) ? Object.fromEntries(Object.entries(one).sort(([a], [b]) => (a < b ? -1 : 1))) : one));

/** The post that moves the binding from `kept` to `draft`, the draft's params whole, or none when nothing changed (an empty style entry is no change). */
export function changeOf(chart: string, id: string, kept: Params, draft: Params) {
  return canonical(pruned(kept)) === canonical(pruned(draft)) ? null : updateIndicator(chart, id, { params: draft });
}

/** A layer row's declared style words as a row of their own, for the Inputs tab's rows to draw: its nested `style` schema, in `x-order`; undefined for any other row or a layer with none. */
export function styleWordsOf(row: CatalogRow | undefined): CatalogRow | undefined {
  const nested = (row?.schema as Schema | null | undefined)?.properties?.style as Schema | undefined;
  const words = Object.keys(nested?.properties ?? {});
  if (!row || row.kind !== "layer" || words.length === 0) return undefined;
  return { ...row, schema: { ...nested, "x-order": nested?.["x-order"] ?? words } as CatalogRow["schema"] };
}

/** When the dialog posts: an edit settled, Ok, or Cancel (Escape, the ✕, the dialog gone any other way). */
export type Moment = "edit" | "ok" | "cancel";

/**
 * What the dialog posts at `moment`, `shown` the params the chart now draws, each post saying so (`expect`: an edit elsewhere
 * since is refused `changed`, nothing applied) and naming the window's `/ws/live` connection (`client`, whose close reverts a
 * preview). An edit previews the draft (`preview`, no undo step) once the kernel would take it and the chart does not already
 * draw it; Cancel previews the params kept at open back, only when a preview moved the chart off them. Ok records the edit as
 * one undo step back to `kept` (`was`, the chart showing the draft already or not), a plain update when nothing was
 * previewed; with no edit left it only previews `kept` back.
 */
export function postOf(
  chart: string,
  id: string,
  moment: Moment,
  { kept, shown, draft, ready, client = null }: { kept: Params; shown: Params; draft: Params; ready: boolean; client?: string | null },
) {
  const own = { expect: shown, ...(client ? { client } : {}) };
  const back = changeOf(chart, id, shown, kept) && updateIndicator(chart, id, { params: kept, preview: true, ...own });
  if (moment === "cancel") return back;
  if (!ready) return null;
  if (moment === "edit") return changeOf(chart, id, shown, draft) && updateIndicator(chart, id, { params: draft, preview: true, ...own });
  if (!changeOf(chart, id, kept, draft)) return back;
  return updateIndicator(chart, id, { params: draft, ...(changeOf(chart, id, kept, shown) ? { was: kept } : {}), ...own });
}

export default function IndicatorSettings({
  chart,
  id,
  name,
  indicators,
}: {
  chart: string;
  id: string;
  name: string;
  /** The pane's bound outputs: the Source select's plots, and this binding's served look. */
  indicators: Indicator[];
}) {
  const open = useSyncExternalStore(subscribe, () => editing, () => editing) === id;
  const binding = useNode<Binding>(open ? `${chart}/indicators/${id}` : null).data;
  const definition = binding?.definition.id ?? null;
  const served = useNode<ServedRow>(open && definition ? catalogRowOf(chart, definition) : null).data;
  const row = addable(served) ? served : undefined;
  const view = useNode<{ timeframe: string | null; instrument?: WireSpec | null }>(open ? `${chart}/view` : null).data;
  const timeframe = view?.timeframe ?? null;
  const zone = useDisplayTz();
  const tick = inputTick(specOf(view?.instrument));
  const [tab, setTab] = useState<"inputs" | "style" | "visibility">("inputs");
  const [params, setParams] = useState<Params>({});
  const [style, setStyle] = useState<Style>({});
  /** A refusal of a preview or of Ok, or an edit made elsewhere, said in the foot. */
  const [said, say] = useSaid();
  /**
   * While open: the params kept at open, those the chart draws now (a preview's once posted), every params this dialog
   * kept or posted (`seen`, canonical: a read of one is its own, not an edit elsewhere), and whether Ok's post is out.
   */
  const session = useRef<Session | null>(null);
  /** The draft holds this open's binding, not the last open's. */
  const [live, setLive] = useState(false);
  /** Ok's post is out: Ok waits on it. */
  const [committing, setCommitting] = useState(false);
  /** The chart previews the draft: set at a commit point (a field left, a pick made, a slider or swatch released), and
   *  when the kernel put the kept params back under a preview (its lease's window reconnected, or it went quiet). */
  const [due, setDue] = useState(false);
  const commit = useCallback(() => setDue(true), []);
  const pending = useRef(0);
  // One post at a time, so a Cancel never lands before the preview it undoes; each bounded, so a hung one never holds Ok.
  const chain = useRef<Promise<unknown>>(Promise.resolve());
  const send = (post: Post) => {
    pending.current++;
    const answer = chain.current
      .then(() => verb(post.path, post.body, AbortSignal.timeout(ANSWER_MS)))
      .catch(() => ({ status: 0, body: { error: "no_answer", reason: "Taji did not answer" } as unknown }))
      .finally(() => pending.current--);
    chain.current = answer;
    return answer;
  };
  const words = styleWordsOf(row);
  const ready = !!binding && readyOf(row, params) && readyOf(words, style);
  const draft = styled(params, style);
  /** A session over `held` as the binding holds it, the draft loaded from it. */
  const start = (held: Params) => {
    const { style: look, ...rest } = held;
    session.current = { kept: held, shown: held, seen: [canonical(held)], committing: false };
    setParams(rest);
    setStyle((look as Style | undefined) ?? {});
  };
  /** An edit elsewhere: its params are the dialog's kept and shown, nothing of the dialog's own to put back. */
  const adopt = (held: Params) => {
    start(held);
    say(CHANGED);
  };
  // The draft loads as an open's binding reads, and again from a fresher read while untouched (the cache answers first).
  // Once edited or previewed, a read of params this dialog neither kept nor posted, with none of its posts out, is an edit
  // made elsewhere (the agent's, another window's): the dialog takes it rather than clobber it on Cancel or Ok.
  useEffect(() => {
    if (!open || !binding) return;
    const now = session.current;
    const held = binding.definition.params;
    if (!now) {
      start(held);
      say(null);
      setLive(true);
    } else if (now.shown === now.kept && !changeOf(chart, id, now.kept, draft)) start(held);
    else if (pending.current > 0 || now.committing) return;
    // The kept params back under a preview: the kernel reverted its lease (this window's `/ws/live` reconnected, or the
    // preview went quiet). Not an edit elsewhere: the draft previews again, under this connection.
    else if (now.shown !== now.kept && canonical(held) === canonical(now.kept)) {
      now.shown = now.kept;
      setDue(true);
    } else if (!now.seen.includes(canonical(held))) adopt(held);
  }, [binding, open]);
  // Closed any way but Ok (Cancel, Escape, the ✕, another indicator's settings, the row gone): a preview's chart goes back.
  useEffect(() => {
    if (!open) return;
    setTab("inputs");
    // The page going away (the window closed, a reload) never unmounts: its restore goes as the page leaves, and the
    // kernel's lease on the connection reverts it if even that is lost.
    const leave = () => {
      const now = session.current;
      const back = now && !now.committing && postOf(chart, id, "cancel", { ...now, draft: now.kept, ready: true, client: liveClient() });
      if (back) verbOnLeave(back.path, back.body);
    };
    addEventListener("pagehide", leave);
    return () => {
      removeEventListener("pagehide", leave);
      const was = session.current;
      session.current = null;
      setLive(false);
      setCommitting(false);
      // Ok's step is out: nothing to put back after it.
      if (!was || was.committing) return;
      const post = postOf(chart, id, "cancel", { ...was, draft: was.kept, ready: true, client: liveClient() });
      // The dialog is gone: a refusal to put the chart back is said on the window's note, but for the binding gone or changed
      // elsewhere, where nothing was ours to put back.
      if (post) void send(post).then((answer) => answer.status !== 200 && !gone(answer.body) && sayRefused(answer.body));
    };
  }, [open]);
  const onStyle: Edit = (path, value) => setStyle((was) => edited(was, path, value));
  const palette = documentPalette();
  /**
   * Posts `post` as the chart's new params; a refusal is said and the chart keeps what it drew, an edit elsewhere adopted.
   * `reverted` when the refusal found the kept params back (the kernel reverted the preview's lease): the chart shows them.
   * `quiet` posts a draft the dialog would refuse, whose refusal has nothing to say.
   */
  const show = async (post: Post, params: Params, quiet = false): Promise<"shown" | "refused" | "reverted"> => {
    const now = session.current!;
    const was = now.shown;
    now.shown = params;
    now.seen.push(canonical(params));
    const answer = await send(post);
    if (answer.status === 200) {
      if (session.current === now) say(null);
      return "shown";
    }
    if (now.shown === params) now.shown = was;
    if (session.current !== now) return "refused";
    if (answer.status === 409 && (answer.body as { error?: unknown } | null)?.error === "changed") {
      const node = `${chart}/indicators/${id}`;
      const fresh = (await read(node).catch(() => null)) as Binding | null;
      // The cache held what the kernel no longer does: the next open reads what this one found.
      void invalidate(node);
      if (!fresh || session.current !== now) return "refused";
      if (canonical(fresh.definition.params) === canonical(now.kept)) {
        now.shown = now.kept;
        return "reverted";
      }
      adopt(fresh.definition.params);
      return "refused";
    }
    if (!quiet) say(refusalLine(answer.status, answer.body));
    return "refused";
  };
  // An edit previews on the chart as its field is left (Enter or blur), its pick made or its slider released.
  useEffect(() => {
    const now = session.current;
    if (!due || !open || !live || !now || now.committing) return;
    setDue(false);
    const post = postOf(chart, id, "edit", { ...now, draft, ready, client: liveClient() });
    if (!post) return;
    void show(post, draft).then((shown) => shown === "reverted" && setDue(true));
  }, [open, live, due]);
  // A draft the kernel would refuse draws nothing, and a preview already drawn goes back as a close puts it back: nothing
  // stays on the chart that the dialog would refuse, and no refusal is said for it.
  useEffect(() => {
    const now = session.current;
    if (!open || !live || !now || now.committing || ready) return;
    const back = postOf(chart, id, "cancel", { ...now, draft: now.kept, ready: true, client: liveClient() });
    if (back) void show(back, now.kept, true);
  }, [open, live, ready]);
  const ok = async () => {
    const now = session.current;
    if (!now || !live) return editIndicator(null);
    if (now.committing) return;
    const post = postOf(chart, id, "ok", { ...now, draft, ready, client: liveClient() });
    // Ok's post queues behind a preview in flight: a refusal of either is said here, the dialog open.
    now.committing = true;
    setCommitting(true);
    let shown = post ? await show(post, draft) : (await chain.current, "shown");
    // The preview reverted under Ok (a reconnect, or quiet): the draft is still the edit, one step from the kept params.
    if (shown === "reverted") {
      const again = postOf(chart, id, "ok", { ...now, draft, ready, client: liveClient() });
      shown = again ? await show(again, draft) : "shown";
    }
    const done = shown === "shown";
    if (!done) {
      now.committing = false;
      setCommitting(false);
      // Closed while Ok was out (Escape, the ✕): what a preview moved goes back.
      const back = session.current === null && postOf(chart, id, "cancel", { ...now, draft: now.kept, ready: true, client: liveClient() });
      if (back) void send(back);
      return;
    }
    if (session.current !== now) return;
    session.current = null;
    editIndicator(null);
  };

  const looks = (
    <>
      {words && <InputRows row={words} params={style} onParams={(change) => setStyle((was) => change(was) as Style)} onCommit={commit} indicators={indicators} id={id} timeframe={timeframe} zone={zone} tick={tick} />}
      <StyleRows
        entries={indicators.filter((one) => one.id === id)}
        row={row}
        style={style}
        onStyle={onStyle}
        onCommit={commit}
        palette={palette}
        slot={(entry) => palette.series[Math.max(indicators.indexOf(entry), 0) % palette.series.length]!}
      />
    </>
  );

  return (
    <>
      <button type="button" className="lg-act" aria-label={`Settings for ${name}`} data-tip="Settings" data-tip-side="top" onClick={() => editIndicator(id)}>
        <G.Gear size={18} strokeWidth={1.5} />
      </button>
      <SettingsShell
        open={open}
        onOpenChange={(now) => !now && editIndicator(null)}
        eid="indicator.settings"
        className={tab === "visibility" ? "ind-props on-visibility" : "ind-props"}
        title={binding?.definition.source ?? name}
        tabs={[
          { id: "inputs" as const, name: "Inputs", body: <InputRows row={row} params={params} onParams={setParams} onCommit={commit} indicators={indicators} id={id} timeframe={timeframe} zone={zone} tick={tick} /> },
          { id: "style" as const, name: "Style", body: looks },
          { id: "visibility" as const, name: "Visibility", body: <VisibilityRows style={style} onStyle={onStyle} onCommit={commit} /> },
        ]}
        tab={tab}
        onTab={setTab}
        onOk={() => void ok()}
        ready={ready && !committing}
        foot={
          <>
            <Menu.Root>
              <Menu.Trigger className="select sh-left" data-eid="indicator.settings.defaults">
                <span className="select-v">Defaults</span>
                <Updown />
              </Menu.Trigger>
              <Menu.Portal>
                <Menu.Positioner className="presets-layer over-sheet" side="top" align="start" sideOffset={4}>
                  <Menu.Popup className="ctxmenu sh-menu" render={(props) => <Float {...props} />}>
                    <Menu.Item
                      className="ctx"
                      disabled={!row}
                      onClick={() => {
                        if (!row) return;
                        setParams(styled(row.indicator.defaults, {}));
                        setStyle({});
                        commit();
                      }}
                    >
                      <span className="lb">Reset settings</span>
                    </Menu.Item>
                  </Menu.Popup>
                </Menu.Positioner>
              </Menu.Portal>
            </Menu.Root>
            <Said className="said sh-said" data-eid="indicator.settings.said" said={said} />
          </>
        }
      />
    </>
  );
}
