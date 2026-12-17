// A plugin's live opt-in (`form=live&target=<plugin id>`): reads `GET /read/plugins/<id>/live`, draws the kernel's lines
// verbatim with the installed record's publisher, version and sha256, any refusals above the control (each disables it),
// and posts `plugins/live`: Turn on `{id, on: true, digest}`, Turn off `{id, on: false}`. A 409 `consent` redraws from its
// lines and digest. Taji's window alone may opt in: on the phone only turning off is drawn, and a locked vault (`live` null) has none.
import { Dialog } from "@base-ui/react/dialog";
import { useState } from "react";
import { invalidate, Refused, useNode, verb } from "@taji/plugin";
import { onPhone } from "@taji/plugin/host";
import type { components } from "@taji/wire";
import { Button } from "@taji/kit/liquikit/button";
import Act from "@taji/kit/ui/Act";
import { Close } from "@taji/kit/ui/IconAct";
import LiveMark from "@taji/kit/ui/LiveMark";
import { refusal } from "../link/forms";
import { Pane, done } from "./Link";
import "./install.css";

type Schemas = components["schemas"];
type PluginLive = Schemas["PluginLive"];
type PluginLiveChanged = Schemas["PluginLiveChanged"];
type Answer = { status: number; body: unknown };

const LABEL = "Live trading";
const PHONE = "Turn on live trading in Taji's window.";
const wordOf = (body: unknown) => (body as { error?: unknown } | null)?.error;
const answerOf = (error: Error): Answer =>
  error instanceof Refused ? { status: error.status, body: error.body } : { status: 0, body: { reason: error.message } };

function Head({ title }: { title: string }) {
  return (
    <div className="ls-head">
      <div>
        <div className="ls-label">
          {LABEL}{" "}
          <LiveMark eid="live.mark" />
        </div>
        <Dialog.Title className="t-title">{title}</Dialog.Title>
      </div>
      <Close eid="link.sheet.close" />
    </div>
  );
}

function Said({ answer }: { answer: Answer }) {
  const word = wordOf(answer.body);
  return (
    <div className="in-said" role="alert" data-eid="live.said" data-error={typeof word === "string" ? word : undefined}>
      <div className="t-body">{refusal(answer.status, answer.body)}</div>
    </div>
  );
}

/** The opt-in page for a loaded `PluginLive`. */
export function LiveForm({ form }: { form: PluginLive }) {
  const [answer, setAnswer] = useState<Answer | null>(null);
  const [posting, setPosting] = useState(false);
  const [now, setNow] = useState<boolean | null>(null);

  const redraw = answer?.status === 409 && wordOf(answer.body) === "consent" ? (answer.body as Partial<PluginLive>) : null;
  const lines = Array.isArray(redraw?.lines) ? redraw.lines : form.lines;
  const digest = typeof redraw?.digest === "string" ? redraw.digest : form.digest;
  const live = now ?? form.live;
  const phone = onPhone();
  const refusals = form.refusals;
  const canOn = live === false && refusals.length === 0 && !posting;

  const set = async (on: boolean) => {
    setPosting(true);
    const got = await verb("plugins/live", { id: form.plugin, on, digest: on ? digest : null });
    setPosting(false);
    if (got.status === 200) {
      setNow((got.body as PluginLiveChanged).live);
      await invalidate("plugins");
    }
    setAnswer(got);
  };

  const changed = answer?.status === 200;
  const state = posting ? "posting" : changed ? "done" : answer ? "refused" : "idle";

  return (
    <Pane initialFocus data-eid="link.sheet" data-form="live" data-state={state}>
      <div className="ls-pad">
        <Head title={form.plugin} />
        <div className="t-body live-record" data-eid="live.record">
          {form.publisher} · {form.version} · <span className="code">{form.sha256}</span>
        </div>
        <div className="live-lines" data-eid="live.lines">
          {lines.map((text, idx) => (
            <div key={idx} className="t-body" data-eid="live.line">
              {text}
            </div>
          ))}
        </div>
        {refusals.length > 0 && (
          <div className="in-said" role="alert" data-eid="live.refusals">
            {refusals.map((one, idx) => (
              <div key={`${one.error}-${idx}`} className="t-body" data-error={one.error}>
                {refusal(409, one)}
              </div>
            ))}
          </div>
        )}
        {answer && !changed && <Said answer={answer} />}
        {phone && live === false && (
          <div className="t-body" data-eid="live.phone">
            {PHONE}
          </div>
        )}
        <div className="ls-foot">
          <Dialog.Close render={<Button size="small" />} data-eid="live.close">
            Close
          </Dialog.Close>
          {!phone && live === false && (
            <Act variant="danger" className="ls-go" eid="live.on" disabled={!canOn} onClick={() => void set(true)}>
              {posting && <i className="spin" aria-hidden="true" />}
              Turn on live trading
            </Act>
          )}
          {live === true && (
            <Act variant="danger" className="ls-go" eid="live.off" disabled={posting} onClick={() => void set(false)}>
              {posting && <i className="spin" aria-hidden="true" />}
              Turn off live trading
            </Act>
          )}
        </div>
      </div>
    </Pane>
  );
}

function Note({ title, answer }: { title: string; answer: Answer }) {
  return (
    <Pane initialFocus data-eid="link.sheet" data-form="live" data-state="refused">
      <div className="ls-pad">
        <Head title={title} />
        <Said answer={answer} />
        <div className="ls-foot">
          <Dialog.Close render={<Button variant="prominent" size="small" className="ls-go" />} data-eid="live.close">
            Close
          </Dialog.Close>
        </div>
      </div>
    </Pane>
  );
}

function LiveTarget({ id }: { id: string }) {
  const read = useNode<PluginLive>(`plugins/${id}/live`);
  if (read.data) return <LiveForm form={read.data} />;
  if (read.error) return <Note title={id} answer={answerOf(read.error)} />;
  return (
    <Pane initialFocus data-eid="link.sheet" data-form="live" data-state="loading">
      <div className="ls-pad">
        <Head title={id} />
        <p className="pending-line" role="status">
          Loading…
        </p>
      </div>
    </Pane>
  );
}

export default function Live({ target }: { target: string | null }) {
  return (
    <Dialog.Root open onOpenChange={(now) => !now && done()} disablePointerDismissal={onPhone()}>
      <Dialog.Portal>
        {target ? <LiveTarget id={target} /> : <Note title={LABEL} answer={{ status: 400, body: { error: "bad_ask", reason: "no plugin named" } }} />}
      </Dialog.Portal>
    </Dialog.Root>
  );
}
