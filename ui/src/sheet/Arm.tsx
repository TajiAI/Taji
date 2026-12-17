// A strategy's arm consent (`form=arm&target=<desk>/<id>/<name>`): reads `GET /read/strategies/<desk>/<id>/<name>/arm`,
// draws the kernel's numbered lines verbatim, any refusals above the Arm button (disabling it while any stands), then
// `<plugin> says` in a bordered plain-text block below the button. Arm posts `{digest}` alone; a 409 `consent` redraws
// from the answer's lines, says and digest and re-arms the button. Its resume mode (`form=resume&target=…`) draws a held
// row's key, holds and conditions from `GET /read/strategies` and posts `resume {}`, which the page's token may not.
import { Dialog } from "@base-ui/react/dialog";
import { Fragment, useState } from "react";
import { Refused, useNode, verb } from "@taji/plugin";
import { onPhone } from "@taji/plugin/host";
import type { components } from "@taji/wire";
import { Button } from "@taji/kit/liquikit/button";
import { Close } from "@taji/kit/ui/IconAct";
import { refusal } from "../link/forms";
import { groupLines, heldBy, spaced } from "../connections/model";
import { Pane, done } from "./Link";
import Live from "./Live";
import "./install.css";

type Schemas = components["schemas"];
type StrategyForm = Schemas["StrategyForm"];
type StrategyFormLine = Schemas["StrategyFormLine"];
type StrategyFormRefusal = Schemas["StrategyFormRefusal"];
type StrategyArmed = Schemas["StrategyArmed"];
type StrategyResumed = Schemas["StrategyResumed"];
type Strategies = Schemas["Strategies"];

type Answer = { status: number; body: unknown };
type Target = { desk: string; id: string; name: string };
type ConsentRedraw = { lines: StrategyFormLine[]; says: string; digest: string };

const wordOf = (body: unknown) => (body as { error?: unknown } | null)?.error;

const answerOf = (error: Error): Answer =>
  error instanceof Refused ? { status: error.status, body: error.body } : { status: 0, body: { reason: error.message } };

/** `<desk>/<id>/<name>` split into its three non-empty parts, or null. */
function parseTarget(target: string | null): Target | null {
  if (!target) return null;
  const parts = target.split("/");
  if (parts.length !== 3 || parts.some((part) => part === "")) return null;
  return { desk: parts[0]!, id: parts[1]!, name: parts[2]! };
}

function isConsentRedraw(answer: Answer | null): ConsentRedraw | null {
  if (answer?.status !== 409 || wordOf(answer.body) !== "consent") return null;
  const body = answer.body as Partial<ConsentRedraw> | null;
  if (!body || !Array.isArray(body.lines) || typeof body.says !== "string" || typeof body.digest !== "string") return null;
  return { lines: body.lines, says: body.says, digest: body.digest };
}

function postRefusals(answer: Answer | null): StrategyFormRefusal[] | null {
  if (answer?.status !== 409 || wordOf(answer.body) !== "refused") return null;
  const list = (answer.body as { refusals?: unknown } | null)?.refusals;
  return Array.isArray(list) ? (list as StrategyFormRefusal[]) : null;
}

const ARM = "Arm strategy";
const RESUME = "Resume strategy";

function Head({ label, title }: { label: string; title: string }) {
  return (
    <div className="ls-head">
      <div>
        <div className="ls-label">{label}</div>
        <Dialog.Title className="t-title">{title}</Dialog.Title>
      </div>
      <Close eid="link.sheet.close" />
    </div>
  );
}

function Loading({ label, title }: { label: string; title: string }) {
  return (
    <Pane initialFocus data-eid="link.sheet" data-form="arm" data-state="loading">
      <div className="ls-pad">
        <Head label={label} title={title} />
        <p className="pending-line" role="status">
          Loading…
        </p>
      </div>
    </Pane>
  );
}

function Note({ label = ARM, title, answer }: { label?: string; title: string; answer: Answer }) {
  const word = wordOf(answer.body);
  return (
    <Pane initialFocus data-eid="link.sheet" data-form="arm" data-state="refused">
      <div className="ls-pad">
        <Head label={label} title={title} />
        <div className="in-said" role="alert" data-eid="arm.said" data-error={typeof word === "string" ? word : undefined}>
          <div className="t-body">{refusal(answer.status, answer.body)}</div>
        </div>
        <div className="ls-foot">
          <Dialog.Close render={<Button variant="prominent" size="small" className="ls-go" />} data-eid="arm.close">
            Close
          </Dialog.Close>
        </div>
      </div>
    </Pane>
  );
}

/** The arm consent page for a loaded `StrategyForm`. */
export function ArmForm({ target, form, onArmed, onLive }: { target: Target; form: StrategyForm; onArmed?: () => void; onLive?: () => void }) {
  const [answer, setAnswer] = useState<Answer | null>(null);
  const [posting, setPosting] = useState(false);

  const redrawn = isConsentRedraw(answer);
  const lines = redrawn?.lines ?? form.lines;
  const says = redrawn?.says ?? form.says;
  const digest = redrawn?.digest ?? form.digest;
  const refusals = postRefusals(answer) ?? form.refusals;

  const armedRow = answer?.status === 200 ? (answer.body as StrategyArmed) : null;
  const armedNow = armedRow !== null;
  const canArm = refusals.length === 0 && !posting && !armedNow;

  const arm = async () => {
    if (!canArm) return;
    setPosting(true);
    const got = await verb(`strategies/${target.desk}/${target.id}/${target.name}/arm`, { digest });
    setPosting(false);
    if (got.status === 200) onArmed?.();
    setAnswer(got);
  };

  const state = armedNow ? "done" : posting ? "posting" : answer ? "refused" : "idle";
  const postWord = wordOf(answer?.body);
  const showPostSaid = answer !== null && !armedNow && postRefusals(answer) === null;
  const grouped = groupLines(lines);

  return (
    <Pane initialFocus data-eid="link.sheet" data-form="arm" data-state={state} data-armed={String(canArm)}>
      <div className="ls-pad">
        <Head label={ARM} title={target.name} />
        <dl className="ls-lines" data-eid="arm.lines">
          {grouped.map((group, idx) => (
            <Fragment key={`${group.n}-${idx}`}>
              <dt>{group.n}</dt>
              <dd data-n={group.n}>
                {group.texts.map((text, j) => (
                  <div key={j} className="t-body" data-eid="arm.line">
                    {text}
                  </div>
                ))}
              </dd>
            </Fragment>
          ))}
        </dl>
        {refusals.length > 0 && (
          <div className="in-said" role="alert" data-eid="arm.refusals">
            {refusals.map((one, idx) => (
              <div key={`${one.error}-${idx}`} className="t-body" data-error={one.error}>
                {refusal(409, one)}
                {one.error === "live_grant" && onLive && !onPhone() && (
                  <Button size="small" type="button" data-eid="arm.live" onClick={onLive}>
                    Opt in to live
                  </Button>
                )}
              </div>
            ))}
          </div>
        )}
        {showPostSaid && (
          <div className="in-said" role="alert" data-eid="arm.said" data-error={typeof postWord === "string" ? postWord : undefined}>
            <div className="t-body">{refusal(answer.status, answer.body)}</div>
          </div>
        )}
        <div className="ls-foot">
          {armedNow ? (
            <>
              <span className="t-body" data-eid="arm.done">
                Armed <span className="code">{armedRow.key}</span>
              </span>
              <Dialog.Close render={<Button variant="prominent" size="small" className="ls-go" />} data-eid="arm.close">
                Close
              </Dialog.Close>
            </>
          ) : (
            <>
              <Dialog.Close render={<Button size="small" />} data-eid="arm.cancel">
                Close
              </Dialog.Close>
              <Button variant="prominent" size="small" type="button" className="ls-go" disabled={!canArm} data-eid="arm.go" onClick={() => void arm()}>
                {posting && <i className="spin" aria-hidden="true" />}
                Arm
              </Button>
            </>
          )}
        </div>
        {says.length > 0 && (
          <section className="ls-card" data-eid="arm.says">
            <div className="ls-label">{target.id} says</div>
            <pre className="in-text" data-eid="arm.says.text">
              {says}
            </pre>
          </section>
        )}
      </div>
    </Pane>
  );
}

function ArmTarget({ target, onLive }: { target: Target; onLive: () => void }) {
  const read = useNode<StrategyForm>(`strategies/${target.desk}/${target.id}/${target.name}/arm`);
  // Keep the form once armed so the consumed proposal's 404 does not replace the armed confirmation.
  const [kept, setKept] = useState<StrategyForm | null>(null);
  const form = kept ?? read.data;

  if (form) return <ArmForm target={target} form={form} onArmed={() => setKept(form)} onLive={onLive} />;
  if (read.error) return <Note title={target.name} answer={answerOf(read.error)} />;
  return <Loading label={ARM} title={target.name} />;
}

/** A held row's resume: its key, who holds it and why, one Resume posting `{}`; an answer still `held` says what holds it. */
function ResumeTarget({ target }: { target: Target }) {
  const read = useNode<Strategies>("strategies");
  const [answer, setAnswer] = useState<Answer | null>(null);
  const [posting, setPosting] = useState(false);
  const path = `${target.desk}/${target.id}/${target.name}`;

  if (!read.data) {
    if (read.error) return <Note label={RESUME} title={target.name} answer={answerOf(read.error)} />;
    return <Loading label={RESUME} title={target.name} />;
  }
  const row = read.data.rows.find((one) => one.desk === target.desk && one.plugin === target.id && one.name === target.name && one.state !== "proposed");
  if (!row) return <Note label={RESUME} title={target.name} answer={{ status: 404, body: { error: "not_found", reason: "no such strategy" } }} />;

  const resumed = answer?.status === 200 ? (answer.body as StrategyResumed) : null;
  const resume = async () => {
    setPosting(true);
    const got = await verb(`strategies/${path}/resume`, {});
    setPosting(false);
    setAnswer(got);
  };
  const held = heldBy(row);
  const state = resumed ? "done" : posting ? "posting" : answer ? "refused" : "idle";

  return (
    <Pane initialFocus data-eid="link.sheet" data-form="resume" data-state={state}>
      <div className="ls-pad">
        <Head label={RESUME} title={target.name} />
        <div className="t-body" data-eid="resume.key">
          <span className="code">{row.key}</span>
        </div>
        {held.length > 0 && (
          <div className="t-body" data-eid="resume.held">
            {held.map((one) => (
              <div key={one}>{one}</div>
            ))}
          </div>
        )}
        {row.conditions.length > 0 && (
          <div className="t-body" data-eid="resume.conditions">
            Conditions: {row.conditions.map(spaced).join(", ")}
          </div>
        )}
        {answer && !resumed && (
          <div className="in-said" role="alert" data-eid="resume.said" data-error={String(wordOf(answer.body) ?? "")}>
            <div className="t-body">{refusal(answer.status, answer.body)}</div>
          </div>
        )}
        {resumed?.state === "held" && (
          <div className="in-said" role="status" data-eid="resume.still">
            <div className="t-body">Still held{resumed.conditions.length > 0 && `: ${resumed.conditions.map(spaced).join(", ")}`}</div>
            {resumed.source && <div className="t-body">{`${row.plugin}: ${resumed.source}`}</div>}
          </div>
        )}
        <div className="ls-foot">
          {resumed ? (
            <>
              {resumed.state === "armed" && (
                <span className="t-body" data-eid="resume.done">
                  Armed <span className="code">{resumed.key}</span>
                </span>
              )}
              <Dialog.Close render={<Button variant="prominent" size="small" className="ls-go" />} data-eid="resume.close">
                Close
              </Dialog.Close>
            </>
          ) : (
            <>
              <Dialog.Close render={<Button size="small" />} data-eid="resume.cancel">
                Close
              </Dialog.Close>
              <Button variant="prominent" size="small" type="button" className="ls-go" disabled={posting} data-eid="resume.go" onClick={() => void resume()}>
                {posting && <i className="spin" aria-hidden="true" />}
                Resume
              </Button>
            </>
          )}
        </div>
      </div>
    </Pane>
  );
}

export default function Arm({ target, resume = false }: { target: string | null; resume?: boolean }) {
  const parsed = parseTarget(target);
  const [live, setLive] = useState(false);
  if (live && parsed) return <Live target={parsed.id} />;
  const page = parsed ? (
    resume ? (
      <ResumeTarget target={parsed} />
    ) : (
      <ArmTarget target={parsed} onLive={() => setLive(true)} />
    )
  ) : (
    <Note label={resume ? RESUME : ARM} title={resume ? RESUME : ARM} answer={{ status: 400, body: { error: "bad_ask", reason: "no strategy named" } }} />
  );
  return (
    <Dialog.Root open onOpenChange={(now) => !now && done()} disablePointerDismissal={onPhone()}>
      <Dialog.Portal>{page}</Dialog.Portal>
    </Dialog.Root>
  );
}
